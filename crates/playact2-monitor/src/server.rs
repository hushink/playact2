//! WebSocket monitor server: a single protocol supporting both read-only observation and interactive control.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error as StdError;
use std::fmt;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast::error::RecvError;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{
    ErrorResponse, Request as WsRequest, Response as WsResponse,
};
use tokio_tungstenite::tungstenite::http::{Response as HttpResponse, StatusCode};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{WebSocketStream, accept_hdr_async_with_config};

const DEFAULT_MAX_CONNECTIONS: usize = 64;
const DEFAULT_MAX_MESSAGE_SIZE: usize = 1024 * 1024;
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_PORT_VALUE_FILTER_ENTRIES: usize = 1024;
const MAX_PORT_VALUE_FILTER_KEY_BYTES: usize = 1024;
const MAX_PORT_VALUE_FILTER_INTERVAL_MS: u64 = 86_400_000;

use crate::monitor::Monitor;
use crate::multi::MultiMonitor;
use crate::protocol::{
    CAPABILITIES, ClientEnvelope, ClientMessage, MULTI_TREE_CAPABILITY, PROTOCOL_VERSION,
    ServerEnvelope, ServerMessage,
};

#[derive(Clone)]
enum ServerBackend {
    Single(Monitor),
    Multi(MultiMonitor),
}

impl ServerBackend {
    fn initial_monitor(&self) -> Option<Monitor> {
        match self {
            ServerBackend::Single(monitor) => Some(monitor.clone()),
            ServerBackend::Multi(_) => None,
        }
    }

    fn capabilities(&self) -> Vec<String> {
        let mut capabilities: Vec<String> = CAPABILITIES.iter().map(|s| s.to_string()).collect();
        if matches!(self, ServerBackend::Multi(_)) {
            capabilities.push(MULTI_TREE_CAPABILITY.to_string());
        }
        capabilities
    }

    fn tree_names(&self) -> Option<Vec<String>> {
        match self {
            ServerBackend::Multi(multi) => Some(multi.tree_names()),
            ServerBackend::Single(_) => None,
        }
    }
}

/// Monitor server error.
#[derive(Debug)]
pub enum MonitorError {
    /// Binding a non-loopback address without providing a non-empty token.
    TokenRequired { addr: SocketAddr },
    /// Network/socket error.
    Io(std::io::Error),
    /// WebSocket / JSON encoding error.
    WebSocket(String),
    /// TLS configuration or handshake error.
    Tls(String),
}

impl fmt::Display for MonitorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MonitorError::TokenRequired { addr } => write!(
                f,
                "refusing to bind non-loopback address {addr} without a non-empty auth token"
            ),
            MonitorError::Io(err) => write!(f, "I/O error: {err}"),
            MonitorError::WebSocket(message) => write!(f, "WebSocket error: {message}"),
            MonitorError::Tls(message) => write!(f, "TLS error: {message}"),
        }
    }
}

impl StdError for MonitorError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            MonitorError::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for MonitorError {
    fn from(err: std::io::Error) -> Self {
        MonitorError::Io(err)
    }
}

/// Authentication details available to a custom [`MonitorAuthenticator`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorAuthRequest {
    pub remote_addr: SocketAddr,
    pub path: String,
    pub query: Option<String>,
    pub headers: Vec<(String, String)>,
    pub token: Option<String>,
}

impl MonitorAuthRequest {
    /// Case-insensitive lookup of a WebSocket handshake HTTP header.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Raw value of a query parameter from the WebSocket handshake URL (no percent-decoding).
    pub fn query_param(&self, name: &str) -> Option<&str> {
        self.query.as_deref()?.split('&').find_map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (key == name).then_some(value)
        })
    }
}

/// Custom authentication hook; return `Ok(())` to accept the connection or `Err(message)`
/// to reject it with `error(code = "unauthorized", message)` and close the connection.
pub trait MonitorAuthenticator: Send + Sync {
    fn authenticate(&self, request: &MonitorAuthRequest) -> Result<(), String>;
}

impl<F> MonitorAuthenticator for F
where
    F: Fn(&MonitorAuthRequest) -> Result<(), String> + Send + Sync,
{
    fn authenticate(&self, request: &MonitorAuthRequest) -> Result<(), String> {
        self(request)
    }
}

#[derive(Clone, Default)]
struct HandshakeDetails {
    path: String,
    query: Option<String>,
    headers: Vec<(String, String)>,
}

#[derive(Clone, Default)]
struct PortValueFilterState {
    nodes: Option<BTreeSet<u32>>,
    ports: Option<BTreeSet<String>>,
    min_interval_ms: Option<u64>,
}

impl PortValueFilterState {
    fn allows(&self, value: &crate::protocol::MonitorResolvedPort) -> bool {
        self.nodes
            .as_ref()
            .is_none_or(|nodes| nodes.contains(&value.node))
            && self
                .ports
                .as_ref()
                .is_none_or(|ports| ports.contains(&value.port))
    }

    fn filter(
        &self,
        values: Vec<crate::protocol::MonitorResolvedPort>,
    ) -> Vec<crate::protocol::MonitorResolvedPort> {
        values
            .into_iter()
            .filter(|value| self.allows(value))
            .collect()
    }
}

fn filter_within_limits(nodes: Option<&[u32]>, ports: Option<&[String]>) -> bool {
    nodes.is_none_or(|nodes| nodes.len() <= MAX_PORT_VALUE_FILTER_ENTRIES)
        && ports.is_none_or(|ports| {
            ports.len() <= MAX_PORT_VALUE_FILTER_ENTRIES
                && ports
                    .iter()
                    .all(|port| port.len() <= MAX_PORT_VALUE_FILTER_KEY_BYTES)
        })
}

#[derive(Clone)]
struct ConnectionSettings {
    token: Option<String>,
    authenticator: Option<Arc<dyn MonitorAuthenticator>>,
    allowed_origins: Arc<Vec<String>>,
    max_message_size: usize,
    heartbeat_interval: Option<Duration>,
    handshake_timeout: Option<Duration>,
}

#[derive(Clone)]
struct TlsCredentials {
    cert_pem: Vec<u8>,
    key_pem: Vec<u8>,
    client_ca_pem: Option<Vec<u8>>,
}

impl fmt::Debug for TlsCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TlsCredentials")
            .field("cert_pem_len", &self.cert_pem.len())
            .field("key_pem_len", &self.key_pem.len())
            .finish()
    }
}

/// Server configuration and security policy.
#[derive(Clone)]
pub struct MonitorServerConfig {
    bind_addr: SocketAddr,
    token: Option<String>,
    authenticator: Option<Arc<dyn MonitorAuthenticator>>,
    tls: Option<TlsCredentials>,
    heartbeat_interval: Option<Duration>,
    handshake_timeout: Option<Duration>,
    allowed_origins: Vec<String>,
    max_connections: usize,
    max_message_size: usize,
}

impl fmt::Debug for MonitorServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MonitorServerConfig")
            .field("bind_addr", &self.bind_addr)
            .field("has_token", &self.token.is_some())
            .field("has_authenticator", &self.authenticator.is_some())
            .field("tls", &self.tls)
            .field("heartbeat_interval", &self.heartbeat_interval)
            .field("handshake_timeout", &self.handshake_timeout)
            .field("allowed_origins", &self.allowed_origins)
            .field("max_connections", &self.max_connections)
            .field("max_message_size", &self.max_message_size)
            .finish()
    }
}

impl MonitorServerConfig {
    /// Validates the security policy: non-loopback addresses must provide a non-empty token.
    pub fn new(bind_addr: SocketAddr, token: Option<String>) -> Result<Self, MonitorError> {
        if !bind_addr.ip().is_loopback() {
            let has_token = token.as_deref().is_some_and(|t| !t.is_empty());
            if !has_token {
                return Err(MonitorError::TokenRequired { addr: bind_addr });
            }
        }
        Ok(Self {
            bind_addr,
            token,
            authenticator: None,
            tls: None,
            heartbeat_interval: None,
            handshake_timeout: Some(Duration::from_secs(10)),
            allowed_origins: Vec::new(),
            max_connections: DEFAULT_MAX_CONNECTIONS,
            max_message_size: DEFAULT_MAX_MESSAGE_SIZE,
        })
    }

    /// Creates a config with a custom authenticator; this allows binding non-loopback addresses
    /// without a static token because the authenticator is responsible for access control.
    pub fn new_with_authenticator<A>(bind_addr: SocketAddr, authenticator: A) -> Self
    where
        A: MonitorAuthenticator + 'static,
    {
        Self {
            bind_addr,
            token: None,
            authenticator: Some(Arc::new(authenticator)),
            tls: None,
            heartbeat_interval: None,
            handshake_timeout: Some(Duration::from_secs(10)),
            allowed_origins: Vec::new(),
            max_connections: DEFAULT_MAX_CONNECTIONS,
            max_message_size: DEFAULT_MAX_MESSAGE_SIZE,
        }
    }

    /// Listens only on IPv4 loopback (no token authentication).
    pub fn loopback(port: u16) -> Self {
        Self {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], port)),
            token: None,
            authenticator: None,
            tls: None,
            heartbeat_interval: None,
            handshake_timeout: Some(Duration::from_secs(10)),
            allowed_origins: Vec::new(),
            max_connections: DEFAULT_MAX_CONNECTIONS,
            max_message_size: DEFAULT_MAX_MESSAGE_SIZE,
        }
    }

    pub fn bind_addr(&self) -> SocketAddr {
        self.bind_addr
    }

    /// Current listen port (0 means an OS-assigned ephemeral port).
    pub fn port(&self) -> u16 {
        self.bind_addr.port()
    }

    /// Sets the listen port while keeping the configured bind address; `0` requests an
    /// OS-assigned ephemeral port (readable afterwards via [`MonitorServer::local_addr`]).
    pub fn with_port(mut self, port: u16) -> Self {
        self.bind_addr.set_port(port);
        self
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// Replaces token verification with a custom authenticator. The authenticator receives the
    /// WebSocket handshake path/query/headers, the peer address, and the `hello` token.
    pub fn with_authenticator<A>(mut self, authenticator: A) -> Self
    where
        A: MonitorAuthenticator + 'static,
    {
        self.authenticator = Some(Arc::new(authenticator));
        self
    }

    /// Periodically sends `ServerMessage::Heartbeat` to connected clients (a zero interval is clamped to 1ms).
    pub fn with_heartbeat_interval(mut self, interval: Duration) -> Self {
        self.heartbeat_interval = Some(interval.max(Duration::from_millis(1)));
        self
    }

    pub fn heartbeat_interval(&self) -> Option<Duration> {
        self.heartbeat_interval
    }

    /// Limits how long a client may take to complete the TLS/WebSocket/`Hello` handshake; the connection is closed on timeout.
    pub fn with_handshake_timeout(mut self, timeout: Duration) -> Self {
        self.handshake_timeout = Some(timeout.max(Duration::from_millis(1)));
        self
    }

    pub fn handshake_timeout(&self) -> Option<Duration> {
        self.handshake_timeout
    }

    /// Allowed browser `Origin` list; cross-site WebSocket requests with an `Origin` header are rejected by default.
    pub fn with_allowed_origins<I, S>(mut self, origins: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.allowed_origins = origins.into_iter().map(Into::into).collect();
        self
    }

    /// Maximum number of concurrent connections (at least 1, default 64).
    pub fn with_max_connections(mut self, max_connections: usize) -> Self {
        self.max_connections = max_connections.max(1);
        self
    }

    /// Maximum byte size of a single inbound WebSocket message/frame (at least 64, default 1 MiB).
    pub fn with_max_message_size(mut self, bytes: usize) -> Self {
        self.max_message_size = bytes.max(64);
        self
    }

    /// Enables TLS (`wss://`) using PEM text; the certificate must be X.509, and the private key supports PKCS#8/ECDSA/RSA PEM.
    pub fn with_tls_pem(
        mut self,
        cert_pem: impl Into<Vec<u8>>,
        key_pem: impl Into<Vec<u8>>,
    ) -> Self {
        let client_ca_pem = self.tls.take().and_then(|tls| tls.client_ca_pem);
        self.tls = Some(TlsCredentials {
            cert_pem: cert_pem.into(),
            key_pem: key_pem.into(),
            client_ca_pem,
        });
        self
    }

    /// Loads the TLS certificate and private key from PEM file paths; returns an error on read failure.
    pub fn with_tls_files(
        mut self,
        cert_path: impl AsRef<Path>,
        key_path: impl AsRef<Path>,
    ) -> Result<Self, MonitorError> {
        let cert_path = cert_path.as_ref();
        let key_path = key_path.as_ref();
        let cert_pem = std::fs::read(cert_path).map_err(|err| {
            MonitorError::Tls(format!(
                "failed to read TLS certificate '{}': {err}",
                cert_path.display()
            ))
        })?;
        let key_pem = std::fs::read(key_path).map_err(|err| {
            MonitorError::Tls(format!(
                "failed to read TLS private key '{}': {err}",
                key_path.display()
            ))
        })?;
        let client_ca_pem = self.tls.take().and_then(|tls| tls.client_ca_pem);
        self.tls = Some(TlsCredentials {
            cert_pem,
            key_pem,
            client_ca_pem,
        });
        Ok(self)
    }

    /// Enables mTLS: requires clients to present a verified client certificate signed by the specified CA PEM.
    pub fn with_client_ca_pem(mut self, ca_pem: impl Into<Vec<u8>>) -> Self {
        let ca_pem = ca_pem.into();
        if let Some(tls) = &mut self.tls {
            tls.client_ca_pem = Some(ca_pem);
        } else {
            self.tls = Some(TlsCredentials {
                cert_pem: Vec::new(),
                key_pem: Vec::new(),
                client_ca_pem: Some(ca_pem),
            });
        }
        self
    }

    /// Loads the client CA certificate from a PEM file and enables mTLS; returns an error on read failure.
    pub fn with_client_ca_files(mut self, ca_path: impl AsRef<Path>) -> Result<Self, MonitorError> {
        let ca_path = ca_path.as_ref();
        let ca_pem = std::fs::read(ca_path).map_err(|err| {
            MonitorError::Tls(format!(
                "failed to read TLS client CA '{}': {err}",
                ca_path.display()
            ))
        })?;
        self = self.with_client_ca_pem(ca_pem);
        Ok(self)
    }
}

#[allow(deprecated)]
fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn build_tls_acceptor(credentials: TlsCredentials) -> Result<TlsAcceptor, MonitorError> {
    use rustls::pki_types::pem::PemObject;

    let certs = rustls::pki_types::CertificateDer::pem_slice_iter(&credentials.cert_pem)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| MonitorError::Tls(format!("failed to parse TLS certificate: {err}")))?;
    if certs.is_empty() {
        return Err(MonitorError::Tls(
            "no certificates found in TLS certificate PEM".into(),
        ));
    }
    let key =
        rustls::pki_types::PrivateKeyDer::from_pem_slice(&credentials.key_pem).map_err(|err| {
            match err {
                rustls::pki_types::pem::Error::NoItemsFound => {
                    MonitorError::Tls("no private key found in TLS private key PEM".into())
                }
                err => MonitorError::Tls(format!("failed to parse TLS private key: {err}")),
            }
        })?;
    let provider = crypto_provider();
    let builder = rustls::ServerConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .map_err(|err| MonitorError::Tls(format!("failed to configure TLS versions: {err}")))?;
    let builder = if let Some(ca_pem) = credentials.client_ca_pem {
        let client_certs = rustls::pki_types::CertificateDer::pem_slice_iter(&ca_pem)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| MonitorError::Tls(format!("failed to parse TLS client CA: {err}")))?;
        if client_certs.is_empty() {
            return Err(MonitorError::Tls(
                "no certificates found in TLS client CA PEM".into(),
            ));
        }
        let mut roots = rustls::RootCertStore::empty();
        for cert in client_certs {
            roots
                .add(cert)
                .map_err(|err| MonitorError::Tls(format!("invalid TLS client CA: {err}")))?;
        }
        let verifier =
            rustls::server::WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider)
                .build()
                .map_err(|err| {
                    MonitorError::Tls(format!("failed to configure mTLS verifier: {err}"))
                })?;
        builder.with_client_cert_verifier(verifier)
    } else {
        builder.with_no_client_auth()
    };
    let config = builder
        .with_single_cert(certs, key)
        .map_err(|err| MonitorError::Tls(format!("invalid TLS certificate/key pair: {err}")))?;
    Ok(TlsAcceptor::from(Arc::new(config)))
}

/// WebSocket monitor server.
pub struct MonitorServer {
    listener: TcpListener,
    backend: ServerBackend,
    token: Option<String>,
    authenticator: Option<Arc<dyn MonitorAuthenticator>>,
    tls: Option<TlsAcceptor>,
    heartbeat_interval: Option<Duration>,
    handshake_timeout: Option<Duration>,
    allowed_origins: Arc<Vec<String>>,
    max_connections: usize,
    max_message_size: usize,
}

impl MonitorServer {
    /// Binds the listen address for a single-tree monitor server.
    pub async fn bind(config: MonitorServerConfig, monitor: Monitor) -> Result<Self, MonitorError> {
        Self::bind_backend(config, ServerBackend::Single(monitor)).await
    }

    /// Binds the listen address for a multi-tree monitor server: clients list trees with
    /// `list_trees` and select one with `select_tree`.
    pub async fn bind_multi(
        config: MonitorServerConfig,
        multi: MultiMonitor,
    ) -> Result<Self, MonitorError> {
        Self::bind_backend(config, ServerBackend::Multi(multi)).await
    }

    async fn bind_backend(
        config: MonitorServerConfig,
        backend: ServerBackend,
    ) -> Result<Self, MonitorError> {
        let MonitorServerConfig {
            bind_addr,
            token,
            authenticator,
            tls: tls_credentials,
            heartbeat_interval,
            handshake_timeout,
            allowed_origins,
            max_connections,
            max_message_size,
        } = config;
        let tls = match tls_credentials {
            Some(credentials) => Some(build_tls_acceptor(credentials)?),
            None => None,
        };
        let listener = TcpListener::bind(bind_addr).await?;
        Ok(Self {
            listener,
            backend,
            token,
            authenticator,
            tls,
            heartbeat_interval,
            handshake_timeout,
            allowed_origins: Arc::new(allowed_origins),
            max_connections,
            max_message_size,
        })
    }

    /// Actual bound local address (with port 0, retrieves the OS-assigned port).
    pub fn local_addr(&self) -> Result<SocketAddr, MonitorError> {
        self.listener.local_addr().map_err(MonitorError::Io)
    }

    /// Runs the accept loop (never returns until the task is cancelled or a listen error occurs).
    pub async fn run(self) -> Result<(), MonitorError> {
        self.run_with_shutdown(std::future::pending()).await
    }

    /// Runs the accept loop until the `shutdown` future completes (returns `Ok(())`) or a listen error occurs;
    /// after shutdown, the listening socket is released, no new connections are accepted, and all active connection tasks are aborted/reaped.
    pub async fn run_with_shutdown<F>(self, shutdown: F) -> Result<(), MonitorError>
    where
        F: std::future::Future<Output = ()>,
    {
        let MonitorServer {
            listener,
            backend,
            token,
            authenticator,
            tls,
            heartbeat_interval,
            handshake_timeout,
            allowed_origins,
            max_connections,
            max_message_size,
        } = self;
        let mut connections = tokio::task::JoinSet::new();
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                _ = &mut shutdown => {
                    connections.abort_all();
                    while connections.join_next().await.is_some() {}
                    return Ok(());
                }
                Some(_) = connections.join_next(), if !connections.is_empty() => {}
                accepted = listener.accept() => {
                    let (stream, peer) = accepted?;
                    if connections.len() >= max_connections {
                        drop(stream);
                        continue;
                    }
                    let backend = backend.clone();
                    let tls = tls.clone();
                    let settings = ConnectionSettings {
                        token: token.clone(),
                        authenticator: authenticator.clone(),
                        allowed_origins: Arc::clone(&allowed_origins),
                        max_message_size,
                        heartbeat_interval,
                        handshake_timeout,
                    };
                    connections.spawn(async move {
                        let _ = handle_connection(stream, peer, tls, backend, settings).await;
                    });
                }
            }
        }
    }
}

fn forbidden_response(message: &str) -> ErrorResponse {
    let mut response = HttpResponse::new(Some(message.to_string()));
    *response.status_mut() = StatusCode::FORBIDDEN;
    response
}

trait AsyncStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncStream for T {}

type Stream = Box<dyn AsyncStream>;
type Writer = SplitSink<WebSocketStream<Stream>, Message>;
type Reader = SplitStream<WebSocketStream<Stream>>;

async fn handle_connection(
    stream: TcpStream,
    peer: SocketAddr,
    tls: Option<TlsAcceptor>,
    backend: ServerBackend,
    settings: ConnectionSettings,
) -> Result<(), MonitorError> {
    let ConnectionSettings {
        token,
        authenticator,
        allowed_origins,
        max_message_size,
        heartbeat_interval,
        handshake_timeout,
    } = settings;
    let deadline = handshake_timeout.map(|timeout| tokio::time::Instant::now() + timeout);
    let handshake_details = Arc::new(Mutex::new(HandshakeDetails::default()));
    let details_slot = Arc::clone(&handshake_details);
    let upgraded = async {
        let stream: Stream = match tls {
            Some(acceptor) => Box::new(
                acceptor
                    .accept(stream)
                    .await
                    .map_err(|err| MonitorError::Tls(err.to_string()))?,
            ),
            None => Box::new(stream),
        };
        let mut config = WebSocketConfig::default();
        config.max_message_size = Some(max_message_size);
        config.max_frame_size = Some(max_message_size);
        let callback = move |request: &WsRequest, response: WsResponse| {
            if let Some(origin) = request.headers().get("origin") {
                let origin = origin
                    .to_str()
                    .map_err(|_| forbidden_response("invalid origin"))?;
                if !allowed_origins.iter().any(|allowed| allowed == origin) {
                    return Err(forbidden_response("origin not allowed"));
                }
            }
            let headers = request
                .headers()
                .iter()
                .map(|(name, value)| {
                    let value = value
                        .to_str()
                        .map(str::to_string)
                        .unwrap_or_else(|_| String::from_utf8_lossy(value.as_bytes()).into_owned());
                    (name.as_str().to_string(), value)
                })
                .collect();
            *details_slot.lock().unwrap() = HandshakeDetails {
                path: request.uri().path().to_string(),
                query: request.uri().query().map(str::to_string),
                headers,
            };
            Ok(response)
        };
        accept_hdr_async_with_config(stream, callback, Some(config))
            .await
            .map_err(|err| MonitorError::WebSocket(err.to_string()))
    };
    let ws = match deadline {
        Some(deadline) => tokio::time::timeout_at(deadline, upgraded)
            .await
            .map_err(|_| MonitorError::WebSocket("handshake timed out".into()))??,
        None => upgraded.await?,
    };
    let (mut writer, mut reader) = ws.split();

    let first_text = match deadline {
        Some(deadline) => tokio::time::timeout_at(deadline, recv_text(&mut reader))
            .await
            .unwrap_or_default(),
        None => recv_text(&mut reader).await,
    };
    let Some(first_text) = first_text else {
        return Ok(());
    };
    let envelope: ClientEnvelope = match serde_json::from_str(&first_text) {
        Ok(envelope) => envelope,
        Err(_) => {
            let _ = send_error(
                &mut writer,
                "invalid_message",
                "expected a valid client envelope".into(),
            )
            .await;
            return Ok(());
        }
    };
    if envelope.protocol_version != PROTOCOL_VERSION {
        let _ = send_error(
            &mut writer,
            "unsupported_protocol_version",
            format!("server supports protocol version {PROTOCOL_VERSION}"),
        )
        .await;
        return Ok(());
    }
    let ClientMessage::Hello {
        token: client_token,
    } = envelope.message
    else {
        let _ = send_error(
            &mut writer,
            "hello_expected",
            "first message must be hello".into(),
        )
        .await;
        return Ok(());
    };
    let auth_result = if let Some(authenticator) = &authenticator {
        let details = handshake_details.lock().unwrap().clone();
        let request = MonitorAuthRequest {
            remote_addr: peer,
            path: details.path,
            query: details.query,
            headers: details.headers,
            token: client_token.clone(),
        };
        authenticator.authenticate(&request)
    } else if let Some(expected) = &token {
        if token_matches(expected, client_token.as_deref()) {
            Ok(())
        } else {
            Err("invalid or missing token".to_string())
        }
    } else {
        Ok(())
    };
    if let Err(message) = auth_result {
        let _ = send_error(&mut writer, "unauthorized", message).await;
        return Ok(());
    }

    // Single-tree servers subscribe before sending welcome to avoid losing events that occur
    // immediately after the handshake; multi-tree servers use idle placeholder receivers until
    // the client selects a tree.
    let (dummy_events_tx, dummy_events_rx) =
        tokio::sync::broadcast::channel::<playact2::ObserverEvent>(1);
    let (dummy_records_tx, dummy_records_rx) =
        tokio::sync::broadcast::channel::<crate::replay::RecordedMonitorEvent>(1);
    let (dummy_control_tx, dummy_control_rx) =
        tokio::sync::broadcast::channel::<crate::protocol::ControlNotification>(1);
    let (dummy_port_values_tx, dummy_port_values_rx) =
        tokio::sync::broadcast::channel::<playact2::TreePortValuesSnapshot>(1);
    let _dummy_senders = (
        dummy_events_tx,
        dummy_records_tx,
        dummy_control_tx,
        dummy_port_values_tx,
    );
    let initial_monitor = backend.initial_monitor();
    let mut events = match &initial_monitor {
        Some(monitor) => monitor.subscribe(),
        None => dummy_events_rx,
    };
    let mut record_events = match &initial_monitor {
        Some(monitor) => monitor.subscribe_records(),
        None => dummy_records_rx,
    };
    let mut control_events = match &initial_monitor {
        Some(monitor) => monitor.subscribe_control(),
        None => dummy_control_rx,
    };
    let mut active = initial_monitor;
    send_message(
        &mut writer,
        ServerEnvelope {
            protocol_version: PROTOCOL_VERSION,
            message: ServerMessage::Welcome {
                server_version: env!("CARGO_PKG_VERSION").to_string(),
                capabilities: backend.capabilities(),
            },
        },
    )
    .await?;
    if let Some(monitor) = &active {
        let initial = monitor.control_state();
        send_message(
            &mut writer,
            ServerEnvelope {
                protocol_version: PROTOCOL_VERSION,
                message: ServerMessage::ControlState {
                    paused: initial.paused,
                    pending_steps: initial.pending_steps,
                    recording: initial.recording,
                    breakpoints: initial.breakpoints,
                },
            },
        )
        .await?;
    } else if let Some(trees) = backend.tree_names() {
        send_message(
            &mut writer,
            ServerEnvelope {
                protocol_version: PROTOCOL_VERSION,
                message: ServerMessage::TreeList { trees },
            },
        )
        .await?;
    }

    let mut heartbeat_timer = heartbeat_interval.map(tokio::time::interval);
    if let Some(timer) = &mut heartbeat_timer {
        timer.tick().await;
    }
    let has_heartbeat = heartbeat_timer.is_some();
    let connection_started = Instant::now();
    let mut timestamped = false;
    let mut port_values_enabled = false;
    let mut port_values_rx = dummy_port_values_rx;
    let mut port_value_filter = PortValueFilterState::default();
    let mut pending_port_values: BTreeMap<(u32, String), crate::protocol::MonitorResolvedPort> =
        BTreeMap::new();
    let mut port_flush_deadline: Option<tokio::time::Instant> = None;
    let mut last_port_push: Option<tokio::time::Instant> = None;

    loop {
        let port_flush_at = port_flush_deadline;
        tokio::select! {
            _ = async {
                if let Some(timer) = heartbeat_timer.as_mut() {
                    timer.tick().await;
                } else {
                    std::future::pending::<()>().await;
                }
            }, if has_heartbeat => {
                let elapsed_ms = connection_started
                    .elapsed()
                    .as_millis()
                    .min(u64::MAX as u128) as u64;
                let envelope = ServerEnvelope {
                    protocol_version: PROTOCOL_VERSION,
                    message: ServerMessage::Heartbeat { elapsed_ms },
                };
                if send_message(&mut writer, envelope).await.is_err() {
                    break;
                }
            }
            incoming = reader.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let text = text.to_string();
                        match serde_json::from_str::<ClientEnvelope>(&text) {
                            Ok(envelope) => {
                                let ClientEnvelope {
                                    protocol_version,
                                    message,
                                } = envelope;
                                if protocol_version != PROTOCOL_VERSION {
                                    if send_error(
                                        &mut writer,
                                        "unsupported_protocol_version",
                                        format!("server supports protocol version {PROTOCOL_VERSION}"),
                                    )
                                    .await
                                    .is_err()
                                    {
                                        break;
                                    }
                                    continue;
                                }
                                match message {
                                    ClientMessage::ListTrees => {
                                        if let Some(trees) = backend.tree_names() {
                                            let response = ServerEnvelope {
                                                protocol_version: PROTOCOL_VERSION,
                                                message: ServerMessage::TreeList { trees },
                                            };
                                            if send_message(&mut writer, response).await.is_err() {
                                                break;
                                            }
                                        } else if send_error(
                                            &mut writer,
                                            "unsupported_message",
                                            "list_trees requires a multi-tree monitor server".into(),
                                        )
                                        .await
                                        .is_err()
                                        {
                                            break;
                                        }
                                    }
                                    ClientMessage::SelectTree { tree } => match &backend {
                                        ServerBackend::Multi(multi) => match multi.monitor(&tree) {
                                            Some(monitor) => {
                                                if port_values_enabled {
                                                    port_values_rx = monitor.subscribe_port_values();
                                                    pending_port_values.clear();
                                                    port_flush_deadline = None;
                                                    last_port_push = Some(tokio::time::Instant::now());
                                                }
                                                events = monitor.subscribe();
                                                record_events = monitor.subscribe_records();
                                                control_events = monitor.subscribe_control();
                                                active = Some(monitor.clone());
                                                if send_message(
                                                    &mut writer,
                                                    ServerEnvelope {
                                                        protocol_version: PROTOCOL_VERSION,
                                                        message: ServerMessage::TreeSelected { tree },
                                                    },
                                                )
                                                .await
                                                .is_err()
                                                {
                                                    break;
                                                }
                                                let initial = monitor.control_state();
                                                if send_message(
                                                    &mut writer,
                                                    ServerEnvelope {
                                                        protocol_version: PROTOCOL_VERSION,
                                                        message: ServerMessage::ControlState {
                                                            paused: initial.paused,
                                                            pending_steps: initial.pending_steps,
                                                            recording: initial.recording,
                                                            breakpoints: initial.breakpoints,
                                                        },
                                                    },
                                                )
                                                .await
                                                .is_err()
                                                {
                                                    break;
                                                }
                                                if port_values_enabled
                                                    && send_message(
                                                        &mut writer,
                                                        ServerEnvelope {
                                                            protocol_version: PROTOCOL_VERSION,
                                                            message: ServerMessage::PortValuesSnapshot {
                                                                values: port_value_filter.filter(
                                                                    monitor.resolved_ports_snapshot(),
                                                                ),
                                                            },
                                                        },
                                                    )
                                                    .await
                                                    .is_err()
                                                {
                                                    break;
                                                }
                                            }
                                            None => {
                                                if send_error(
                                                    &mut writer,
                                                    "unknown_tree",
                                                    format!("no tree named '{tree}'"),
                                                )
                                                .await
                                                .is_err()
                                                {
                                                    break;
                                                }
                                            }
                                        },
                                        ServerBackend::Single(_) => {
                                            if send_error(
                                                &mut writer,
                                                "unsupported_message",
                                                "select_tree requires a multi-tree monitor server".into(),
                                            )
                                            .await
                                            .is_err()
                                            {
                                                break;
                                            }
                                        }
                                    },
                                    ClientMessage::SetEventTimestamps { enabled } => {
                                        if let Some(monitor) = active.as_ref() {
                                            set_timestamped_mode(
                                                enabled,
                                                &mut timestamped,
                                                &mut events,
                                                &mut record_events,
                                                monitor,
                                            );
                                        } else {
                                            timestamped = enabled;
                                        }
                                        let ack = ServerEnvelope {
                                            protocol_version: PROTOCOL_VERSION,
                                            message: ServerMessage::EventTimestamps { enabled },
                                        };
                                        if send_message(&mut writer, ack).await.is_err() {
                                            break;
                                        }
                                    }
                                    ClientMessage::SubscribePortValues { enabled } => {
                                        let Some(monitor) = active.as_ref() else {
                                            if send_error(
                                                &mut writer,
                                                "tree_not_selected",
                                                "select a tree with select_tree first".into(),
                                            )
                                            .await
                                            .is_err()
                                            {
                                                break;
                                            }
                                            continue;
                                        };
                                        port_values_enabled = enabled;
                                        pending_port_values.clear();
                                        port_flush_deadline = None;
                                        if enabled {
                                            port_values_rx = monitor.subscribe_port_values();
                                            last_port_push = Some(tokio::time::Instant::now());
                                        } else {
                                            last_port_push = None;
                                        }
                                        if send_message(
                                            &mut writer,
                                            ServerEnvelope {
                                                protocol_version: PROTOCOL_VERSION,
                                                message: ServerMessage::PortValuesSubscription { enabled },
                                            },
                                        )
                                        .await
                                        .is_err()
                                        {
                                            break;
                                        }
                                        if enabled {
                                            let values = port_value_filter
                                                .filter(monitor.resolved_ports_snapshot());
                                            if send_message(
                                                &mut writer,
                                                ServerEnvelope {
                                                    protocol_version: PROTOCOL_VERSION,
                                                    message: ServerMessage::PortValuesSnapshot { values },
                                                },
                                            )
                                            .await
                                            .is_err()
                                            {
                                                break;
                                            }
                                        }
                                    }
                                    ClientMessage::GetPortValues => {
                                        let Some(monitor) = active.as_ref() else {
                                            if send_error(
                                                &mut writer,
                                                "tree_not_selected",
                                                "select a tree with select_tree first".into(),
                                            )
                                            .await
                                            .is_err()
                                            {
                                                break;
                                            }
                                            continue;
                                        };
                                        let values = port_value_filter
                                            .filter(monitor.resolved_ports_snapshot());
                                        if send_message(
                                            &mut writer,
                                            ServerEnvelope {
                                                protocol_version: PROTOCOL_VERSION,
                                                message: ServerMessage::PortValuesSnapshot { values },
                                            },
                                        )
                                        .await
                                        .is_err()
                                        {
                                            break;
                                        }
                                    }
                                    ClientMessage::SetPortValueFilter {
                                        nodes,
                                        ports,
                                        min_interval_ms,
                                    } => {
                                        if !filter_within_limits(
                                            nodes.as_deref(),
                                            ports.as_deref(),
                                        ) {
                                            if send_error(
                                                &mut writer,
                                                "invalid_message",
                                                "port value filter exceeds limits".into(),
                                            )
                                            .await
                                            .is_err()
                                            {
                                                break;
                                            }
                                            continue;
                                        }
                                        port_value_filter = PortValueFilterState {
                                            nodes: nodes
                                                .as_ref()
                                                .map(|nodes| nodes.iter().copied().collect()),
                                            ports: ports.as_ref().map(|ports| {
                                                ports.iter().cloned().collect()
                                            }),
                                            min_interval_ms: min_interval_ms
                                                .map(|ms| ms.min(MAX_PORT_VALUE_FILTER_INTERVAL_MS)),
                                        };
                                        pending_port_values.clear();
                                        port_flush_deadline = None;
                                        if send_message(
                                            &mut writer,
                                            ServerEnvelope {
                                                protocol_version: PROTOCOL_VERSION,
                                                message: ServerMessage::PortValueFilter {
                                                    nodes,
                                                    ports,
                                                    min_interval_ms,
                                                },
                                            },
                                        )
                                        .await
                                        .is_err()
                                        {
                                            break;
                                        }
                                        if port_values_enabled
                                            && let Some(monitor) = active.as_ref()
                                        {
                                            pending_port_values.clear();
                                            port_flush_deadline = None;
                                            last_port_push = Some(tokio::time::Instant::now());
                                            let values = port_value_filter
                                                .filter(monitor.resolved_ports_snapshot());
                                            if send_message(
                                                &mut writer,
                                                ServerEnvelope {
                                                    protocol_version: PROTOCOL_VERSION,
                                                    message: ServerMessage::PortValuesSnapshot { values },
                                                },
                                            )
                                            .await
                                            .is_err()
                                            {
                                                break;
                                            }
                                        }
                                    }
                                    message => {
                                        let Some(monitor) = active.as_ref() else {
                                            if send_error(
                                                &mut writer,
                                                "tree_not_selected",
                                                "select a tree with select_tree first".into(),
                                            )
                                            .await
                                            .is_err()
                                            {
                                                break;
                                            }
                                            continue;
                                        };
                                        if handle_client_message(
                                            &mut writer,
                                            monitor,
                                            ClientEnvelope {
                                                protocol_version,
                                                message,
                                            },
                                        )
                                        .await
                                        .is_err()
                                        {
                                            break;
                                        }
                                    }
                                }
                            }
                            Err(_) => {
                                if send_error(&mut writer, "invalid_message", "cannot parse client envelope".into()).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
            event = events.recv(), if !timestamped => {
                match event {
                    Ok(event) => {
                        if let Some(monitor) = active.as_ref() {
                            let envelope = ServerEnvelope {
                                protocol_version: PROTOCOL_VERSION,
                                message: ServerMessage::Event { event: monitor.monitor_event(event) },
                            };
                            if send_message(&mut writer, envelope).await.is_err() {
                                break;
                            }
                        }
                    }
                    Err(RecvError::Lagged(_)) => {
                        if send_error(&mut writer, "events_lagged", "client fell behind the event stream".into()).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
            record = record_events.recv(), if timestamped => {
                match record {
                    Ok(record) => {
                        let envelope = ServerEnvelope {
                            protocol_version: PROTOCOL_VERSION,
                            message: ServerMessage::TimestampedEvent { record },
                        };
                        if send_message(&mut writer, envelope).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Lagged(_)) => {
                        if send_error(&mut writer, "events_lagged", "client fell behind the event stream".into()).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
            note = control_events.recv() => {
                match note {
                    Ok(notification) => {
                        let envelope = ServerEnvelope {
                            protocol_version: PROTOCOL_VERSION,
                            message: ServerMessage::from_control(notification),
                        };
                        if send_message(&mut writer, envelope).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Lagged(_)) => {
                        if send_error(&mut writer, "control_lagged", "client fell behind control notifications".into()).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
            port_update = port_values_rx.recv(), if port_values_enabled => {
                match port_update {
                    Ok(update) => {
                        if let Some(monitor) = active.as_ref() {
                            let values = port_value_filter.filter(
                                monitor.monitor_port_values(&update.values),
                            );
                            if !values.is_empty() {
                                for value in values {
                                    pending_port_values
                                        .insert((value.node, value.port.clone()), value);
                                }
                                let now = tokio::time::Instant::now();
                                let interval = port_value_filter
                                    .min_interval_ms
                                    .filter(|ms| *ms > 0)
                                    .map(Duration::from_millis);
                                let can_flush = interval.is_none_or(|interval| {
                                    last_port_push
                                        .is_none_or(|last| now.duration_since(last) >= interval)
                                });
                                if can_flush {
                                    let values: Vec<_> = std::mem::take(&mut pending_port_values)
                                        .into_values()
                                        .collect();
                                    port_flush_deadline = None;
                                    last_port_push = Some(now);
                                    let envelope = ServerEnvelope {
                                        protocol_version: PROTOCOL_VERSION,
                                        message: ServerMessage::PortValues { values },
                                    };
                                    if send_message(&mut writer, envelope).await.is_err() {
                                        break;
                                    }
                                } else if port_flush_deadline.is_none() {
                                    port_flush_deadline = interval.and_then(|interval| {
                                        last_port_push.and_then(|last| last.checked_add(interval))
                                    });
                                }
                            }
                        }
                    }
                    Err(RecvError::Lagged(_)) => {
                        if let Some(monitor) = active.as_ref() {
                            if send_error(
                                &mut writer,
                                "port_values_lagged",
                                "client fell behind the port value stream".into(),
                            )
                            .await
                            .is_err()
                            {
                                break;
                            }
                            pending_port_values.clear();
                            port_flush_deadline = None;
                            last_port_push = Some(tokio::time::Instant::now());
                            let values =
                                port_value_filter.filter(monitor.resolved_ports_snapshot());
                            let envelope = ServerEnvelope {
                                protocol_version: PROTOCOL_VERSION,
                                message: ServerMessage::PortValuesSnapshot { values },
                            };
                            if send_message(&mut writer, envelope).await.is_err() {
                                break;
                            }
                        }
                    }
                    Err(RecvError::Closed) => {
                        port_values_enabled = false;
                    }
                }
            }
            _ = async move {
                match port_flush_at {
                    Some(deadline) => tokio::time::sleep_until(deadline).await,
                    None => std::future::pending::<()>().await,
                }
            }, if port_flush_at.is_some() && port_values_enabled => {
                port_flush_deadline = None;
                let values: Vec<_> = std::mem::take(&mut pending_port_values)
                    .into_values()
                    .collect();
                if !values.is_empty() {
                    last_port_push = Some(tokio::time::Instant::now());
                    let envelope = ServerEnvelope {
                        protocol_version: PROTOCOL_VERSION,
                        message: ServerMessage::PortValues { values },
                    };
                    if send_message(&mut writer, envelope).await.is_err() {
                        break;
                    }
                }
            }
        }
    }
    Ok(())
}

async fn handle_client_message(
    writer: &mut Writer,
    monitor: &Monitor,
    envelope: ClientEnvelope,
) -> Result<(), MonitorError> {
    if envelope.protocol_version != PROTOCOL_VERSION {
        return send_error(
            writer,
            "unsupported_protocol_version",
            format!("server supports protocol version {PROTOCOL_VERSION}"),
        )
        .await;
    }
    match envelope.message {
        ClientMessage::Hello { .. } => {
            send_error(
                writer,
                "unexpected_message",
                "hello has already been completed".into(),
            )
            .await
        }
        ClientMessage::GetTree => match monitor.tree_snapshot() {
            Some(tree) => {
                send_message(
                    writer,
                    ServerEnvelope {
                        protocol_version: PROTOCOL_VERSION,
                        message: ServerMessage::TreeSnapshot { tree },
                    },
                )
                .await
            }
            None => {
                send_error(
                    writer,
                    "snapshot_unavailable",
                    "no tree snapshot has been published".into(),
                )
                .await
            }
        },
        ClientMessage::GetBlackboard => {
            send_message(
                writer,
                ServerEnvelope {
                    protocol_version: PROTOCOL_VERSION,
                    message: ServerMessage::BlackboardSnapshot {
                        blackboard: monitor.blackboard_snapshot(),
                    },
                },
            )
            .await
        }
        ClientMessage::Pause => {
            monitor.pause();
            Ok(())
        }
        ClientMessage::Resume => {
            monitor.resume();
            Ok(())
        }
        ClientMessage::Step => {
            monitor.step();
            Ok(())
        }
        ClientMessage::AddBreakpoint { id, condition } => {
            if monitor.add_breakpoint(id, condition) {
                Ok(())
            } else {
                send_error(
                    writer,
                    "invalid_message",
                    "breakpoint limit exceeded or invalid id".into(),
                )
                .await
            }
        }
        ClientMessage::RemoveBreakpoint { id } => {
            if monitor.remove_breakpoint(&id) {
                Ok(())
            } else {
                send_error(
                    writer,
                    "unknown_breakpoint",
                    format!("no breakpoint with id '{id}'"),
                )
                .await
            }
        }
        ClientMessage::SetBlackboard {
            request_id,
            key,
            value,
            value_type,
        } => {
            if monitor.queue_blackboard_edit(request_id, key, value, value_type) {
                Ok(())
            } else {
                send_error(
                    writer,
                    "invalid_message",
                    "command rejected: queue full or payload too large".into(),
                )
                .await
            }
        }
        ClientMessage::UnsetBlackboard { request_id, key } => {
            if monitor.queue_blackboard_unset(request_id, key) {
                Ok(())
            } else {
                send_error(
                    writer,
                    "invalid_message",
                    "command rejected: queue full or payload too large".into(),
                )
                .await
            }
        }
        ClientMessage::ClearBlackboard { request_id } => {
            if monitor.queue_blackboard_clear(request_id) {
                Ok(())
            } else {
                send_error(
                    writer,
                    "invalid_message",
                    "command rejected: queue full or invalid request id".into(),
                )
                .await
            }
        }
        ClientMessage::Halt { request_id, node } => {
            if monitor.queue_halt(request_id, node) {
                Ok(())
            } else {
                send_error(
                    writer,
                    "invalid_message",
                    "command rejected: queue full or invalid request id".into(),
                )
                .await
            }
        }
        ClientMessage::StartRecording => {
            monitor.start_recording();
            Ok(())
        }
        ClientMessage::StopRecording => {
            monitor.stop_recording();
            Ok(())
        }
        ClientMessage::GetRecording => {
            send_message(
                writer,
                ServerEnvelope {
                    protocol_version: PROTOCOL_VERSION,
                    message: ServerMessage::Recording {
                        events: monitor.recorded_events(),
                    },
                },
            )
            .await
        }
        ClientMessage::GetAuditRecording => {
            send_message(
                writer,
                ServerEnvelope {
                    protocol_version: PROTOCOL_VERSION,
                    message: ServerMessage::AuditRecording {
                        recording: monitor.audit_recording(),
                    },
                },
            )
            .await
        }
        ClientMessage::SetEventTimestamps { .. } => Ok(()),
        ClientMessage::GetNodeModels => {
            send_message(
                writer,
                ServerEnvelope {
                    protocol_version: PROTOCOL_VERSION,
                    message: ServerMessage::NodeModels {
                        models: monitor.node_models(),
                    },
                },
            )
            .await
        }
        ClientMessage::GetPortValuesRecording => {
            send_message(
                writer,
                ServerEnvelope {
                    protocol_version: PROTOCOL_VERSION,
                    message: ServerMessage::PortValuesRecording {
                        records: monitor.recorded_port_values(),
                    },
                },
            )
            .await
        }
        ClientMessage::GetRuntimeXml => match monitor.runtime_xml() {
            Ok(Some(xml)) => {
                send_message(
                    writer,
                    ServerEnvelope {
                        protocol_version: PROTOCOL_VERSION,
                        message: ServerMessage::RuntimeXml { xml },
                    },
                )
                .await
            }
            Ok(None) => {
                send_error(
                    writer,
                    "runtime_xml_unavailable",
                    "no runtime XML provider is configured".into(),
                )
                .await
            }
            Err(message) => send_error(writer, "runtime_xml_error", message).await,
        },
        ClientMessage::GetTreeDefinition => match monitor.tree_definition_xml() {
            Ok(Some(xml)) => {
                send_message(
                    writer,
                    ServerEnvelope {
                        protocol_version: PROTOCOL_VERSION,
                        message: ServerMessage::TreeDefinition { xml },
                    },
                )
                .await
            }
            Ok(None) => {
                send_error(
                    writer,
                    "tree_definition_unavailable",
                    "no tree definition provider is configured".into(),
                )
                .await
            }
            Err(message) => send_error(writer, "tree_definition_error", message).await,
        },
        ClientMessage::GetTreeMetadata => match monitor.tree_metadata_snapshot() {
            Some(metadata) => {
                send_message(
                    writer,
                    ServerEnvelope {
                        protocol_version: PROTOCOL_VERSION,
                        message: ServerMessage::TreeMetadata {
                            metadata: (&metadata).into(),
                        },
                    },
                )
                .await
            }
            None => {
                send_error(
                    writer,
                    "metadata_unavailable",
                    "no tree metadata has been published".into(),
                )
                .await
            }
        },
        ClientMessage::SubscribePortValues { .. } => Ok(()),
        ClientMessage::SetPortValueFilter { .. } => Ok(()),
        ClientMessage::GetPortValues => Ok(()),
        ClientMessage::ReplaceTreeDefinition {
            request_id,
            xml,
            preserve_blackboard,
        } => {
            if monitor.queue_replace_tree(request_id, xml, preserve_blackboard) {
                Ok(())
            } else {
                send_error(
                    writer,
                    "invalid_message",
                    "tree replacement rejected: queue full or XML exceeds limit".into(),
                )
                .await
            }
        }
        ClientMessage::ListTrees | ClientMessage::SelectTree { .. } => {
            send_error(
                writer,
                "unsupported_message",
                "multi-tree messages require a multi-tree monitor server".into(),
            )
            .await
        }
    }
}

async fn recv_text(reader: &mut Reader) -> Option<String> {
    loop {
        match reader.next().await? {
            Ok(Message::Text(text)) => return Some(text.to_string()),
            Ok(Message::Close(_)) => return None,
            Ok(_) => continue,
            Err(_) => return None,
        }
    }
}

/// Constant-time token comparison (fixed-window iteration to avoid early return based on length).
fn token_matches(expected: &str, provided: Option<&str>) -> bool {
    const WINDOW: usize = 4096;
    let Some(provided) = provided else {
        return false;
    };
    let expected = expected.as_bytes();
    let provided = provided.as_bytes();
    let mut diff = u8::from(expected.len() != provided.len());
    let mut index = 0usize;
    while index < WINDOW || (expected.len() > WINDOW && index < expected.len().max(provided.len()))
    {
        let a = expected.get(index).copied().unwrap_or(0);
        let b = provided.get(index).copied().unwrap_or(0);
        diff |= a ^ b;
        index += 1;
    }
    diff == 0
}

async fn send_message(writer: &mut Writer, envelope: ServerEnvelope) -> Result<(), MonitorError> {
    let text =
        serde_json::to_string(&envelope).map_err(|err| MonitorError::WebSocket(err.to_string()))?;
    match tokio::time::timeout(WRITE_TIMEOUT, writer.send(Message::text(text))).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => Err(MonitorError::WebSocket(err.to_string())),
        Err(_) => Err(MonitorError::WebSocket("write timed out".into())),
    }
}

async fn send_error(writer: &mut Writer, code: &str, message: String) -> Result<(), MonitorError> {
    send_message(
        writer,
        ServerEnvelope {
            protocol_version: PROTOCOL_VERSION,
            message: ServerMessage::Error {
                code: code.to_string(),
                message,
            },
        },
    )
    .await
}

/// Toggles real-time event-stream mode; switching to the same mode keeps existing subscriptions and queued events unchanged.
fn set_timestamped_mode(
    enabled: bool,
    timestamped: &mut bool,
    events: &mut tokio::sync::broadcast::Receiver<playact2::ObserverEvent>,
    record_events: &mut tokio::sync::broadcast::Receiver<crate::replay::RecordedMonitorEvent>,
    monitor: &Monitor,
) {
    if enabled == *timestamped {
        return;
    }
    if enabled {
        *record_events = monitor.subscribe_records();
        *timestamped = true;
    } else {
        *events = monitor.subscribe();
        *timestamped = false;
    }
}

#[cfg(test)]
mod tests {
    use super::set_timestamped_mode;
    use crate::Monitor;
    use playact2::{NodeId, NodeState, NodeStateChange, Observer, ObserverEvent};

    #[test]
    fn same_mode_timestamp_toggle_preserves_queued_events() {
        let monitor = Monitor::new();
        let mut timestamped = false;
        let mut events = monitor.subscribe();
        let mut record_events = monitor.subscribe_records();
        set_timestamped_mode(
            true,
            &mut timestamped,
            &mut events,
            &mut record_events,
            &monitor,
        );
        let mut observer = monitor.observer();
        observer.on_event(&ObserverEvent::NodeStateChanged(NodeStateChange {
            node: NodeId::new(0),
            old: NodeState::Idle,
            new: NodeState::Success,
            tick_seq: 1,
        }));
        set_timestamped_mode(
            true,
            &mut timestamped,
            &mut events,
            &mut record_events,
            &monitor,
        );
        assert!(
            record_events.try_recv().is_ok(),
            "same-mode toggle must keep queued record events"
        );
    }
}
