//! WebSocket 监控服务器：单一协议同时支持只读观测与交互控制。

use std::error::Error as StdError;
use std::fmt;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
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

use crate::monitor::Monitor;
use crate::protocol::{
    CAPABILITIES, ClientEnvelope, ClientMessage, PROTOCOL_VERSION, ServerEnvelope, ServerMessage,
};

/// 监控服务器错误。
#[derive(Debug)]
pub enum MonitorError {
    /// 绑定非 loopback 地址但未提供非空 token。
    TokenRequired { addr: SocketAddr },
    /// 网络/套接字错误。
    Io(std::io::Error),
    /// WebSocket / JSON 编码错误。
    WebSocket(String),
    /// TLS 配置或握手错误。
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

#[derive(Clone)]
struct ConnectionSettings {
    token: Option<String>,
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

/// 服务器配置与安全策略。
#[derive(Clone)]
pub struct MonitorServerConfig {
    bind_addr: SocketAddr,
    token: Option<String>,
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
    /// 校验安全策略：非 loopback 地址必须提供非空 token。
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
            tls: None,
            heartbeat_interval: None,
            handshake_timeout: Some(Duration::from_secs(10)),
            allowed_origins: Vec::new(),
            max_connections: DEFAULT_MAX_CONNECTIONS,
            max_message_size: DEFAULT_MAX_MESSAGE_SIZE,
        })
    }

    /// 仅监听 IPv4 loopback（无 token 鉴权）。
    pub fn loopback(port: u16) -> Self {
        Self {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], port)),
            token: None,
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

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// 周期性向已连接客户端发送 `ServerMessage::Heartbeat`（零间隔将钳制为 1ms）。
    pub fn with_heartbeat_interval(mut self, interval: Duration) -> Self {
        self.heartbeat_interval = Some(interval.max(Duration::from_millis(1)));
        self
    }

    pub fn heartbeat_interval(&self) -> Option<Duration> {
        self.heartbeat_interval
    }

    /// 限制客户端完成 TLS/WebSocket/`Hello` 握手的等待时间；超时后关闭连接。
    pub fn with_handshake_timeout(mut self, timeout: Duration) -> Self {
        self.handshake_timeout = Some(timeout.max(Duration::from_millis(1)));
        self
    }

    pub fn handshake_timeout(&self) -> Option<Duration> {
        self.handshake_timeout
    }

    /// 允许的浏览器 `Origin` 列表；默认拒绝带 `Origin` 头的跨站 WebSocket 请求。
    pub fn with_allowed_origins<I, S>(mut self, origins: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.allowed_origins = origins.into_iter().map(Into::into).collect();
        self
    }

    /// 最大并发连接数（至少为 1，默认 64）。
    pub fn with_max_connections(mut self, max_connections: usize) -> Self {
        self.max_connections = max_connections.max(1);
        self
    }

    /// 单条入站 WebSocket 消息/帧的最大字节数（至少为 64，默认 1 MiB）。
    pub fn with_max_message_size(mut self, bytes: usize) -> Self {
        self.max_message_size = bytes.max(64);
        self
    }

    /// 使用 PEM 文本启用 TLS（`wss://`）；证书必须为 X.509，私钥支持 PKCS#8/ECDSA/RSA PEM。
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

    /// 从 PEM 文件路径加载 TLS 证书与私钥；读取失败返回错误。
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

    /// 启用 mTLS：要求客户端提供由指定 CA PEM 签发并通过验证的客户端证书。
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

    /// 从 PEM 文件加载客户端 CA 证书并启用 mTLS；读取失败返回错误。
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

/// WebSocket 监控服务器。
pub struct MonitorServer {
    listener: TcpListener,
    monitor: Monitor,
    token: Option<String>,
    tls: Option<TlsAcceptor>,
    heartbeat_interval: Option<Duration>,
    handshake_timeout: Option<Duration>,
    allowed_origins: Arc<Vec<String>>,
    max_connections: usize,
    max_message_size: usize,
}

impl MonitorServer {
    /// 绑定监听地址。
    pub async fn bind(config: MonitorServerConfig, monitor: Monitor) -> Result<Self, MonitorError> {
        let tls = match config.tls {
            Some(credentials) => Some(build_tls_acceptor(credentials)?),
            None => None,
        };
        let listener = TcpListener::bind(config.bind_addr).await?;
        Ok(Self {
            listener,
            monitor,
            token: config.token,
            tls,
            heartbeat_interval: config.heartbeat_interval,
            handshake_timeout: config.handshake_timeout,
            allowed_origins: Arc::new(config.allowed_origins),
            max_connections: config.max_connections,
            max_message_size: config.max_message_size,
        })
    }

    /// 实际绑定的本地地址（端口 0 时可取得系统分配端口）。
    pub fn local_addr(&self) -> Result<SocketAddr, MonitorError> {
        self.listener.local_addr().map_err(MonitorError::Io)
    }

    /// 运行接受连接循环（永不返回，直到任务被取消或发生监听错误）。
    pub async fn run(self) -> Result<(), MonitorError> {
        self.run_with_shutdown(std::future::pending()).await
    }

    /// 运行接受连接循环，直到 `shutdown` future 完成（返回 `Ok(())`）或发生监听错误；
    /// 关闭后监听套接字被释放、不再接受新连接，并中止/回收所有活动连接任务。
    pub async fn run_with_shutdown<F>(self, shutdown: F) -> Result<(), MonitorError>
    where
        F: std::future::Future<Output = ()>,
    {
        let MonitorServer {
            listener,
            monitor,
            token,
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
                    let (stream, _peer) = accepted?;
                    if connections.len() >= max_connections {
                        drop(stream);
                        continue;
                    }
                    let monitor = monitor.clone();
                    let tls = tls.clone();
                    let settings = ConnectionSettings {
                        token: token.clone(),
                        allowed_origins: Arc::clone(&allowed_origins),
                        max_message_size,
                        heartbeat_interval,
                        handshake_timeout,
                    };
                    connections.spawn(async move {
                        let _ = handle_connection(stream, tls, monitor, settings).await;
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
    tls: Option<TlsAcceptor>,
    monitor: Monitor,
    settings: ConnectionSettings,
) -> Result<(), MonitorError> {
    let ConnectionSettings {
        token,
        allowed_origins,
        max_message_size,
        heartbeat_interval,
        handshake_timeout,
    } = settings;
    let deadline = handshake_timeout.map(|timeout| tokio::time::Instant::now() + timeout);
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
    if let Some(expected) = &token
        && !token_matches(expected, client_token.as_deref())
    {
        let _ = send_error(
            &mut writer,
            "unauthorized",
            "invalid or missing token".into(),
        )
        .await;
        return Ok(());
    }

    // 先订阅事件与控制通知再发送 welcome，避免丢失握手后立即发生的事件。
    let mut events = monitor.subscribe();
    let mut control_events = monitor.subscribe_control();
    send_message(
        &mut writer,
        ServerEnvelope {
            protocol_version: PROTOCOL_VERSION,
            message: ServerMessage::Welcome {
                server_version: env!("CARGO_PKG_VERSION").to_string(),
                capabilities: CAPABILITIES.iter().map(|s| s.to_string()).collect(),
            },
        },
    )
    .await?;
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

    let mut heartbeat_timer = heartbeat_interval.map(tokio::time::interval);
    if let Some(timer) = &mut heartbeat_timer {
        timer.tick().await;
    }
    let has_heartbeat = heartbeat_timer.is_some();
    let connection_started = Instant::now();
    let mut timestamped = false;
    let mut record_events = monitor.subscribe_records();

    loop {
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
                                if let ClientMessage::SetEventTimestamps { enabled } = &envelope.message {
                                    if envelope.protocol_version != PROTOCOL_VERSION {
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
                                    let enabled = *enabled;
                                    set_timestamped_mode(
                                        enabled,
                                        &mut timestamped,
                                        &mut events,
                                        &mut record_events,
                                        &monitor,
                                    );
                                    let ack = ServerEnvelope {
                                        protocol_version: PROTOCOL_VERSION,
                                        message: ServerMessage::EventTimestamps { enabled },
                                    };
                                    if send_message(&mut writer, ack).await.is_err() {
                                        break;
                                    }
                                    continue;
                                }
                                if handle_client_message(&mut writer, &monitor, envelope).await.is_err() {
                                    break;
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
                        let envelope = ServerEnvelope {
                            protocol_version: PROTOCOL_VERSION,
                            message: ServerMessage::Event { event: monitor.monitor_event(event) },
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

/// 常量时间比较 token（固定窗口迭代以避免按长度提前返回）。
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

/// 切换实时事件流模式；同模式切换保持现有订阅与排队事件不变。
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
