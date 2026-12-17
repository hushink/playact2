//! WebSocket 监控服务器：支持 v1（只读观测）与 v2（交互控制）协议。

use std::error::Error as StdError;
use std::fmt;
use std::net::SocketAddr;

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast::error::RecvError;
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

/// 服务器配置与安全策略。
#[derive(Debug, Clone)]
pub struct MonitorServerConfig {
    bind_addr: SocketAddr,
    token: Option<String>,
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
        Ok(Self { bind_addr, token })
    }

    /// 仅监听 IPv4 loopback（无 token 鉴权）。
    pub fn loopback(port: u16) -> Self {
        Self {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], port)),
            token: None,
        }
    }

    pub fn bind_addr(&self) -> SocketAddr {
        self.bind_addr
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }
}

/// WebSocket 监控服务器。
pub struct MonitorServer {
    listener: TcpListener,
    monitor: Monitor,
    token: Option<String>,
}

impl MonitorServer {
    /// 绑定监听地址。
    pub async fn bind(config: MonitorServerConfig, monitor: Monitor) -> Result<Self, MonitorError> {
        let listener = TcpListener::bind(config.bind_addr).await?;
        Ok(Self {
            listener,
            monitor,
            token: config.token,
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
                    connections.spawn(async move {
                        let _ = handle_connection(stream, monitor, token).await;
                    });
                }
            }
        }
    }
}

type Writer = SplitSink<WebSocketStream<TcpStream>, Message>;
type Reader = SplitStream<WebSocketStream<TcpStream>>;

async fn handle_connection(
    stream: TcpStream,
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
