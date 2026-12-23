//! Opens the WebSocket to the server.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use nichikon_protocol::{COLLECTOR_PATH, MAX_MESSAGE_BYTES};
use rustls::crypto::CryptoProvider;
use rustls::{ClientConfig, RootCertStore};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpStream, lookup_host};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, StatusCode, Uri, header::AUTHORIZATION};
use tokio_tungstenite::tungstenite::{self, protocol::WebSocketConfig};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream, client_async_tls_with_config};

use crate::config::{ServerUrl, Token};

/// Limit for one address of the server, so that a broken IPv6 route does not hide a working IPv4.
const ADDRESS_TIMEOUT: Duration = Duration::from_secs(5);
/// Limit for everything from the name lookup to the end of the WebSocket handshake.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// Opens the byte stream below TLS and WebSocket. Tests replace it with a stream in memory.
pub trait Network {
    /// The stream.
    type Stream: AsyncRead + AsyncWrite + Send + Unpin + 'static;

    /// Opens a stream to the server.
    fn dial(&self) -> impl Future<Output = io::Result<Self::Stream>>;
}

/// TCP to a host and port.
#[derive(Debug, Clone)]
pub struct Tcp {
    host: String,
    port: u16,
}

impl Tcp {
    /// The host and port of a server.
    pub fn new(server: &ServerUrl) -> Self {
        Self {
            host: server.host().to_owned(),
            port: server.port(),
        }
    }
}

impl Network for Tcp {
    type Stream = TcpStream;

    async fn dial(&self) -> io::Result<TcpStream> {
        let mut failure = io::Error::new(io::ErrorKind::NotFound, "the server has no address");
        for addr in lookup_host((self.host.as_str(), self.port)).await? {
            match timeout(ADDRESS_TIMEOUT, TcpStream::connect(addr)).await {
                Ok(Ok(stream)) => {
                    // Messages are small and somebody may be waiting for them.
                    stream.set_nodelay(true)?;
                    return Ok(stream);
                }
                Ok(Err(error)) => failure = error,
                Err(_) => failure = io::ErrorKind::TimedOut.into(),
            }
        }
        Err(failure)
    }
}

/// An open connection.
pub(crate) type Socket<S> = WebSocketStream<MaybeTlsStream<S>>;

/// Why there is no connection.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ConnectError {
    #[error("the server refused the token (HTTP {0})")]
    Unauthorized(StatusCode),
    #[error("no connection within {CONNECT_TIMEOUT:?}")]
    Timeout,
    #[error(transparent)]
    Failed(tungstenite::Error),
}

/// The cryptography to use. It is named explicitly, because the default is ambiguous when another
/// crate in the same build enables a second provider.
#[expect(
    deprecated,
    reason = "ring lacks post-quantum key exchange, but it builds for every target without CMake"
)]
fn crypto() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Where and how to connect.
pub struct Server<N> {
    network: N,
    uri: Uri,
    authorization: HeaderValue,
    tls: Arc<ClientConfig>,
}

impl<N: Network> Server<N> {
    /// Prepares connections to a server, which has to show a certificate of a public authority
    /// unless the URL is plain http.
    pub fn new(network: N, url: &ServerUrl, token: &Token) -> Self {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        Self::with_roots(network, url, token, roots)
    }

    fn with_roots(network: N, url: &ServerUrl, token: &Token, roots: RootCertStore) -> Self {
        let tls = ClientConfig::builder_with_provider(crypto())
            .with_safe_default_protocol_versions()
            .expect("ring supports the default TLS versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        Self {
            network,
            uri: url.websocket(COLLECTOR_PATH),
            authorization: token.header(),
            tls: Arc::new(tls),
        }
    }

    pub(crate) async fn connect(&self) -> Result<Socket<N::Stream>, ConnectError> {
        match timeout(CONNECT_TIMEOUT, self.handshake()).await {
            Ok(Ok(socket)) => Ok(socket),
            Ok(Err(tungstenite::Error::Http(response)))
                if matches!(
                    response.status(),
                    StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
                ) =>
            {
                Err(ConnectError::Unauthorized(response.status()))
            }
            Ok(Err(error)) => Err(ConnectError::Failed(error)),
            Err(_) => Err(ConnectError::Timeout),
        }
    }

    async fn handshake(&self) -> Result<Socket<N::Stream>, tungstenite::Error> {
        let stream = self.network.dial().await?;
        let mut request = self.uri.clone().into_client_request()?;
        request
            .headers_mut()
            .insert(AUTHORIZATION, self.authorization.clone());
        let config = WebSocketConfig::default()
            .read_buffer_size(8 * 1024)
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        let tls = Connector::Rustls(Arc::clone(&self.tls));
        let (socket, _) =
            client_async_tls_with_config(request, stream, Some(config), Some(tls)).await?;
        Ok(socket)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{CertificateParams, Issuer, KeyPair};
    use rustls::ServerConfig;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use tokio::net::TcpListener;
    use tokio_rustls::TlsAcceptor;
    use tokio_tungstenite::accept_async;

    /// A certificate authority and a certificate for `name` signed by it.
    fn certificate(name: &str) -> (CertificateDer<'static>, ServerConfig) {
        let ca_key = KeyPair::generate().unwrap();
        let mut ca = CertificateParams::default();
        ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let root = ca.self_signed(&ca_key).unwrap();
        let issuer = Issuer::new(ca, ca_key);
        let key = KeyPair::generate().unwrap();
        let leaf = CertificateParams::new([name.to_owned()])
            .unwrap()
            .signed_by(&key, &issuer)
            .unwrap();
        let config = ServerConfig::builder_with_provider(crypto())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![leaf.der().clone()],
                PrivateKeyDer::Pkcs8(key.serialize_der().into()),
            )
            .unwrap();
        (root.der().clone(), config)
    }

    /// Connects to a TLS server on loopback, trusting its authority or only the public ones.
    async fn connect(certificate_name: &str, trusted: bool) -> Result<(), ConnectError> {
        let (root, config) = certificate(certificate_name);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let url: ServerUrl = format!("https://localhost:{port}").parse().unwrap();
        let token = Token::new("secret").unwrap();
        let tcp = Tcp::new(&url);
        let server = if trusted {
            let mut roots = RootCertStore::empty();
            roots.add(root).unwrap();
            Server::with_roots(tcp, &url, &token, roots)
        } else {
            Server::new(tcp, &url, &token)
        };
        let serve = async {
            let (stream, _) = listener.accept().await.unwrap();
            if let Ok(stream) = TlsAcceptor::from(Arc::new(config)).accept(stream).await {
                accept_async(stream).await.unwrap();
            }
        };
        tokio::join!(server.connect(), serve).0.map(drop)
    }

    #[tokio::test]
    async fn the_certificate_is_checked() {
        connect("localhost", true).await.unwrap();
        for (name, trusted) in [("localhost", false), ("example.com", true)] {
            let error = connect(name, trusted).await.unwrap_err().to_string();
            assert!(error.contains("certificate"), "{error}");
        }
    }
}
