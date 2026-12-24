//! From which address a request comes, also behind a reverse proxy, and how much is logged about refusals.
//!
//! A proxy appends the address of its client to `X-Forwarded-For`. Everything that was in there before
//! may be made up by the client. So the header counts only if it comes from a proxy that has been named
//! with `--trusted-proxy`, and is read from the right up to the first address that is no such proxy.

use std::{
    convert::Infallible,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    str::FromStr,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, HeaderName, request::Parts},
};
use tokio::time::Instant;
use tracing::warn;

use crate::server::AppState;

const FORWARDED_FOR: HeaderName = HeaderName::from_static("x-forwarded-for");

/// Addresses that begin with the same bits, such as `192.0.2.0/24`. A single address is a network too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Network {
    address: IpAddr,
    bits: u8,
}

impl Network {
    /// Never true for an IPv4 and an IPv6 address, except if the IPv6 one only wraps an IPv4 one.
    pub fn contains(&self, address: IpAddr) -> bool {
        match (self.address, address.to_canonical()) {
            (IpAddr::V4(network), IpAddr::V4(address)) => {
                let differing = network.to_bits() ^ address.to_bits();
                differing.leading_zeros() >= u32::from(self.bits)
            }
            (IpAddr::V6(network), IpAddr::V6(address)) => {
                let differing = network.to_bits() ^ address.to_bits();
                differing.leading_zeros() >= u32::from(self.bits)
            }
            _ => false,
        }
    }
}

impl FromStr for Network {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        const EXPECTED: &str = "expected a network such as 192.0.2.0/24, or an address";
        let (address, bits) = match text.split_once('/') {
            Some((address, bits)) => (address, Some(bits)),
            None => (text, None),
        };
        let address: IpAddr = address.parse().map_err(|_| EXPECTED)?;
        let longest = if address.is_ipv4() { 32 } else { 128 };
        let bits: u8 = match bits {
            Some(bits) => bits.parse().map_err(|_| EXPECTED)?,
            None => longest,
        };
        if bits > longest {
            return Err(EXPECTED);
        }
        // The same form as that of the addresses that it is compared with.
        Ok(match address.to_canonical() {
            v4 @ IpAddr::V4(_) if longest == 128 && bits >= 96 => Self {
                address: v4,
                bits: bits - 96,
            },
            canonical if canonical.is_ipv4() == address.is_ipv4() => Self {
                address: canonical,
                bits,
            },
            _ => return Err(EXPECTED),
        })
    }
}

/// The proxies whose word is taken for the address of a client.
#[derive(Debug, Default)]
pub(crate) struct TrustedProxies {
    networks: Vec<Network>,
    /// Whether the log says already that another proxy has been seen.
    warned: AtomicBool,
}

impl TrustedProxies {
    pub fn new(networks: Vec<Network>) -> Self {
        Self {
            networks,
            warned: AtomicBool::new(false),
        }
    }

    fn contains(&self, address: IpAddr) -> bool {
        self.networks
            .iter()
            .any(|network| network.contains(address))
    }

    fn client(&self, peer: IpAddr, headers: &HeaderMap) -> Client {
        let peer = peer.to_canonical();
        let is_forwarded = headers.contains_key(FORWARDED_FOR);
        if !self.contains(peer) {
            if is_forwarded && !self.warned.swap(true, Ordering::Relaxed) {
                warn!(
                    proxy = %peer,
                    "requests come through a proxy that is not trusted, so the limit of failed logins \
                     for each address does not work. Name its network with --trusted-proxy or \
                     TRUSTED_PROXY"
                );
            }
            return Client {
                address: peer,
                // One nearby is most likely a proxy that has been forgotten in the options.
                stands_for_many: is_forwarded && is_nearby(peer),
            };
        }
        let mut entries = headers
            .get_all(FORWARDED_FOR)
            .iter()
            .rev()
            .flat_map(|value| {
                // As bytes: strange ones on the left must not spoil what the proxy has appended.
                value.as_bytes().rsplit(|&byte| byte == b',')
            });
        let client = entries.find_map(|entry| match parse_entry(entry) {
            Some(address) if self.contains(address) => None,
            other => Some(other),
        });
        match client.flatten() {
            Some(address) => Client {
                address,
                stands_for_many: false,
            },
            None => Client {
                address: peer,
                stands_for_many: true,
            },
        }
    }
}

/// Some proxies add the port.
fn parse_entry(entry: &[u8]) -> Option<IpAddr> {
    let entry = str::from_utf8(entry).ok()?.trim();
    let address = entry
        .parse()
        .or_else(|_| entry.parse().map(|address: SocketAddr| address.ip()));
    address.ok().map(|address| address.to_canonical())
}

/// Whether the address is not one of the internet: of this computer, of a private network or of a
/// provider's inner one.
fn is_nearby(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            let is_shared = v4.octets()[0] == 100 && v4.octets()[1] & 0xc0 == 64;
            v4.is_private() || v4.is_loopback() || v4.is_link_local() || is_shared
        }
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

/// The address at the other end of the connection. Each request has it among its extensions.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Peer(pub IpAddr);

/// Who sent a request, as far as can be told from the network. For limits and for the log of refusals only:
/// it says nothing about who the user is, and must not be stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Client {
    /// Of the client, or of the proxy if that does not say for whom it asks.
    pub address: IpAddr,
    stands_for_many: bool,
}

impl Client {
    #[cfg(test)]
    pub fn at(address: IpAddr) -> Self {
        Self {
            address,
            stands_for_many: false,
        }
    }
    /// The addresses that count as one: those of an IPv6 network that a single customer has. `None` if it is
    /// the address of a proxy, behind which there can be anybody.
    pub fn counted(&self) -> Option<IpAddr> {
        if self.stands_for_many {
            return None;
        }
        Some(match self.address {
            IpAddr::V4(address) => address.into(),
            IpAddr::V6(address) => Ipv6Addr::from_bits(address.to_bits() & !0 << 64).into(),
        })
    }
}

impl FromRequestParts<AppState> for Client {
    type Rejection = Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        app: &AppState,
    ) -> Result<Self, Self::Rejection> {
        Ok(match parts.extensions.get() {
            Some(Peer(peer)) => app.trusted_proxies.client(*peer, &parts.headers),
            None => Self {
                address: Ipv4Addr::UNSPECIFIED.into(),
                stands_for_many: true,
            },
        })
    }
}

/// Keeps strangers from filling the log, which would push out everything else in it.
#[derive(Debug)]
pub(crate) struct RefusalLog {
    /// What is refused, for the log.
    of: &'static str,
    minute: Mutex<Minute>,
}

#[derive(Debug, Default)]
struct Minute {
    began: Option<Instant>,
    logged: usize,
    left_out: u64,
}

impl RefusalLog {
    const LINES_PER_MINUTE: usize = 10;

    pub fn new(of: &'static str) -> Self {
        Self {
            of,
            minute: Mutex::default(),
        }
    }

    /// Whether one more refusal may be logged. If not, it is counted, and the log says so once.
    pub fn has_room(&self) -> bool {
        let mut minute = self.minute.lock().unwrap_or_else(PoisonError::into_inner);
        let is_over = |began: Instant| began.elapsed() >= Duration::from_secs(60);
        if minute.began.is_none_or(is_over) {
            if minute.left_out > 0 {
                warn!(
                    count = minute.left_out,
                    "{} refused without a line here", self.of
                );
            }
            *minute = Minute {
                began: Some(Instant::now()),
                ..Minute::default()
            };
        }
        if minute.logged < Self::LINES_PER_MINUTE {
            minute.logged += 1;
            return true;
        }
        if minute.left_out == 0 {
            warn!("many {} refused: no more lines for a minute", self.of);
        }
        minute.left_out += 1;
        false
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;
    use tokio::time::advance;

    use super::*;

    fn network(text: &str) -> Network {
        text.parse().unwrap()
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn a_network_contains_what_begins_like_it() {
        for (text, inside, outside) in [
            ("192.0.2.0/24", "192.0.2.255", "192.0.3.0"),
            // The bits after the prefix do not matter.
            ("192.0.2.77/25", "192.0.2.127", "192.0.2.128"),
            ("192.0.2.7", "192.0.2.7", "192.0.2.6"),
            ("0.0.0.0/0", "255.255.255.255", "::1"),
            ("2001:db8::/32", "2001:db8:ffff::1", "2001:db9::"),
            ("2001:db8::7", "2001:db8::7", "2001:db8::8"),
            ("::/0", "2001:db8::", "192.0.2.1"),
            // IPv4 within IPv6 is IPv4, on both sides.
            ("192.0.2.0/24", "::ffff:192.0.2.1", "::ffff:192.0.3.1"),
            ("::ffff:192.0.2.0/120", "192.0.2.255", "192.0.3.0"),
        ] {
            assert!(network(text).contains(ip(inside)), "{text} {inside}");
            assert!(!network(text).contains(ip(outside)), "{text} {outside}");
        }
    }

    #[test]
    fn what_is_no_network_is_refused() {
        for text in [
            "",
            "proxy",
            "192.0.2.0/",
            "192.0.2.0/33",
            "192.0.2.0/-1",
            "192.0.2/24",
            "2001:db8::/129",
            "::ffff:192.0.2.0/24",
            "192.0.2.0/24/24",
            "192.0.2.1:80",
        ] {
            assert!(text.parse::<Network>().is_err(), "{text:?}");
        }
    }

    /// The client of a request that comes from `peer`, with each text as a header of its own. The proxies
    /// are in `192.0.2.0/24` and `2001:db8:1::/48`.
    fn client(peer: &str, forwarded: &[&str]) -> Client {
        let networks = ["192.0.2.0/24", "2001:db8:1::/48"].map(network).to_vec();
        TrustedProxies::new(networks).client(ip(peer), &headers(forwarded))
    }

    fn headers(forwarded: &[&str]) -> HeaderMap {
        let headers = forwarded.iter().map(|value| {
            let value = HeaderValue::from_bytes(value.as_bytes()).unwrap();
            (FORWARDED_FOR, value)
        });
        headers.collect()
    }

    #[test]
    fn a_trusted_proxy_says_for_whom_it_asks() {
        for (peer, forwarded, expected) in [
            ("192.0.2.1", &["198.51.100.7"][..], "198.51.100.7"),
            ("2001:db8:1::1", &["198.51.100.7"], "198.51.100.7"),
            ("::ffff:192.0.2.1", &["198.51.100.7"], "198.51.100.7"),
            ("192.0.2.1", &["2001:db8:2::7"], "2001:db8:2::7"),
            ("192.0.2.1", &["::ffff:198.51.100.7"], "198.51.100.7"),
            // What is on the left was sent by the client itself.
            ("192.0.2.1", &["203.0.113.9, 198.51.100.7"], "198.51.100.7"),
            (
                "192.0.2.1",
                &["203.0.113.9", "198.51.100.7"],
                "198.51.100.7",
            ),
            ("192.0.2.1", &["nonsense,198.51.100.7"], "198.51.100.7"),
            ("192.0.2.1", &["\u{e9}, 198.51.100.7"], "198.51.100.7"),
            // More than one proxy.
            ("192.0.2.1", &["198.51.100.7, 192.0.2.8"], "198.51.100.7"),
            (
                "192.0.2.1",
                &["198.51.100.7", "192.0.2.8 ,2001:db8:1::3"],
                "198.51.100.7",
            ),
            ("192.0.2.1", &["198.51.100.7:4711"], "198.51.100.7"),
            ("192.0.2.1", &["[2001:db8:2::7]:4711"], "2001:db8:2::7"),
        ] {
            let client = client(peer, forwarded);
            assert_eq!(client.address, ip(expected), "{peer} {forwarded:?}");
            assert!(client.counted().is_some());
        }
    }

    #[test]
    fn a_proxy_that_does_not_say_so_stands_for_many() {
        for forwarded in [
            &[][..],
            &[""],
            &["unknown"],
            &["198.51.100.7, unknown"],
            &["198.51.100.7,"],
            &["198.51.100.7", "\u{e9}"],
            // The proxy sees all IPv6 clients like this if only its host has IPv6.
            &["192.0.2.254"],
        ] {
            let client = client("192.0.2.1", forwarded);
            assert_eq!(client.address, ip("192.0.2.1"), "{forwarded:?}");
            assert_eq!(client.counted(), None, "{forwarded:?}");
        }
    }

    #[test]
    fn nobody_else_can_say_who_they_are() {
        let forwarded = &["203.0.113.9"][..];
        for peer in ["198.51.100.7", "2001:db8:2::7"] {
            let client = client(peer, forwarded);
            assert_eq!(client.address, ip(peer));
            assert!(client.counted().is_some(), "{peer} cannot avoid the limit");
        }
        // Without the header, nothing speaks for a proxy.
        for peer in ["198.51.100.7", "127.0.0.1", "10.1.2.3"] {
            assert_eq!(client(peer, &[]).counted(), Some(ip(peer)));
        }
    }

    #[test]
    fn a_forgotten_proxy_nearby_stands_for_many() {
        for peer in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.0.1",
            "100.64.0.1",
            "169.254.0.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:10.1.2.3",
        ] {
            let client = client(peer, &["203.0.113.9"]);
            assert_eq!(client.address, ip(peer).to_canonical());
            assert_eq!(client.counted(), None, "{peer}");
        }
    }

    #[test]
    fn addresses_of_one_customer_count_as_one() {
        let counted = |peer| client(peer, &[]).counted().unwrap();
        assert_eq!(counted("2001:db8:2:3::1"), counted("2001:db8:2:3:ffff::9"));
        assert_ne!(counted("2001:db8:2:3::1"), counted("2001:db8:2:4::1"));
        assert_ne!(counted("198.51.100.7"), counted("198.51.100.8"));
        assert_eq!(counted("::ffff:198.51.100.7"), counted("198.51.100.7"));
    }

    #[tokio::test(start_paused = true)]
    async fn the_log_has_room_for_a_few_refusals_a_minute() {
        let log = RefusalLog::new("logins");
        let logged = || (0..1000).filter(|_| log.has_room()).count();
        assert_eq!(logged(), 10);
        advance(Duration::from_secs(59)).await;
        assert_eq!(logged(), 0);
        advance(Duration::from_secs(1)).await;
        assert_eq!(logged(), 10);
    }
}
