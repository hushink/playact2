use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use playact2::always_success;
use playact2::{Blackboard, Key, NodeState, ObserverEvent, Tree, TreeBuilder, ValueView};
use playact2_monitor::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct TestServer {
    addr: SocketAddr,
    handle: JoinHandle<()>,
}

impl TestServer {
    async fn start(config: MonitorServerConfig, monitor: Monitor) -> Self {
        let server = MonitorServer::bind(config, monitor).await.unwrap();
        let addr = server.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = server.run().await;
        });
        Self { addr, handle }
    }
}

async fn recv_server(ws: &mut Client) -> Option<ServerEnvelope> {
    loop {
        let msg = timeout(Duration::from_secs(3), ws.next()).await.ok()?;
        let msg = msg?.ok()?;
        match msg {
            Message::Text(text) => {
                let text = text.to_string();
                return Some(serde_json::from_str(&text).unwrap());
            }
            Message::Close(_) => return None,
            _ => continue,
        }
    }
}

fn monitor_with_simple_tree() -> (Tree, Monitor) {
    let monitor = Monitor::new();
    let tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    (tree, monitor)
}

#[tokio::test]
async fn set_event_timestamps_rejects_unsupported_protocol_version() {
    let (_tree, monitor) = monitor_with_simple_tree();
    let server = TestServer::start(MonitorServerConfig::loopback(0), monitor).await;
    let (mut ws, _) = connect_async(format!("ws://{}", server.addr))
        .await
        .unwrap();

    let hello = serde_json::json!({
        "protocol_version": PROTOCOL_VERSION,
        "message": {"type": "hello", "token": null}
    });
    ws.send(Message::text(hello.to_string())).await.unwrap();
    assert!(matches!(
        recv_server(&mut ws).await.unwrap().message,
        ServerMessage::Welcome { .. }
    ));
    assert!(matches!(
        recv_server(&mut ws).await.unwrap().message,
        ServerMessage::ControlState { .. }
    ));

    let bad_envelope = serde_json::json!({
        "protocol_version": PROTOCOL_VERSION + 1,
        "message": {"type": "set_event_timestamps", "enabled": true}
    });
    ws.send(Message::text(bad_envelope.to_string()))
        .await
        .unwrap();

    match recv_server(&mut ws).await.unwrap().message {
        ServerMessage::Error { code, .. } => {
            assert_eq!(code, "unsupported_protocol_version");
        }
        other => panic!("expected unsupported_protocol_version error, got {other:?}"),
    }
    server.handle.abort();
}

#[tokio::test]
async fn handshake_timeout_closes_idle_tcp_before_websocket_upgrade() {
    let (_tree, monitor) = monitor_with_simple_tree();
    let config = MonitorServerConfig::loopback(0).with_handshake_timeout(Duration::from_millis(100));
    let server = TestServer::start(config, monitor).await;

    let stream = TcpStream::connect(server.addr).await.unwrap();
    let (mut reader, _writer) = stream.into_split();
    let mut buf = [0u8; 1];
    let read = timeout(Duration::from_secs(2), reader.read(&mut buf)).await;
    match read {
        Ok(Ok(0)) => {}
        Ok(Ok(n)) => panic!("expected server to close idle connection, read {n} bytes"),
        Ok(Err(err)) => panic!("unexpected read error: {err}"),
        Err(_) => panic!("handshake_timeout did not close an idle TCP connection"),
    }
    server.handle.abort();
}

async fn raw_ws_upgrade(addr: SocketAddr, origin: Option<&str>) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let origin = origin
        .map(|value| format!("Origin: {value}\r\n"))
        .unwrap_or_default();
    let request = format!(
        "GET / HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n{origin}\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut buf = vec![0u8; 2048];
    let n = timeout(Duration::from_secs(2), stream.read(&mut buf))
        .await
        .unwrap()
        .unwrap();
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

async fn send_envelope(ws: &mut Client, envelope: &serde_json::Value) {
    ws.send(Message::text(envelope.to_string())).await.unwrap();
}

fn hello_envelope() -> serde_json::Value {
    serde_json::json!({
        "protocol_version": PROTOCOL_VERSION,
        "message": {"type": "hello"}
    })
}

#[tokio::test]
async fn browser_origin_is_rejected_by_default_and_allowlist_works() {
    let (_tree, monitor) = monitor_with_simple_tree();
    let server = TestServer::start(MonitorServerConfig::loopback(0), monitor.clone()).await;
    let response = raw_ws_upgrade(server.addr, Some("http://evil.example")).await;
    assert!(
        !response.contains("101"),
        "cross-site origin must be rejected: {response}"
    );

    let config = MonitorServerConfig::loopback(0)
        .with_allowed_origins(["http://trusted.example"]);
    let server2 = TestServer::start(config, monitor).await;
    let allowed = raw_ws_upgrade(server2.addr, Some("http://trusted.example")).await;
    assert!(allowed.contains("101"), "allowed origin should upgrade: {allowed}");
    let denied = raw_ws_upgrade(server2.addr, Some("http://evil.example")).await;
    assert!(!denied.contains("101"), "other origin must be rejected: {denied}");
    server.handle.abort();
    server2.handle.abort();
}

#[tokio::test]
async fn zero_heartbeat_interval_does_not_break_connection() {
    let config = MonitorServerConfig::loopback(0).with_heartbeat_interval(Duration::ZERO);
    assert_ne!(config.heartbeat_interval(), Some(Duration::ZERO));
    let (_tree, monitor) = monitor_with_simple_tree();
    let server = TestServer::start(config, monitor).await;
    let (mut ws, _) = connect_async(format!("ws://{}", server.addr))
        .await
        .unwrap();
    send_envelope(&mut ws, &hello_envelope()).await;
    assert!(matches!(
        recv_server(&mut ws).await.unwrap().message,
        ServerMessage::Welcome { .. }
    ));
    assert!(matches!(
        recv_server(&mut ws).await.unwrap().message,
        ServerMessage::ControlState { .. }
    ));
    send_envelope(
        &mut ws,
        &serde_json::json!({"protocol_version": 1, "message": {"type": "get_tree"}}),
    )
    .await;
    let next = timeout(Duration::from_secs(2), async {
        loop {
            let message = recv_server(&mut ws).await?;
            if !matches!(
                message.message,
                ServerMessage::Heartbeat { .. } | ServerMessage::Event { .. }
            ) {
                return Some(message);
            }
        }
    })
    .await
    .unwrap();
    assert!(matches!(
        next.unwrap().message,
        ServerMessage::TreeSnapshot { .. }
    ));
    server.handle.abort();
}

#[test]
fn config_debug_redacts_token() {
    let config = MonitorServerConfig::new(
        SocketAddr::from(([0, 0, 0, 0], 1667)),
        Some("super-secret-token".into()),
    )
    .unwrap();
    let text = format!("{config:?}");
    assert!(!text.contains("super-secret-token"), "{text}");
    assert!(
        MonitorServerConfig::loopback(0).handshake_timeout().is_some(),
        "handshake timeout should have a safe default"
    );
}

#[tokio::test]
async fn max_connections_rejects_excess_clients() {
    let (_tree, monitor) = monitor_with_simple_tree();
    let config = MonitorServerConfig::loopback(0).with_max_connections(1);
    let server = TestServer::start(config, monitor).await;
    let first = TcpStream::connect(server.addr).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let result = timeout(Duration::from_millis(800), async {
        match connect_async(format!("ws://{}", server.addr)).await {
            Err(_) => true,
            Ok((mut ws, _)) => {
                send_envelope(&mut ws, &hello_envelope()).await;
                matches!(
                    recv_server(&mut ws).await.map(|message| message.message),
                    None | Some(ServerMessage::Error { .. })
                )
            }
        }
    })
    .await;
    assert_eq!(result.ok(), Some(true), "excess connection should be rejected");
    drop(first);
    server.handle.abort();
}

#[tokio::test]
async fn oversized_client_message_closes_connection() {
    let (_tree, monitor) = monitor_with_simple_tree();
    let config = MonitorServerConfig::loopback(0).with_max_message_size(128);
    let server = TestServer::start(config, monitor).await;
    let (mut ws, _) = connect_async(format!("ws://{}", server.addr))
        .await
        .unwrap();
    send_envelope(&mut ws, &hello_envelope()).await;
    assert!(matches!(
        recv_server(&mut ws).await.unwrap().message,
        ServerMessage::Welcome { .. }
    ));
    assert!(matches!(
        recv_server(&mut ws).await.unwrap().message,
        ServerMessage::ControlState { .. }
    ));
    let huge = format!(
        r#"{{"protocol_version":1,"message":{{"type":"set_event_timestamps","enabled":true,"pad":"{}"}}}}"#,
        "x".repeat(512)
    );
    let send_result = ws.send(Message::text(huge)).await;
    if send_result.is_err() {
        return;
    }
    let closed = timeout(Duration::from_secs(2), async {
        loop {
            match ws.next().await {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break true,
                Some(Ok(_)) => continue,
            }
        }
    })
    .await;
    assert_eq!(closed.ok(), Some(true), "oversized message should terminate connection");
    server.handle.abort();
}

struct ReentrantCodec {
    monitor: Monitor,
}

impl MonitorValueCodec for ReentrantCodec {
    fn type_name(&self) -> &str {
        "reentrant"
    }

    fn encode(&self, _view: &ValueView) -> Option<serde_json::Value> {
        let _ = self.monitor.tree_snapshot();
        None
    }

    fn set_blackboard(
        &self,
        _tree: &mut Tree,
        _key: &str,
        _value: &serde_json::Value,
    ) -> Result<(), String> {
        Err("unused".into())
    }

    fn set_in_blackboard(
        &self,
        _blackboard: &mut playact2::BlackboardMut<'_>,
        _key: &str,
        _value: &serde_json::Value,
    ) -> Result<ObserverEvent, String> {
        Err("unused".into())
    }
}

#[test]
fn reentrant_value_codec_does_not_deadlock_monitor() {
    let monitor = Monitor::new();
    monitor.register_value_codec(ReentrantCodec {
        monitor: monitor.clone(),
    });
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("x"), 1).unwrap();
    let snapshot = bb.snapshot();
    monitor.set_blackboard_snapshot(snapshot);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = monitor.blackboard_snapshot();
        let _ = tx.send(());
    });
    rx.recv_timeout(Duration::from_secs(2))
        .expect("codec re-entering monitor deadlocked");
}

#[test]
fn queued_command_is_audited_when_applied_during_recording() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    assert!(monitor.queue_blackboard_edit(
        Some("early".into()),
        "x",
        serde_json::json!(3),
        Some("i32".into())
    ));
    monitor.start_recording();
    monitor.apply_pending_commands(&mut tree);
    let commands = monitor.recorded_commands();
    assert!(commands.iter().any(|record| matches!(
        &record.action,
        ControlAuditAction::SetBlackboard { key, .. } if key == "x"
    )));
}

#[test]
fn breakpoint_and_command_queue_limits_are_enforced() {
    let monitor = Monitor::new();
    let mut rejected = false;
    for index in 0..5000 {
        if !monitor.add_breakpoint(
            format!("bp{index}"),
            BreakpointCondition::NodeError { node: None },
        ) {
            rejected = true;
            break;
        }
    }
    assert!(rejected, "breakpoint count must be bounded");

    let monitor = Monitor::new();
    let mut rejected = false;
    for index in 0..5000 {
        if !monitor.queue_halt(Some(format!("h{index}")), None) {
            rejected = true;
            break;
        }
    }
    assert!(rejected, "pending command queue must be bounded");

    let monitor = Monitor::new();
    assert!(!monitor.queue_blackboard_edit(
        None,
        "k".repeat(2048),
        serde_json::json!(1),
        Some("i32".into())
    ));
}

#[tokio::test]
async fn stale_raw_events_are_not_replayed_after_timestamp_toggle() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    let server = TestServer::start(MonitorServerConfig::loopback(0), monitor).await;
    let (mut ws, _) = connect_async(format!("ws://{}", server.addr))
        .await
        .unwrap();
    send_envelope(&mut ws, &hello_envelope()).await;
    assert!(matches!(
        recv_server(&mut ws).await.unwrap().message,
        ServerMessage::Welcome { .. }
    ));
    assert!(matches!(
        recv_server(&mut ws).await.unwrap().message,
        ServerMessage::ControlState { .. }
    ));
    send_envelope(
        &mut ws,
        &serde_json::json!({"protocol_version": 1, "message": {"type": "set_event_timestamps", "enabled": true}}),
    )
    .await;
    loop {
        if matches!(
            recv_server(&mut ws).await.unwrap().message,
            ServerMessage::EventTimestamps { enabled: true }
        ) {
            break;
        }
    }
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    send_envelope(
        &mut ws,
        &serde_json::json!({"protocol_version": 1, "message": {"type": "set_event_timestamps", "enabled": false}}),
    )
    .await;
    loop {
        let message = recv_server(&mut ws).await.unwrap().message;
        if matches!(message, ServerMessage::EventTimestamps { enabled: false }) {
            break;
        }
    }
    let stale = timeout(Duration::from_millis(300), async {
        loop {
            match recv_server(&mut ws).await {
                Some(message) => {
                    if matches!(message.message, ServerMessage::Event { .. }) {
                        return true;
                    }
                }
                None => return false,
            }
        }
    })
    .await
    .unwrap_or(false);
    assert!(!stale, "raw events buffered during timestamped mode must be dropped");
    server.handle.abort();
}
