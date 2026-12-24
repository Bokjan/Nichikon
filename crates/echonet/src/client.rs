use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use socket2::SockRef;
use tokio::net::UdpSocket;
use tokio::sync::Mutex;
use tokio::time::{Instant, sleep, sleep_until, timeout_at};

use crate::frame::{Frame, GetRequest, RequestError};
use crate::net::home_ips;
use crate::types::{Eoj, Epc};

const MAX_DATAGRAM: usize = 65_535;
/// Wanted size of the send buffer. On Linux, packets that wait for ARP stay in it, up to three
/// seconds for an unused address, and a search asks many of those. The default probably holds
/// fewer than 300 such packets, while a sweep at its default pace has 600 waiting. Linux may grant
/// less than this, but usually twice its default. Estimated from the kernel's defaults, not
/// measured.
const SEND_BUFFER: usize = 512 * 1024;
/// Pause after a failed send, which returns at once and would make retries pointless.
const SEND_ERROR_PAUSE: Duration = Duration::from_millis(200);

/// Settings of a [`Client`].
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// Address to bind. Devices usually answer to port 3610 whatever the source port of the
    /// request was, so another port only works with a simulator.
    pub local: SocketAddrV4,
    /// Port that devices listen on.
    pub device_port: u16,
    /// How long to wait for the answer to one attempt.
    pub timeout: Duration,
    /// Additional attempts after the first one.
    pub retries: u32,
    /// Own address on the interface to use for multicast. By default this is the address in
    /// `local`, or if that is `0.0.0.0`, every interface that seems to be in a home network.
    pub interface: Option<Ipv4Addr>,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            local: SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, crate::PORT),
            device_port: crate::PORT,
            timeout: Duration::from_secs(3),
            retries: 1,
            interface: None,
        }
    }
}

/// A failure on this side. A device that does not answer is not an error.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The local address cannot be used, typically because another ECHONET Lite program has it.
    #[error("cannot bind UDP {addr}")]
    Bind {
        /// The address that was requested.
        addr: SocketAddrV4,
        /// The underlying error.
        source: io::Error,
    },
    /// Sending or receiving failed for a reason other than an unreachable device.
    #[error("UDP socket error")]
    Io(#[from] io::Error),
    /// The request names no property or too many.
    #[error(transparent)]
    Request(#[from] RequestError),
}

/// Properties of one object, as answered by the device.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GetReply {
    /// Raw values of the properties that could be read.
    pub values: BTreeMap<Epc, Vec<u8>>,
    /// Requested properties for which the device returned no value.
    pub refused: Vec<Epc>,
}

impl GetReply {
    pub(crate) fn new(requested: &[Epc], frame: Frame) -> Self {
        let mut values: BTreeMap<_, _> = frame
            .properties
            .into_iter()
            .filter(|p| !p.edt.is_empty())
            .map(|p| (p.epc, p.edt))
            .collect();
        values.retain(|epc, _| requested.contains(epc));
        let mut refused = requested.to_vec();
        refused.retain(|epc| !values.contains_key(epc));
        Self { values, refused }
    }

    /// Value of one property, if it could be read.
    pub fn get(&self, epc: Epc) -> Option<&[u8]> {
        self.values.get(&epc).map(Vec::as_slice)
    }
}

/// ECHONET Lite client that can only read.
///
/// Operations on one client run one after another, so a device never sees parallel requests.
#[derive(Debug)]
pub struct Client {
    pub(crate) socket: UdpSocket,
    pub(crate) config: ClientConfig,
    pub(crate) turn: Mutex<()>,
    next_tid: AtomicU16,
}

impl Client {
    /// Binds the local address. Must be called within a tokio runtime.
    pub async fn bind(config: ClientConfig) -> Result<Self, Error> {
        let socket = UdpSocket::bind(config.local)
            .await
            .map_err(|source| Error::Bind {
                addr: config.local,
                source,
            })?;
        // A smaller buffer only makes a search slower.
        if let Err(error) = SockRef::from(&socket).set_send_buffer_size(SEND_BUFFER) {
            tracing::debug!(%error, "cannot enlarge the send buffer");
        }
        // A varying start keeps late answers to a previous process from matching.
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.subsec_micros() as u16);
        Ok(Self {
            socket,
            config,
            turn: Mutex::new(()),
            next_tid: AtomicU16::new(seed),
        })
    }

    /// The address actually bound.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    /// The address of a device at `ip`, using the configured device port.
    pub fn device_addr(&self, ip: Ipv4Addr) -> SocketAddrV4 {
        SocketAddrV4::new(ip, self.config.device_port)
    }

    /// Own addresses on the interfaces facing the home network, the likeliest first and at least
    /// one; see [`ClientConfig::interface`]. A device may be behind any of them.
    pub fn interface_ips(&self) -> io::Result<Vec<Ipv4Addr>> {
        match self.config.interface {
            Some(ip) => Ok(vec![ip]),
            None if !self.config.local.ip().is_unspecified() => Ok(vec![*self.config.local.ip()]),
            None => home_ips(),
        }
    }

    /// Reads several properties of one object with a single request.
    ///
    /// `Ok(None)` means that the device did not answer any attempt, including when the system
    /// reports it as unreachable. Properties the device refuses are listed in the reply.
    pub async fn get(
        &self,
        device: SocketAddrV4,
        eoj: Eoj,
        epcs: &[Epc],
    ) -> Result<Option<GetReply>, Error> {
        let _turn = self.turn.lock().await;
        self.request(device, eoj, epcs, self.config.retries).await
    }

    /// Like [`get`](Self::get), but with a single attempt, for what is not worth waiting for.
    pub async fn get_once(
        &self,
        device: SocketAddrV4,
        eoj: Eoj,
        epcs: &[Epc],
    ) -> Result<Option<GetReply>, Error> {
        let _turn = self.turn.lock().await;
        self.request(device, eoj, epcs, 0).await
    }

    pub(crate) async fn request(
        &self,
        device: SocketAddrV4,
        eoj: Eoj,
        epcs: &[Epc],
        retries: u32,
    ) -> Result<Option<GetReply>, Error> {
        let mut tids = Vec::new();
        let mut failure = None;
        for _ in 0..=retries {
            let tid = self.next_tid();
            let request = GetRequest::new(tid, eoj, epcs)?;
            let mut deadline = Instant::now() + self.config.timeout;
            match self.send(&request, device, deadline).await {
                Ok(true) => tids.push(tid),
                Ok(false) => deadline = deadline.min(Instant::now() + SEND_ERROR_PAUSE),
                Err(error) => {
                    failure = Some(error);
                    deadline = deadline.min(Instant::now() + SEND_ERROR_PAUSE);
                }
            }
            if tids.is_empty() {
                sleep_until(deadline).await;
                continue;
            }
            // Answers to earlier attempts are accepted too: a slow device is not an absent one.
            while let Some((frame, from)) = self.receive(deadline).await? {
                if from.ip() == device.ip()
                    && tids.contains(&frame.tid)
                    && frame.seoj == eoj
                    && frame.esv.is_get_answer()
                {
                    return Ok(Some(GetReply::new(epcs, frame)));
                }
            }
        }
        match failure {
            Some(error) if tids.is_empty() => Err(error.into()),
            _ => Ok(None),
        }
    }

    pub(crate) fn next_tid(&self) -> u16 {
        self.next_tid.fetch_add(1, Ordering::Relaxed)
    }

    /// Returns `false` if the system already knows that the destination is unreachable, or if the
    /// send buffer has no room until the deadline.
    pub(crate) async fn send(
        &self,
        request: &GetRequest,
        to: SocketAddrV4,
        deadline: Instant,
    ) -> io::Result<bool> {
        sent(self.socket.send_to(&request.encode(), to), deadline).await
    }

    /// Waits for the next well-formed frame from anyone, or returns `None` at the deadline.
    pub(crate) async fn receive(
        &self,
        deadline: Instant,
    ) -> io::Result<Option<(Frame, SocketAddrV4)>> {
        // Not a part of the future, because it is large.
        let mut buffer = vec![0; MAX_DATAGRAM];
        // A steady stream of datagrams would keep `timeout_at` from ever firing.
        while Instant::now() < deadline {
            let (len, from) = match timeout_at(deadline, self.socket.recv_from(&mut buffer)).await {
                Ok(Ok((len, SocketAddr::V4(from)))) => (len, from),
                Ok(Ok(_)) => continue,
                Ok(Err(error)) if is_unreachable(&error) => {
                    // An ICMP error for an earlier packet; pause in case the state persists.
                    sleep(Duration::from_millis(10)).await;
                    continue;
                }
                Ok(Err(error)) => return Err(error),
                Err(_) => break,
            };
            match Frame::decode(&buffer[..len]) {
                Ok(frame) => return Ok(Some((frame, from))),
                Err(error) => tracing::warn!(%from, %error, "ignoring malformed datagram"),
            }
        }
        Ok(None)
    }
}

async fn sent(
    sending: impl Future<Output = io::Result<usize>>,
    deadline: Instant,
) -> io::Result<bool> {
    match timeout_at(deadline, sending).await {
        Ok(Ok(_)) => Ok(true),
        Ok(Err(error)) if is_unreachable(&error) => Ok(false),
        Ok(Err(error)) => Err(error),
        Err(_) => Ok(false),
    }
}

/// Errors that mean "the other side is not there", not "this program or host is broken".
fn is_unreachable(error: &io::Error) -> bool {
    // EHOSTDOWN has no stable `ErrorKind`. macOS reports it when ARP resolution fails.
    const EHOSTDOWN: i32 = if cfg!(target_os = "linux") {
        112
    } else if cfg!(windows) {
        10064
    } else {
        64
    };
    matches!(
        error.kind(),
        io::ErrorKind::HostUnreachable
            | io::ErrorKind::NetworkUnreachable
            | io::ErrorKind::NetworkDown
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionReset
    ) || error.raw_os_error() == Some(EHOSTDOWN)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOPBACK: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0);

    fn config() -> ClientConfig {
        ClientConfig {
            local: LOOPBACK,
            timeout: Duration::from_millis(100),
            ..ClientConfig::default()
        }
    }

    #[test]
    fn unreachable_errors_are_recognised() {
        // EHOSTUNREACH, ENETUNREACH and EHOSTDOWN.
        let codes = if cfg!(target_os = "linux") {
            [113, 101, 112]
        } else if cfg!(windows) {
            [10065, 10051, 10064]
        } else {
            [65, 51, 64]
        };
        for code in codes {
            assert!(
                is_unreachable(&io::Error::from_raw_os_error(code)),
                "{code}"
            );
        }
        assert!(!is_unreachable(&io::ErrorKind::PermissionDenied.into()));
    }

    #[tokio::test(start_paused = true)]
    async fn sending_does_not_wait_forever() {
        let deadline = Instant::now() + Duration::from_secs(3);
        assert!(!sent(std::future::pending(), deadline).await.unwrap());
        assert_eq!(Instant::now(), deadline);
        assert!(sent(async { Ok(1) }, deadline).await.unwrap());
        let unreachable = async { Err(io::ErrorKind::HostUnreachable.into()) };
        assert!(!sent(unreachable, deadline).await.unwrap());
        let denied = async { Err(io::ErrorKind::PermissionDenied.into()) };
        assert!(sent(denied, deadline).await.is_err());
    }

    #[tokio::test]
    async fn send_buffer_is_enlarged() {
        let size = |socket: &UdpSocket| SockRef::from(socket).send_buffer_size().unwrap();
        let usual = size(&UdpSocket::bind(LOOPBACK).await.unwrap());
        let client = Client::bind(config()).await.unwrap();
        assert!(size(&client.socket) > usual);
    }

    #[tokio::test]
    async fn configured_interface_wins() {
        let ip = Ipv4Addr::new(192, 0, 2, 7);
        let any = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0);
        for (local, interface, expected) in [
            (any, Some(ip), ip),
            (LOOPBACK, Some(ip), ip),
            (LOOPBACK, None, Ipv4Addr::LOCALHOST),
        ] {
            let config = ClientConfig {
                local,
                interface,
                ..config()
            };
            let client = Client::bind(config).await.unwrap();
            assert_eq!(client.interface_ips().unwrap(), [expected]);
        }
    }

    #[tokio::test]
    async fn empty_request_is_an_error() {
        let client = Client::bind(config()).await.unwrap();
        let result = client.get(LOOPBACK, Eoj::NODE, &[]).await;
        assert!(matches!(result, Err(Error::Request(_))), "{result:?}");
    }

    #[tokio::test]
    async fn occupied_port_is_reported() {
        let first = Client::bind(config()).await.unwrap();
        let SocketAddr::V4(local) = first.local_addr().unwrap() else {
            unreachable!()
        };
        let second = Client::bind(ClientConfig { local, ..config() }).await;
        assert!(matches!(second, Err(Error::Bind { addr, .. }) if addr == local));
    }

    #[tokio::test]
    async fn only_matching_answers_are_accepted() {
        let client = Client::bind(config()).await.unwrap();
        let device = UdpSocket::bind(LOOPBACK).await.unwrap();
        let SocketAddr::V4(addr) = device.local_addr().unwrap() else {
            unreachable!()
        };
        let battery = Eoj::new(0x027D, 1);
        let answers = async {
            let mut buffer = [0; 64];
            let (_, from) = device.recv_from(&mut buffer).await.unwrap();
            let [hi, lo] = [buffer[2], buffer[3]];
            let good = [
                0x10, 0x81, hi, lo, 0x02, 0x7D, 0x01, 0x05, 0xFF, 0x01, 0x72, 1, 0xE4, 1, 0x22,
            ];
            let variant = |index: usize, value: u8| {
                let mut bytes = good;
                bytes[index] = value;
                bytes[14] = 0xEE;
                bytes
            };
            // Wrong transaction, wrong object, a request or a notification instead
            // of an answer, wrong length.
            for bytes in [
                variant(3, lo.wrapping_sub(1)),
                variant(5, 0x79),
                variant(10, 0x62),
                variant(10, 0x73),
                variant(13, 9),
                good,
            ] {
                device.send_to(&bytes, from).await.unwrap();
            }
        };
        let request = client.get(addr, battery, &[Epc(0xE4)]);
        let (reply, ()) = tokio::join!(request, answers);
        assert_eq!(reply.unwrap().unwrap().get(Epc(0xE4)), Some(&[0x22][..]));
    }

    #[tokio::test]
    async fn late_answer_to_an_earlier_attempt_is_accepted() {
        let client = Client::bind(config()).await.unwrap();
        let device = UdpSocket::bind(LOOPBACK).await.unwrap();
        let SocketAddr::V4(addr) = device.local_addr().unwrap() else {
            unreachable!()
        };
        let answers = async {
            let mut first = [0; 64];
            let (_, from) = device.recv_from(&mut first).await.unwrap();
            device.recv_from(&mut [0; 64]).await.unwrap();
            let mut answer = hex::decode("108100000EF00105FF0172018A0300006C").unwrap();
            answer[2..4].copy_from_slice(&first[2..4]);
            device.send_to(&answer, from).await.unwrap();
        };
        let request = client.get(addr, Eoj::NODE, &[Epc::MANUFACTURER]);
        let (reply, ()) = tokio::join!(request, answers);
        assert!(reply.unwrap().is_some());
    }
}
