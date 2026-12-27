//! The way out of the server: HTTPS to a few hosts that are known, for notifications and the weather.
//!
//! [`Outside`] says what can be reached. By default, that is nothing, so that no test and no program that was
//! not told to can bother a real service. A [`Client`] connects to a host, and [`exchange`] sends one request
//! on this connection. What holds for all of them:
//!
//! * Only addresses of the internet are connected to, whatever a name leads to.
//! * Redirects are not followed.
//! * The time for everything together is limited, and so is what is read of an answer.
//!
//! The callers decide which hosts there are. Nothing here is logged.

use std::{
    collections::HashMap,
    convert::Infallible,
    fmt,
    future::pending,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use axum::{
    body::{Body, Bytes, to_bytes},
    http::{Request, response::Parts},
};
use hyper::{body::Incoming, client::conn::http1};
use hyper_util::rt::TokioIo;
use rustls::{
    ClientConfig, RootCertStore,
    crypto::CryptoProvider,
    pki_types::{CertificateDer, ServerName},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpStream, lookup_host},
    select,
    time::{Instant, timeout, timeout_at},
};
use tokio_rustls::{TlsConnector, client::TlsStream};

/// Limit for one address of a host, so that a broken IPv6 route does not hide a working IPv4.
const ADDRESS_TIMEOUT: Duration = Duration::from_secs(3);

/// The most that is read of the head of an answer.
const MAX_HEAD_BYTES: usize = 16 * 1024;

/// What can be reached, and how long that may take.
#[derive(Clone)]
pub(crate) struct Outside {
    pub place: Place,
    roots: Vec<CertificateDer<'static>>,
    /// Limit for one request, from the name of the host to the end of the answer.
    pub timeout: Duration,
}

#[derive(Clone)]
pub(crate) enum Place {
    Nowhere,
    Internet,
    /// Made-up services, by their names.
    ThisComputer(Arc<HashMap<String, SocketAddr>>),
}

impl Default for Outside {
    fn default() -> Self {
        Self {
            place: Place::Nowhere,
            roots: Vec::new(),
            timeout: Duration::from_secs(10),
        }
    }
}

impl Outside {
    /// Only for the program itself, never for a test.
    pub fn internet() -> Self {
        Self {
            place: Place::Internet,
            ..Self::default()
        }
    }

    /// Made-up services for tests, by their names, with the authority that has signed their certificates (DER).
    ///
    /// # Panics
    ///
    /// If one is not on this computer.
    pub fn this_computer<'a>(
        services: impl IntoIterator<Item = (&'a str, SocketAddr)>,
        authority: &[u8],
    ) -> Self {
        let services = services.into_iter().map(|(host, address)| {
            assert!(address.ip().is_loopback(), "{address} is somewhere else");
            (host.to_owned(), address)
        });
        Self {
            place: Place::ThisComputer(Arc::new(services.collect())),
            roots: vec![CertificateDer::from(authority.to_vec())],
            ..Self::default()
        }
    }

    /// The authorities whose certificates are accepted.
    fn roots(&self) -> RootCertStore {
        let mut roots = RootCertStore::empty();
        if matches!(self.place, Place::Internet) {
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        }
        roots.add_parsable_certificates(self.roots.iter().cloned());
        roots
    }

    async fn dial(&self, host: &str) -> Result<TcpStream, Cause> {
        match &self.place {
            Place::Nowhere => Err(Cause::Connection),
            Place::Internet => {
                if cfg!(test) {
                    panic!("a test must not reach a real service");
                }
                let found = lookup_host((host, 443)).await.map_err(|_| Cause::Name)?;
                connect(&public(found)?).await
            }
            Place::ThisComputer(services) => {
                connect(services.get(host).map_or(&[], std::slice::from_ref)).await
            }
        }
    }
}

/// Why there was no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// The name of the host was not found.
    Name,
    /// The name leads to an address that is not one of the internet.
    NotPublic,
    /// Nothing accepted a connection, or it broke before the request was sent.
    Connection,
    /// The name, the connection and TLS took too long together, so nothing of the request was sent.
    ConnectionTimeout,
    /// TLS failed, for example because of the certificate.
    Tls,
    /// The request was sent, and the answer took too long.
    Timeout,
    /// The request was sent. Then the connection broke, or what came was no answer.
    Answer,
    /// Only for notifications: the message could not be encrypted or signed, so it was not sent.
    Cryptography,
}

impl Cause {
    /// Whether the service can have the request all the same. It certainly has not if nothing of it was sent.
    pub fn may_have_arrived(self) -> bool {
        match self {
            Self::Timeout | Self::Answer => true,
            Self::Name
            | Self::NotPublic
            | Self::Connection
            | Self::ConnectionTimeout
            | Self::Tls
            | Self::Cryptography => false,
        }
    }
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Name => "the name was not found",
            Self::NotPublic => "the name has no public address",
            Self::Connection => "no connection",
            Self::ConnectionTimeout => "no connection in time",
            Self::Tls => "no secure connection",
            Self::Timeout => "no answer in time",
            Self::Answer => "no valid answer",
            Self::Cryptography => "the message could not be encrypted or signed",
        })
    }
}

/// Connects to hosts, each time anew.
pub(crate) struct Client {
    outside: Outside,
    tls: TlsConnector,
}

impl Client {
    /// Connects to nothing yet.
    pub fn new(outside: Outside) -> Self {
        let tls = ClientConfig::builder_with_provider(cryptography())
            .with_safe_default_protocol_versions()
            .expect("ring supports the default TLS versions")
            .with_root_certificates(outside.roots())
            .with_no_client_auth();
        Self {
            outside,
            tls: Arc::new(tls).into(),
        }
    }

    /// When a request that begins now has to be over.
    pub fn deadline(&self) -> Instant {
        Instant::now() + self.outside.timeout
    }

    /// Connects to a host, whose certificate has to be right. Only for hosts that are known.
    pub async fn connect(
        &self,
        host: &str,
        deadline: Instant,
    ) -> Result<TlsStream<TcpStream>, Cause> {
        let connect = async {
            let stream = self.outside.dial(host).await?;
            let name = ServerName::try_from(host.to_owned()).map_err(|_| Cause::Tls)?;
            let stream = self.tls.connect(name, stream).await;
            stream.map_err(|_| Cause::Tls)
        };
        let connected = timeout_at(deadline, connect).await;
        connected.map_err(|_| Cause::ConnectionTimeout)?
    }
}

pub(crate) struct Answer {
    pub head: Parts,
    pub body: Unread,
}

/// The body of an answer, which has not been read yet.
pub(crate) struct Unread {
    body: Incoming,
    deadline: Instant,
}

impl Unread {
    /// All of it. `None` if it is longer than `limit`, takes too long or breaks off.
    pub async fn read(self, limit: usize) -> Option<Bytes> {
        let body = to_bytes(Body::new(self.body), limit);
        timeout_at(self.deadline, body).await.ok()?.ok()
    }
}

/// Sends a request on a new connection, and has `read` look at the answer.
pub(crate) async fn exchange<T>(
    stream: impl AsyncRead + AsyncWrite + Unpin,
    request: Request<Body>,
    deadline: Instant,
    read: impl AsyncFnOnce(Answer) -> T,
) -> Result<T, Cause> {
    // Sends nothing yet.
    let connection = http1::Builder::new()
        .max_buf_size(MAX_HEAD_BYTES)
        .handshake(TokioIo::new(stream))
        .await;
    let (mut sender, connection) = connection.map_err(|_| Cause::Connection)?;

    let answer = async {
        let answer = timeout_at(deadline, sender.try_send_request(request)).await;
        let answer = answer.map_err(|_| Cause::Timeout)?;
        // Gives the request back if the connection was lost before anything of it was sent.
        let answer = answer.map_err(|error| match error.message() {
            Some(_) => Cause::Connection,
            None => Cause::Answer,
        });
        let (head, body) = answer?.into_parts();
        let body = Unread { body, deadline };
        Ok(read(Answer { head, body }).await)
    };
    // Nothing is sent or received without this. It can end before the answer has been looked at.
    let connection = async {
        let _ = connection.await;
        pending::<Infallible>().await
    };
    select! {
        read = answer => read,
        never = connection => match never {},
    }
}

/// The same as that of the collector. It is named explicitly, because the default is ambiguous when another
/// crate in the same build enables a second provider.
#[expect(
    deprecated,
    reason = "ring lacks post-quantum key exchange, but it builds for every target without CMake"
)]
fn cryptography() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// What of the addresses of a host may be connected to. Exactly these are used then, so the name cannot lead
/// to somewhere else a moment later.
fn public(found: impl Iterator<Item = SocketAddr>) -> Result<Vec<SocketAddr>, Cause> {
    let public: Vec<_> = found.filter(|found| is_public(found.ip())).collect();
    if public.is_empty() {
        return Err(Cause::NotPublic);
    }
    Ok(public)
}

async fn connect(addresses: &[SocketAddr]) -> Result<TcpStream, Cause> {
    for address in addresses {
        if let Ok(Ok(stream)) = timeout(ADDRESS_TIMEOUT, TcpStream::connect(address)).await {
            // Everything is written at once, so nothing is gained by waiting for more.
            let _ = stream.set_nodelay(true);
            return Ok(stream);
        }
    }
    Err(Cause::Connection)
}

/// Whether an address belongs to the internet, and not to this computer, its networks or nobody.
///
/// The hosts are known services, so another address means that somebody has tampered with the names,
/// or that a filter answers with a made-up one. The check is for the case that something nearby would answer.
fn is_public(address: IpAddr) -> bool {
    match address.to_canonical() {
        IpAddr::V4(address) => is_public_v4(address),
        IpAddr::V6(address) => is_public_v6(address),
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    let is_special = match (a, b, c) {
        // "This network", private, loopback, multicast and reserved.
        (0 | 10 | 127 | 224..=255, ..) => true,
        // The inner network of a provider.
        (100, 64..=127, _) => true,
        (169, 254, _) | (172, 16..=31, _) | (192, 168, _) => true,
        // Protocols, documentation and measurements.
        (192, 0, 0 | 2) | (198, 18 | 19, _) | (198, 51, 100) | (203, 0, 113) => true,
        _ => false,
    };
    !is_special
}

fn is_public_v6(address: Ipv6Addr) -> bool {
    match address.segments() {
        // An IPv4 address behind NAT64, which a server without IPv4 gets for every other name.
        [0x64, 0xff9b, 0, 0, 0, 0, high, low] => {
            is_public_v4(Ipv4Addr::from_bits(u32::from(high) << 16 | u32::from(low)))
        }
        // Protocols and Teredo, documentation, and IPv4 addresses in disguise (6to4).
        [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x3fff, 0..=0xfff, ..] | [0x2002, ..] => false,
        [first, ..] => first & 0xe000 == 0x2000,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[should_panic(expected = "a test must not reach")]
    async fn a_test_cannot_reach_a_real_service() {
        let _ = Outside::internet().dial("fcm.googleapis.com").await;
    }

    #[test]
    fn a_name_that_leads_into_the_own_network_is_not_followed() {
        let public = |found: &[&str]| public(found.iter().map(|text| text.parse().unwrap()));
        let found = public(&["10.0.0.1:443", "8.8.8.8:443", "[::1]:443"]);
        assert_eq!(found, Ok(vec!["8.8.8.8:443".parse().unwrap()]));
        assert_eq!(
            public(&["10.0.0.1:443", "[::1]:443"]),
            Err(Cause::NotPublic)
        );
        assert_eq!(public(&[]), Err(Cause::NotPublic));
    }

    #[test]
    fn only_addresses_of_the_internet_are_public() {
        for public in [
            "8.8.8.8",
            "17.188.143.34",
            "100.63.0.1",
            "100.128.0.1",
            "172.15.0.1",
            "172.32.0.1",
            "192.0.1.1",
            "223.255.255.255",
            "2001:4860:4860::8888",
            "2404:6800:4004::a",
            "2620:149::1",
            "::ffff:8.8.8.8",
            "64:ff9b::8.8.8.8",
        ] {
            assert!(is_public(public.parse().unwrap()), "{public}");
        }
        for other in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "100.127.255.255",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.1",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::127.0.0.1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::10.0.0.1",
            "64:ff9b:1::1",
            "2001::1",
            "2001:db8::1",
            "2002:7f00:1::1",
            "3fff::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
        ] {
            assert!(!is_public(other.parse().unwrap()), "{other}");
        }
    }
}
