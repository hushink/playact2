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
use tokio::net::TcpListener;
use tokio::sync::broadcast::error::RecvError;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, accept_async};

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
    heartbeat_interval: Option<Duration>,
    handshake_timeout: Option<Duration>,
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
            handshake_timeout: None,
        })
    }

    /// 仅监听 IPv4 loopback（无 token 鉴权）。
    pub fn loopback(port: u16) -> Self {
        Self {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], port)),
            token: None,
            tls: None,
            heartbeat_interval: None,
            handshake_timeout: None,
        }
    }

    pub fn bind_addr(&self) -> SocketAddr {
        self.bind_addr
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// 周期性向已连接客户端发送 `ServerMessage::Heartbeat`。
    pub fn with_heartbeat_interval(mut self, interval: Duration) -> Self {
        self.heartbeat_interval = Some(interval);
        self
    }

    pub fn heartbeat_interval(&self) -> Option<Duration> {
        self.heartbeat_interval
    }

    /// 限制客户端完成 `Hello` 握手的等待时间；超时后关闭连接。
    pub fn with_handshake_timeout(mut self, timeout: Duration) -> Self {
        self.handshake_timeout = Some(timeout);
        self
    }

    pub fn handshake_timeout(&self) -> Option<Duration> {
        self.handshake_timeout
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
    heartbeat_interval: Option<Duration>,
    handshake_timeout: Option<Duration>,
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
                        let _ = handle_connection(
                            stream,
                            monitor,
                            token,
                            heartbeat_interval,
                            handshake_timeout,
                        )
                        .await;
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
    heartbeat_interval: Option<Duration>,
    handshake_timeout: Option<Duration>,
) -> Result<(), MonitorError> {
    let ws = accept_async(stream)
        .await
        .map_err(|err| MonitorError::WebSocket(err.to_string()))?;
    let (mut writer, mut reader) = ws.split();

    let first_text = match handshake_timeout {
        Some(timeout) => tokio::time::timeout(timeout, recv_text(&mut reader))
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
                                    let enabled = *enabled;
                                    timestamped = enabled;
                                    if enabled {
                                        record_events = monitor.subscribe_records();
                                    }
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
            monitor.add_breakpoint(id, condition);
            Ok(())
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
            monitor.queue_blackboard_edit(request_id, key, value, value_type);
            Ok(())
        }
        ClientMessage::UnsetBlackboard { request_id, key } => {
            monitor.queue_blackboard_unset(request_id, key);
            Ok(())
        }
        ClientMessage::ClearBlackboard { request_id } => {
            monitor.queue_blackboard_clear(request_id);
            Ok(())
        }
        ClientMessage::Halt { request_id, node } => {
            monitor.queue_halt(request_id, node);
            Ok(())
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
    let text =
        serde_json::to_string(&envelope).map_err(|err| MonitorError::WebSocket(err.to_string()))?;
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
