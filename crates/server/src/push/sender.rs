//! Posts one message to a push service, and says what became of it.

use std::{
    collections::HashMap,
    convert::Infallible,
    fmt,
    future::pending,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use anyhow::ensure;
use axum::{
    body::{Body, to_bytes},
    http::{
        HeaderMap, HeaderName, Request, StatusCode,
        header::{AUTHORIZATION, CONTENT_ENCODING, CONTENT_TYPE, HOST, RETRY_AFTER},
        response::Parts,
    },
};
use hyper::{body::Incoming, client::conn::http1};
use hyper_util::rt::TokioIo;
use jiff::{Timestamp, fmt::rfc2822::DateTimeParser};
use rustls::{ClientConfig, crypto::CryptoProvider, pki_types::ServerName};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    select,
    sync::{OwnedSemaphorePermit, Semaphore},
    time::{Instant, timeout_at},
};
use tokio_rustls::TlsConnector;

use super::{
    Address, AddressError, BrowserKeys, PushServices, VapidKey,
    encryption::{self, OVERHEAD},
    vapid::Tokens,
};
use crate::Clock;

/// The most that a text may have. Each is padded to this, so that a push service cannot tell from its length
/// what it says.
///
/// Every push service has to take 3993 bytes, but long ones have been reported not to arrive at Firefox on
/// Android. This is enough for a few lines and an address.
pub const MAX_TEXT_BYTES: usize = 2048;

// RFC 8030, section 7.2.
const _: () = assert!(MAX_TEXT_BYTES + OVERHEAD <= 4096);

/// Messages that are sent to one push service at the same time. One that hangs does not hold up the others.
const MAX_CONNECTIONS: usize = 4;

/// The most that is read of the head of an answer, and of its body.
const MAX_HEAD_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 4 * 1024;

/// The longest pause that a push service can ask for. Nothing is kept for longer anyway.
const MAX_PAUSE: Duration = Duration::from_secs(24 * 60 * 60);

const TTL: HeaderName = HeaderName::from_static("ttl");
const TOPIC: HeaderName = HeaderName::from_static("topic");
const URGENCY: HeaderName = HeaderName::from_static("urgency");
const WNS_DESCRIPTION: HeaderName = HeaderName::from_static("x-wns-error-description");

/// A browser that wants to get messages.
///
/// Does not implement `Debug`, because the keys are secret.
#[derive(Clone, PartialEq, Eq)]
pub struct Subscription {
    /// Where to send them.
    pub address: Address,
    /// How to encrypt them.
    pub keys: BrowserKeys,
}

/// What a browser gets to show.
///
/// Does not implement `Debug`, because the text says what goes on in a home.
#[derive(Clone)]
pub struct Message {
    text: String,
    subject: String,
    ttl: Duration,
}

impl Message {
    /// A later message about the same `subject` takes the place of one that the browser has not got yet. The
    /// push service does not learn what the subject is. After `ttl`, it gives up.
    ///
    /// Fails if the text has more than [`MAX_TEXT_BYTES`].
    pub fn new(text: String, subject: String, ttl: Duration) -> anyhow::Result<Self> {
        ensure!(
            text.len() <= MAX_TEXT_BYTES,
            "a notification of {} bytes is too long",
            text.len()
        );
        Ok(Self { text, subject, ttl })
    }
}

/// What became of a message. Can be logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The push service has it. Whether it gets to the browser is not known.
    Accepted,
    /// The subscription has ended, so nothing can be sent to it any more.
    Gone,
    /// The push service cannot take it now.
    Later {
        /// Its answer.
        status: u16,
        /// The pause that it asks for, at most a day.
        after: Option<Duration>,
        /// What it says about it.
        reason: Option<Reason>,
    },
    /// It does not take this message, and would not take it later either.
    Refused {
        /// Its answer.
        status: u16,
        /// What it says about it.
        reason: Option<Reason>,
    },
    /// There was no answer. If the message [may have arrived](Cause::may_have_arrived) nevertheless, the
    /// browser can get it twice when it is sent again.
    Unreachable(Cause),
}

/// Why there was no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// The name of the host was not found.
    Name,
    /// The name leads to an address that is not one of the internet.
    NotPublic,
    /// Nothing accepted a connection, or it broke before the message was sent.
    Connection,
    /// The name, the connection and TLS took too long together, so nothing of the message was sent.
    ConnectionTimeout,
    /// TLS failed, for example because of the certificate.
    Tls,
    /// The message was sent, and the answer took too long.
    Timeout,
    /// The message was sent. Then the connection broke, or what came was no answer.
    Answer,
    /// The message could not be encrypted or signed, so it was not sent.
    Cryptography,
}

impl Cause {
    /// Whether the push service can have the message all the same. It certainly has not if nothing of the
    /// request was sent.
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

/// What a push service says about an error, such as `BadJwtToken`. Only words of letters are left, so it can
/// contain neither a token nor anything that confuses a log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason(String);

impl Reason {
    const MAX_WORD: usize = 40;
    const MAX_BYTES: usize = 100;

    fn new(text: &str) -> Option<Self> {
        let mut reason = String::new();
        for word in text.split_ascii_whitespace() {
            let word = word.trim_matches(|c: char| c.is_ascii_punctuation());
            let is_word = word.bytes().all(|b| b.is_ascii_alphabetic());
            if word.is_empty() || word.len() > Self::MAX_WORD || !is_word {
                continue;
            }
            if reason.len() + 1 + word.len() > Self::MAX_BYTES {
                break;
            }
            if !reason.is_empty() {
                reason.push(' ');
            }
            reason.push_str(word);
        }
        (!reason.is_empty()).then_some(Self(reason))
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The right to send one message to a push service now. It is over when this is dropped.
#[must_use = "it is over when this is dropped"]
pub struct Turn {
    _permit: OwnedSemaphorePermit,
}

/// Sends messages.
pub struct Sender {
    key: Arc<VapidKey>,
    public_key: String,
    services: PushServices,
    tls: TlsConnector,
    tokens: Tokens,
    /// By service. Never removed, since there are only as many as services, however many hosts they have.
    turns: Mutex<HashMap<String, Arc<Semaphore>>>,
    clock: Clock,
}

impl Sender {
    /// Connects to nothing yet.
    pub fn new(key: Arc<VapidKey>, services: PushServices, clock: Clock) -> Self {
        let tls = ClientConfig::builder_with_provider(cryptography())
            .with_safe_default_protocol_versions()
            .expect("ring supports the default TLS versions")
            .with_root_certificates(services.roots())
            .with_no_client_auth();
        Self {
            public_key: key.public(),
            key,
            services,
            tls: Arc::new(tls).into(),
            tokens: Tokens::default(),
            turns: Mutex::default(),
            clock,
        }
    }

    /// The public half of the key, which a browser needs to subscribe.
    pub fn public_key(&self) -> &str {
        &self.public_key
    }

    /// See [`PushServices::address`].
    pub fn address(&self, text: &str) -> Result<Address, AddressError> {
        self.services.address(text)
    }

    /// Waits until there are not too many messages on their way to the same push service.
    pub async fn turn(&self, to: &Address) -> Turn {
        let turns = {
            let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
            let new = || Arc::new(Semaphore::new(MAX_CONNECTIONS));
            let service = to.service().to_owned();
            turns.entry(service).or_insert_with(new).clone()
        };
        let permit = turns.acquire_owned().await;
        Turn {
            _permit: permit.expect("it is never closed"),
        }
    }

    /// Waits for its turn, and then sends a message on a connection of its own, which takes at most 10 seconds.
    pub async fn send(&self, to: &Subscription, message: &Message) -> Outcome {
        let turn = self.turn(&to.address).await;
        self.send_now(turn, to, message).await
    }

    /// Like [`send`](Self::send), for somebody who has waited for the [`turn`](Self::turn) already.
    pub async fn send_now(&self, _turn: Turn, to: &Subscription, message: &Message) -> Outcome {
        let sent = match self.request(to, message) {
            Ok(request) => self.post(to.address.host(), request).await,
            Err(_) => Err(Cause::Cryptography),
        };
        sent.unwrap_or_else(Outcome::Unreachable)
    }

    fn request(&self, to: &Subscription, message: &Message) -> anyhow::Result<Request<Body>> {
        let now = self.clock.now();
        let origin = to.address.origin();
        let authorization = self.tokens.get(&self.key, origin, now)?;
        let text = message.text.as_bytes();
        let body = encryption::encrypt(text, MAX_TEXT_BYTES, &to.keys)
            .map_err(|_| anyhow::anyhow!("cannot encrypt"))?;
        let request = Request::post(to.address.target())
            .header(HOST, to.address.host())
            .header(AUTHORIZATION, authorization)
            .header(CONTENT_ENCODING, "aes128gcm")
            .header(CONTENT_TYPE, "application/octet-stream")
            // Edge refuses 0.
            .header(TTL, message.ttl.as_secs().max(1))
            .header(TOPIC, to.keys.topic(&message.subject))
            // Otherwise a phone that sleeps can get it much later.
            .header(URGENCY, "high");
        Ok(request.body(Body::from(body))?)
    }

    async fn post(&self, host: &str, request: Request<Body>) -> Result<Outcome, Cause> {
        let deadline = Instant::now() + self.services.timeout;
        let connect = async {
            let stream = self.services.dial(host).await?;
            let name = ServerName::try_from(host.to_owned()).map_err(|_| Cause::Tls)?;
            let stream = self.tls.connect(name, stream).await;
            stream.map_err(|_| Cause::Tls)
        };
        let connected = timeout_at(deadline, connect).await;
        let stream = connected.map_err(|_| Cause::ConnectionTimeout)??;
        self.exchange(stream, request, deadline).await
    }

    /// Sends the request on a new connection, and waits for the answer.
    async fn exchange(
        &self,
        stream: impl AsyncRead + AsyncWrite + Unpin,
        request: Request<Body>,
        deadline: Instant,
    ) -> Result<Outcome, Cause> {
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
            Ok(self.outcome(&head, body, deadline).await)
        };
        // Nothing is sent or received without this. It can end before the answer has been looked at.
        let connection = async {
            let _ = connection.await;
            pending::<Infallible>().await
        };
        select! {
            outcome = answer => outcome,
            never = connection => match never {},
        }
    }

    async fn outcome(&self, head: &Parts, body: Incoming, deadline: Instant) -> Outcome {
        let status = head.status;
        if status.is_success() {
            return Outcome::Accepted;
        }
        if matches!(status, StatusCode::NOT_FOUND | StatusCode::GONE) {
            return Outcome::Gone;
        }
        // The status is enough. So it does not matter if the rest is too long or takes too long.
        let body = timeout_at(deadline, to_bytes(Body::new(body), MAX_BODY_BYTES)).await;
        let body = body.ok().and_then(Result::ok).unwrap_or_default();
        let reason = reason(&head.headers, &body);
        let status_code = status.as_u16();
        let is_busy = matches!(
            status,
            // The first is what Edge says instead of the second.
            StatusCode::NOT_ACCEPTABLE | StatusCode::TOO_MANY_REQUESTS
        );
        if is_busy || status.is_server_error() {
            Outcome::Later {
                status: status_code,
                after: pause(&head.headers, self.clock.now()),
                reason,
            }
        } else {
            Outcome::Refused {
                status: status_code,
                reason,
            }
        }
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

/// Apple has it in the body, Edge in a header.
fn reason(headers: &HeaderMap, body: &[u8]) -> Option<Reason> {
    #[derive(serde::Deserialize)]
    struct Error {
        reason: String,
    }
    if let Ok(error) = serde_json::from_slice::<Error>(body) {
        return Reason::new(&error.reason);
    }
    Reason::new(headers.get(WNS_DESCRIPTION)?.to_str().ok()?)
}

/// `Retry-After`, which is a number of seconds or a date.
fn pause(headers: &HeaderMap, now: Timestamp) -> Option<Duration> {
    let text = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    let pause = if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        // Only one that is far too long cannot be read.
        text.parse().map_or(MAX_PAUSE, Duration::from_secs)
    } else {
        let until = DateTimeParser::new().parse_timestamp(text).ok()?;
        // A time that has passed is no pause.
        Duration::try_from(until.duration_since(now)).unwrap_or_default()
    };
    Some(pause.min(MAX_PAUSE))
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, duplex};

    use super::*;

    #[test]
    fn a_pause_is_a_number_or_a_date_and_limited() {
        let now = "2026-12-27T10:00:00Z".parse().unwrap();
        let pause = |text: &str| {
            let headers = HeaderMap::from_iter([(RETRY_AFTER, text.parse().unwrap())]);
            pause(&headers, now).map(|pause| pause.as_secs())
        };
        for (text, expected) in [
            ("0", Some(0)),
            ("120", Some(120)),
            (" 120 ", Some(120)),
            ("86400", Some(86_400)),
            ("86401", Some(86_400)),
            ("99999999999999999999999999", Some(86_400)),
            ("Sun, 27 Dec 2026 10:02:00 GMT", Some(120)),
            ("Sun, 27 Dec 2026 09:00:00 GMT", Some(0)),
            ("Fri, 01 Jan 2100 00:00:00 GMT", Some(86_400)),
            ("", None),
            ("-5", None),
            ("1.5", None),
            ("soon", None),
        ] {
            assert_eq!(pause(text), expected, "{text}");
        }
        assert_eq!(super::pause(&HeaderMap::new(), now), None);
    }

    /// Whoever gets nothing of a start is not told of the end.
    #[tokio::test]
    async fn it_is_known_whether_anything_was_sent_when_a_connection_breaks() {
        let key = VapidKey::parse(&VapidKey::generate().unwrap()).unwrap();
        let sender = Sender::new(Arc::new(key), PushServices::default(), Clock::default());
        let send = async |stream| {
            let request = Request::post("/a").body(Body::empty()).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            sender.exchange(stream, request, deadline).await
        };
        let (own, other) = duplex(1024);
        drop(other);
        let before = send(own).await.unwrap_err();
        assert_eq!(
            (before, before.may_have_arrived()),
            (Cause::Connection, false)
        );

        let (own, mut other) = duplex(1024);
        let break_off = async move {
            let mut first = [0; 4];
            other.read_exact(&mut first).await.unwrap();
            assert_eq!(&first, b"POST");
        };
        let (after, ()) = tokio::join!(send(own), break_off);
        let after = after.unwrap_err();
        assert_eq!((after, after.may_have_arrived()), (Cause::Answer, true));
    }

    #[test]
    fn a_reason_has_only_words() {
        let reason = |text: &str| Reason::new(text).map(|reason| reason.to_string());
        for (text, expected) in [
            ("BadJwtToken", Some("BadJwtToken")),
            (
                "The token is invalid: \"abc123-_\", again.",
                Some("The token is invalid again"),
            ),
            ("line\r\nbreak\u{1b}[31m \u{202e}evil", Some("line")),
            ("https://web.push.apple.com/abc 192.0.2.1", None),
            ("", None),
        ] {
            assert_eq!(reason(text).as_deref(), expected, "{text}");
        }
        assert_eq!(reason(&"a".repeat(41)), None);
        let long = reason(&"word ".repeat(1000)).unwrap();
        assert!(long.len() <= 100 && long.ends_with("word"), "{long}");
    }

    #[test]
    fn a_text_that_is_too_long_is_refused_without_showing_it() {
        let new = |length| Message::new("x".repeat(length), String::new(), Duration::ZERO);
        assert!(new(MAX_TEXT_BYTES).is_ok());
        let error = new(MAX_TEXT_BYTES + 1).err().unwrap();
        assert_eq!(
            error.to_string(),
            "a notification of 2049 bytes is too long"
        );
    }
}
