//! A push service and browsers that are made up, on this computer.

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
};

use base64::{Engine as _, prelude::BASE64_URL_SAFE_NO_PAD};
use http_body_util::{BodyExt as _, Full, StreamBody};
use hyper::{
    HeaderMap, Request, Response,
    body::{Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use nichikon_server::{
    ServerConfig as Config,
    push::{BrowserKeys, PushServices, Subscription, VapidKey},
};
use rcgen::{CertificateParams, Issuer, KeyPair};
use ring::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral},
    hkdf::{HKDF_SHA256, KeyType, Salt},
    rand::{SecureRandom as _, SystemRandom},
};
use rustls::{
    ServerConfig,
    pki_types::{CertificateDer, PrivateKeyDer},
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpListener, TcpStream},
    sync::watch,
    task::JoinSet,
};
use tokio_rustls::TlsAcceptor;

use crate::common::{TestServer, with_server};

/// The name of the only push service, if a test needs no other.
pub const HOST: &str = "push.example.com";

/// Runs a test with a server that has a key and sends to a push service of this computer.
pub async fn with_push_service(
    configure: impl FnOnce(&mut Config),
    test: impl AsyncFnOnce(&TestServer, &PushService),
) {
    let service = PushService::start(HOST).await;
    let set_up = |config: &mut Config| {
        config.push_key = Some(new_key());
        config.push_services = service.services(HOST);
        configure(config);
    };
    with_server(set_up, async |server| test(server, &service).await).await;
}

pub fn new_key() -> Arc<VapidKey> {
    Arc::new(VapidKey::parse(&VapidKey::generate().unwrap()).unwrap())
}

/// What a push service was asked for.
#[derive(Clone)]
pub struct Delivery {
    pub method: String,
    pub target: String,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

/// How a push service behaves.
#[derive(Clone)]
pub enum Behaviour {
    Answer(u16, Vec<(&'static str, String)>, String),
    /// Takes the request and says nothing, until the behaviour changes.
    Silence,
    /// Sends the head of an answer, and nothing of its body.
    HeadOnly(u16),
    /// Sends these bytes instead of an answer, and closes the connection.
    Raw(Vec<u8>),
}

impl Behaviour {
    pub fn status(status: u16) -> Self {
        Self::Answer(status, Vec::new(), String::new())
    }
}

/// Requests that have no answer yet.
#[derive(Default)]
struct Waiting {
    now: usize,
    most: usize,
}

impl Waiting {
    fn add(&mut self) {
        self.now += 1;
        self.most = self.most.max(self.now);
    }
}

/// Stops when it is dropped.
pub struct PushService {
    pub address: SocketAddr,
    pub authority: Vec<u8>,
    behaviour: watch::Sender<Behaviour>,
    deliveries: Arc<Mutex<Vec<Delivery>>>,
    waiting: Arc<Mutex<Waiting>>,
    _running: JoinSet<()>,
}

impl PushService {
    /// Shows a certificate for `name`, and accepts everything.
    pub async fn start(name: &str) -> Self {
        Self::start_as(&[name]).await
    }

    /// Several push services in one, by these names.
    pub async fn start_as(names: &[&str]) -> Self {
        let (authority, config) = certificate(names);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (behaviour, watched) = watch::channel(Behaviour::status(201));
        let deliveries = Arc::<Mutex<Vec<Delivery>>>::default();
        let waiting = Arc::<Mutex<Waiting>>::default();
        let mut running = JoinSet::new();
        let (log, count) = (Arc::clone(&deliveries), Arc::clone(&waiting));
        running.spawn(async move {
            // Ends the connections too.
            let mut connections = JoinSet::new();
            let tls = TlsAcceptor::from(Arc::new(config));
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let (tls, watched) = (tls.clone(), watched.clone());
                let (log, count) = (Arc::clone(&log), Arc::clone(&count));
                connections.spawn(serve(stream, tls, watched, log, count));
            }
        });
        Self {
            address,
            authority,
            behaviour,
            deliveries,
            waiting,
            _running: running,
        }
    }

    /// The only push service that there is, by this name.
    pub fn services(&self, name: &str) -> PushServices {
        self.services_as(&[name])
    }

    pub fn services_as(&self, names: &[&str]) -> PushServices {
        let services = names.iter().map(|name| (*name, self.address));
        PushServices::made_up(services, &self.authority)
    }

    pub fn behave(&self, behaviour: Behaviour) {
        self.behaviour.send_replace(behaviour);
    }

    /// What has come since the last call.
    pub fn take(&self) -> Vec<Delivery> {
        std::mem::take(&mut self.deliveries.lock().unwrap())
    }

    /// The most requests that waited for their answer at the same time.
    pub fn most_at_once(&self) -> usize {
        self.waiting.lock().unwrap().most
    }
}

async fn serve(
    stream: TcpStream,
    tls: TlsAcceptor,
    watched: watch::Receiver<Behaviour>,
    log: Arc<Mutex<Vec<Delivery>>>,
    waiting: Arc<Mutex<Waiting>>,
) {
    let Ok(mut stream) = tls.accept(stream).await else {
        return;
    };
    let raw = match &*watched.borrow() {
        Behaviour::Raw(bytes) => Some(bytes.clone()),
        _ => None,
    };
    if let Some(bytes) = raw {
        let _ = stream.read(&mut [0; 16 * 1024]).await;
        let _ = stream.write_all(&bytes).await;
        let _ = stream.shutdown().await;
        return;
    }
    let answer = service_fn(|request: Request<Incoming>| {
        let (mut watched, log, waiting) = (watched.clone(), Arc::clone(&log), Arc::clone(&waiting));
        async move {
            let (head, body) = request.into_parts();
            let delivery = Delivery {
                method: head.method.to_string(),
                target: head.uri.to_string(),
                headers: head.headers,
                body: body.collect().await?.to_bytes().to_vec(),
            };
            log.lock().unwrap().push(delivery);
            waiting.lock().unwrap().add();
            let is_silent = |behaviour: &Behaviour| matches!(behaviour, Behaviour::Silence);
            let behaviour = watched.wait_for(|b| !is_silent(b)).await.unwrap().clone();
            // Before the answer, because the next request can come right after it.
            waiting.lock().unwrap().now -= 1;
            let answer = match behaviour {
                Behaviour::Answer(status, headers, body) => {
                    let mut answer = Response::builder().status(status);
                    for (name, value) in headers {
                        answer = answer.header(name, value);
                    }
                    answer.body(Full::new(Bytes::from(body)).boxed())
                }
                Behaviour::HeadOnly(status) => {
                    let endless = StreamBody::new(futures_util::stream::pending());
                    Response::builder().status(status).body(endless.boxed())
                }
                Behaviour::Silence | Behaviour::Raw(_) => unreachable!("handled before"),
            };
            Ok::<_, hyper::Error>(answer.unwrap())
        }
    });
    let _ = http1::Builder::new()
        .serve_connection(TokioIo::new(stream), answer)
        .await;
}

/// A certificate authority and a certificate for `names` signed by it.
fn certificate(names: &[&str]) -> (Vec<u8>, ServerConfig) {
    let authority_key = KeyPair::generate().unwrap();
    let mut authority = CertificateParams::default();
    authority.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    let root = authority.self_signed(&authority_key).unwrap();
    let issuer = Issuer::new(authority, authority_key);
    let key = KeyPair::generate().unwrap();
    let leaf = CertificateParams::new(
        names
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let leaf = leaf.signed_by(&key, &issuer).unwrap();
    #[expect(deprecated, reason = "the same as in the server")]
    let cryptography = rustls::crypto::ring::default_provider();
    let config = ServerConfig::builder_with_provider(Arc::new(cryptography))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(leaf.der().to_vec())],
            PrivateKeyDer::Pkcs8(key.serialize_der().into()),
        )
        .unwrap();
    (root.der().to_vec(), config)
}

/// A browser that has subscribed.
pub struct Browser {
    private: [u8; 32],
    public: Vec<u8>,
    secret: [u8; 16],
}

impl Browser {
    pub fn new() -> Self {
        let random = SystemRandom::new();
        let (mut private, mut secret) = ([0; 32], [0; 16]);
        random.fill(&mut private).unwrap();
        random.fill(&mut secret).unwrap();
        // Far below the order of the curve, so that it is always a valid key.
        private[0] = 1;
        let public = private_key(&private).compute_public_key().unwrap();
        Self {
            private,
            public: public.as_ref().to_vec(),
            secret,
        }
    }

    /// `p256dh` and `auth`, as a page sends them.
    pub fn keys(&self) -> (String, String) {
        let encode = |bytes: &[u8]| BASE64_URL_SAFE_NO_PAD.encode(bytes);
        (encode(&self.public), encode(&self.secret))
    }

    pub fn subscription(&self, services: &PushServices, address: &str) -> Subscription {
        let (public, secret) = self.keys();
        Subscription {
            address: services.address(address).unwrap(),
            keys: BrowserKeys::parse(&public, &secret).unwrap(),
        }
    }

    /// Reads a message, as a browser does (RFC 8291 and 8188). `None` if it is for somebody else. Written
    /// apart from the code of the server, so that both cannot have the same mistake.
    pub fn read(&self, body: &[u8]) -> Option<String> {
        let (head, record) = body.split_at_checked(86)?;
        let (salt, head) = head.split_at(16);
        assert_eq!(
            head[..5],
            [0, 0, 0x10, 0, 65],
            "size of a record and of the key"
        );
        assert!(record.len() <= 4096);
        let sender = &head[5..];
        let peer = UnparsedPublicKey::new(&ECDH_P256, sender);
        let shared = agree_ephemeral(private_key(&self.private), &peer, |shared| shared.to_vec());
        let mut info = b"WebPush: info\0".to_vec();
        info.extend_from_slice(&self.public);
        info.extend_from_slice(sender);
        let input = derive::<32>(&self.secret, &shared.unwrap(), &info);
        let key = derive::<16>(salt, &input, b"Content-Encoding: aes128gcm\0");
        let nonce = derive::<12>(salt, &input, b"Content-Encoding: nonce\0");
        let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key).unwrap());
        let mut record = record.to_vec();
        let nonce = Nonce::assume_unique_for_key(nonce);
        let text = key.open_in_place(nonce, Aad::empty(), &mut record).ok()?;
        let end = text.iter().rposition(|&byte| byte != 0).unwrap();
        assert_eq!(text[end], 2, "the mark of the last record");
        Some(String::from_utf8(text[..end].to_vec()).unwrap())
    }
}

/// `ring` makes every private key from random bytes and lets it be used once. With the same bytes, it makes
/// the same key again.
#[expect(deprecated, reason = "there is no other way to give a key to ring")]
fn private_key(bytes: &[u8; 32]) -> EphemeralPrivateKey {
    let random = ring::test::rand::FixedSliceRandom { bytes };
    EphemeralPrivateKey::generate(&ECDH_P256, &random).unwrap()
}

fn derive<const LEN: usize>(salt: &[u8], input: &[u8], info: &[u8]) -> [u8; LEN] {
    struct Len(usize);
    impl KeyType for Len {
        fn len(&self) -> usize {
            self.0
        }
    }
    let mut output = [0; LEN];
    let secret = Salt::new(HKDF_SHA256, salt).extract(input);
    let info = [info];
    let output_key = secret.expand(&info, Len(LEN)).unwrap();
    output_key.fill(&mut output).unwrap();
    output
}
