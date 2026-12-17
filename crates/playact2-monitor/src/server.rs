//! WebSocket 监控服务器：支持 v1（只读观测）与 v2（交互控制）协议。

use std::error::Error as StdError;
use std::fmt;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::broadcast::error::RecvError;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, accept_async};

use crate::monitor::Monitor;
use crate::protocol::{
    CAPABILITIES, ClientEnvelope, ClientMessage, PROTOCOL_VERSION, ServerEnvelope, ServerMessage,
};
use crate::protocol_v2::{
    CAPABILITIES_V2, ClientEnvelopeV2, ClientMessageV2, PROTOCOL_VERSION_V2, ServerEnvelopeV2,
    ServerMessageV2,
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
struct TlsCredentials {
    cert_pem: Vec<u8>,
    key_pem: Vec<u8>,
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
#[derive(Debug, Clone)]
pub struct MonitorServerConfig {
    bind_addr: SocketAddr,
    token: Option<String>,
    tls: Option<TlsCredentials>,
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
        })
    }

    /// 仅监听 IPv4 loopback（无 token 鉴权）。
    pub fn loopback(port: u16) -> Self {
        Self {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], port)),
            token: None,
            tls: None,
        }
    }

    pub fn bind_addr(&self) -> SocketAddr {
        self.bind_addr
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// 使用 PEM 文本启用 TLS（`wss://`）；证书必须为 X.509，私钥支持 PKCS#8/ECDSA/RSA PEM。
    pub fn with_tls_pem(
        mut self,
        cert_pem: impl Into<Vec<u8>>,
        key_pem: impl Into<Vec<u8>>,
    ) -> Self {
        self.tls = Some(TlsCredentials {
            cert_pem: cert_pem.into(),
            key_pem: key_pem.into(),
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
        self.tls = Some(TlsCredentials { cert_pem, key_pem });
        Ok(self)
    }
}

#[allow(deprecated)]
fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn build_tls_acceptor(credentials: TlsCredentials) -> Result<TlsAcceptor, MonitorError> {
    let certs = rustls_pemfile::certs(&mut std::io::Cursor::new(credentials.cert_pem))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| MonitorError::Tls(format!("failed to parse TLS certificate: {err}")))?;
    if certs.is_empty() {
        return Err(MonitorError::Tls(
            "no certificates found in TLS certificate PEM".into(),
        ));
    }
    let key = rustls_pemfile::private_key(&mut std::io::Cursor::new(credentials.key_pem))
        .map_err(|err| MonitorError::Tls(format!("failed to parse TLS private key: {err}")))?
        .ok_or_else(|| MonitorError::Tls("no private key found in TLS private key PEM".into()))?;
    let config = rustls::ServerConfig::builder_with_provider(crypto_provider())
        .with_safe_default_protocol_versions()
        .map_err(|err| MonitorError::Tls(format!("failed to configure TLS versions: {err}")))?
        .with_no_client_auth()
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
                    let monitor = monitor.clone();
                    let token = token.clone();
                    let tls = tls.clone();
                    connections.spawn(async move {
                        let stream: Stream = match tls {
                            Some(acceptor) => match acceptor.accept(stream).await {
                                Ok(stream) => Box::new(stream),
                                Err(_) => return,
                            },
                            None => Box::new(stream),
                        };
                        let _ = handle_connection(stream, monitor, token).await;
                    });
                }
            }
        }
    }
}

trait AsyncStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncStream for T {}

type Stream = Box<dyn AsyncStream>;
type Writer = SplitSink<WebSocketStream<Stream>, Message>;
type Reader = SplitStream<WebSocketStream<Stream>>;

async fn handle_connection(
    stream: Stream,
    monitor: Monitor,
    token: Option<String>,
) -> Result<(), MonitorError> {
    let ws = accept_async(stream)
        .await
        .map_err(|err| MonitorError::WebSocket(err.to_string()))?;
    let (writer, mut reader) = ws.split();

    let Some(first_text) = recv_text(&mut reader).await else {
        return Ok(());
    };
    let is_v2 = serde_json::from_str::<serde_json::Value>(&first_text)
        .ok()
        .and_then(|value| value.get("protocol_version").and_then(|v| v.as_u64()))
        == Some(PROTOCOL_VERSION_V2 as u64);

    if is_v2 {
        serve_v2(writer, reader, first_text, monitor, token).await
    } else {
        serve_v1(writer, reader, &first_text, monitor, token).await
    }
}

async fn serve_v1(
    mut writer: Writer,
    mut reader: Reader,
    first_text: &str,
    monitor: Monitor,
    token: Option<String>,
) -> Result<(), MonitorError> {
    // 握手：第一条消息必须是 hello
    let envelope: ClientEnvelope = match serde_json::from_str(first_text) {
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

    // 先订阅事件再发送 welcome，避免丢失握手后立即发生的事件。
    let mut events = monitor.subscribe();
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

    loop {
        tokio::select! {
            incoming = reader.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let text = text.to_string();
                        match serde_json::from_str::<ClientEnvelope>(&text) {
                            Ok(envelope) => {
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
            event = events.recv() => {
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
        }
    }
    Ok(())
}

async fn serve_v2(
    mut writer: Writer,
    mut reader: Reader,
    first_text: String,
    monitor: Monitor,
    token: Option<String>,
) -> Result<(), MonitorError> {
    let envelope: ClientEnvelopeV2 = match serde_json::from_str(&first_text) {
        Ok(envelope) => envelope,
        Err(_) => {
            let _ = send_v2_error(
                &mut writer,
                "invalid_message",
                "expected a valid v2 client envelope".into(),
            )
            .await;
            return Ok(());
        }
    };
    if envelope.protocol_version != PROTOCOL_VERSION_V2 {
        let _ = send_v2_error(
            &mut writer,
            "unsupported_protocol_version",
            format!("server supports protocol version {PROTOCOL_VERSION_V2}"),
        )
        .await;
        return Ok(());
    }
    let ClientMessageV2::Hello {
        token: client_token,
    } = envelope.message
    else {
        let _ = send_v2_error(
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
        let _ = send_v2_error(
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
    send_v2(
        &mut writer,
        ServerEnvelopeV2 {
            protocol_version: PROTOCOL_VERSION_V2,
            message: ServerMessageV2::Welcome {
                server_version: env!("CARGO_PKG_VERSION").to_string(),
                capabilities: CAPABILITIES_V2.iter().map(|s| s.to_string()).collect(),
            },
        },
    )
    .await?;
    let initial = monitor.control_state();
    send_v2(
        &mut writer,
        ServerEnvelopeV2 {
            protocol_version: PROTOCOL_VERSION_V2,
            message: ServerMessageV2::ControlState {
                paused: initial.paused,
                pending_steps: initial.pending_steps,
                recording: initial.recording,
                breakpoints: initial.breakpoints,
            },
        },
    )
    .await?;

    loop {
        tokio::select! {
            incoming = reader.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let text = text.to_string();
                        match serde_json::from_str::<ClientEnvelopeV2>(&text) {
                            Ok(envelope) => {
                                if handle_client_message_v2(&mut writer, &monitor, envelope).await.is_err() {
                                    break;
                                }
                            }
                            Err(_) => {
                                if send_v2_error(&mut writer, "invalid_message", "cannot parse client envelope".into()).await.is_err() {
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
            event = events.recv() => {
                match event {
                    Ok(event) => {
                        let envelope = ServerEnvelopeV2 {
                            protocol_version: PROTOCOL_VERSION_V2,
                            message: ServerMessageV2::Event { event: monitor.monitor_event(event) },
                        };
                        if send_v2(&mut writer, envelope).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Lagged(_)) => {
                        if send_v2_error(&mut writer, "events_lagged", "client fell behind the event stream".into()).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
            note = control_events.recv() => {
                match note {
                    Ok(notification) => {
                        let envelope = ServerEnvelopeV2 {
                            protocol_version: PROTOCOL_VERSION_V2,
                            message: ServerMessageV2::from_control(notification),
                        };
                        if send_v2(&mut writer, envelope).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Lagged(_)) => {
                        if send_v2_error(&mut writer, "control_lagged", "client fell behind control notifications".into()).await.is_err() {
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
    }
}

async fn handle_client_message_v2(
    writer: &mut Writer,
    monitor: &Monitor,
    envelope: ClientEnvelopeV2,
) -> Result<(), MonitorError> {
    if envelope.protocol_version != PROTOCOL_VERSION_V2 {
        return send_v2_error(
            writer,
            "unsupported_protocol_version",
            format!("server supports protocol version {PROTOCOL_VERSION_V2}"),
        )
        .await;
    }
    match envelope.message {
        ClientMessageV2::Hello { .. } => {
            send_v2_error(
                writer,
                "unexpected_message",
                "hello has already been completed".into(),
            )
            .await
        }
        ClientMessageV2::GetTree => match monitor.tree_snapshot() {
            Some(tree) => {
                send_v2(
                    writer,
                    ServerEnvelopeV2 {
                        protocol_version: PROTOCOL_VERSION_V2,
                        message: ServerMessageV2::TreeSnapshot { tree },
                    },
                )
                .await
            }
            None => {
                send_v2_error(
                    writer,
                    "snapshot_unavailable",
                    "no tree snapshot has been published".into(),
                )
                .await
            }
        },
        ClientMessageV2::GetBlackboard => {
            send_v2(
                writer,
                ServerEnvelopeV2 {
                    protocol_version: PROTOCOL_VERSION_V2,
                    message: ServerMessageV2::BlackboardSnapshot {
                        blackboard: monitor.blackboard_snapshot(),
                    },
                },
            )
            .await
        }
        ClientMessageV2::Pause => {
            monitor.pause();
            Ok(())
        }
        ClientMessageV2::Resume => {
            monitor.resume();
            Ok(())
        }
        ClientMessageV2::Step => {
            monitor.step();
            Ok(())
        }
        ClientMessageV2::AddBreakpoint { id, condition } => {
            monitor.add_breakpoint(id, condition);
            Ok(())
        }
        ClientMessageV2::RemoveBreakpoint { id } => {
            if monitor.remove_breakpoint(&id) {
                Ok(())
            } else {
                send_v2_error(
                    writer,
                    "unknown_breakpoint",
                    format!("no breakpoint with id '{id}'"),
                )
                .await
            }
        }
        ClientMessageV2::SetBlackboard {
            request_id,
            key,
            value,
            value_type,
        } => {
            monitor.queue_blackboard_edit(request_id, key, value, value_type);
            Ok(())
        }
        ClientMessageV2::UnsetBlackboard { request_id, key } => {
            monitor.queue_blackboard_unset(request_id, key);
            Ok(())
        }
        ClientMessageV2::ClearBlackboard { request_id } => {
            monitor.queue_blackboard_clear(request_id);
            Ok(())
        }
        ClientMessageV2::Halt { request_id, node } => {
            monitor.queue_halt(request_id, node);
            Ok(())
        }
        ClientMessageV2::StartRecording => {
            monitor.start_recording();
            Ok(())
        }
        ClientMessageV2::StopRecording => {
            monitor.stop_recording();
            Ok(())
        }
        ClientMessageV2::GetRecording => {
            send_v2(
                writer,
                ServerEnvelopeV2 {
                    protocol_version: PROTOCOL_VERSION_V2,
                    message: ServerMessageV2::Recording {
                        events: monitor.recorded_events(),
                    },
                },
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

/// 常量时间比较 token（仅长度信息可能泄漏）。
fn token_matches(expected: &str, provided: Option<&str>) -> bool {
    let Some(provided) = provided else {
        return false;
    };
    let expected = expected.as_bytes();
    let provided = provided.as_bytes();
    if expected.len() != provided.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in expected.iter().zip(provided.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

async fn send_message(writer: &mut Writer, envelope: ServerEnvelope) -> Result<(), MonitorError> {
    send_text(writer, &envelope).await
}

async fn send_v2(writer: &mut Writer, envelope: ServerEnvelopeV2) -> Result<(), MonitorError> {
    send_text(writer, &envelope).await
}

async fn send_text<T: serde::Serialize>(
    writer: &mut Writer,
    envelope: &T,
) -> Result<(), MonitorError> {
    let text =
        serde_json::to_string(envelope).map_err(|err| MonitorError::WebSocket(err.to_string()))?;
    writer
        .send(Message::text(text))
        .await
        .map_err(|err| MonitorError::WebSocket(err.to_string()))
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

async fn send_v2_error(
    writer: &mut Writer,
    code: &str,
    message: String,
) -> Result<(), MonitorError> {
    send_v2(
        writer,
        ServerEnvelopeV2 {
            protocol_version: PROTOCOL_VERSION_V2,
            message: ServerMessageV2::Error {
                code: code.to_string(),
                message,
            },
        },
    )
    .await
}
