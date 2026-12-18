use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use playact2::*;
use playact2_monitor::*;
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
    async fn start(monitor: Monitor, token: Option<String>) -> Self {
        let config =
            MonitorServerConfig::new(SocketAddr::from(([127, 0, 0, 1], 0)), token).unwrap();
        let server = MonitorServer::bind(config, monitor).await.unwrap();
        let addr = server.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = server.run().await;
        });
        Self { addr, handle }
    }
}

async fn connect(addr: SocketAddr) -> Client {
    connect_async(format!("ws://{addr}")).await.unwrap().0
}

async fn send_client(ws: &mut Client, message: ClientMessage) {
    let envelope = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message,
    };
    let text = serde_json::to_string(&envelope).unwrap();
    ws.send(Message::text(text)).await.unwrap();
}

async fn complete_handshake(ws: &mut Client) {
    send_client(ws, ClientMessage::Hello { token: None }).await;
    let welcome = recv_server(ws).await.unwrap();
    assert!(matches!(welcome.message, ServerMessage::Welcome { .. }));
    let control = recv_server(ws).await.unwrap();
    assert!(matches!(
        control.message,
        ServerMessage::ControlState { .. }
    ));
}

async fn send_raw(ws: &mut Client, text: &str) {
    ws.send(Message::text(text.to_string())).await.unwrap();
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

fn simple_tree_with_blackboard() -> (Tree, Monitor) {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<u32>::new("answer"), 42)
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    (tree, monitor)
}

#[tokio::test]
async fn handshake_then_tree_and_blackboard_snapshot_requests() {
    let (_tree, monitor) = simple_tree_with_blackboard();
    let server = TestServer::start(monitor, None).await;

    let mut ws = connect(server.addr).await;
    send_client(&mut ws, ClientMessage::Hello { token: None }).await;
    let welcome = recv_server(&mut ws).await.unwrap();
    match welcome.message {
        ServerMessage::Welcome {
            server_version,
            capabilities,
        } => {
            assert!(!server_version.is_empty());
            assert!(capabilities.contains(&"tree_snapshot".to_string()));
            assert!(capabilities.contains(&"state_stream".to_string()));
            assert!(capabilities.contains(&"blackboard_snapshot".to_string()));
            assert!(capabilities.contains(&"interactive".to_string()));
        }
        other => panic!("unexpected message: {other:?}"),
    }
    let control = recv_server(&mut ws).await.unwrap();
    match control.message {
        ServerMessage::ControlState {
            paused,
            pending_steps,
            recording,
            breakpoints,
        } => {
            assert!(!paused);
            assert_eq!(pending_steps, 0);
            assert!(!recording);
            assert!(breakpoints.is_empty());
        }
        other => panic!("unexpected message: {other:?}"),
    }

    send_client(&mut ws, ClientMessage::GetTree).await;
    let reply = recv_server(&mut ws).await.unwrap();
    match reply.message {
        ServerMessage::TreeSnapshot { tree } => {
            assert_eq!(tree.root, 0);
            assert_eq!(tree.nodes.len(), 1);
            assert_eq!(tree.nodes[0].name, "AlwaysSuccess");
            assert_eq!(tree.nodes[0].kind, MonitorNodeKind::Action);
            assert_eq!(tree.nodes[0].state, MonitorNodeState::Idle);
        }
        other => panic!("unexpected message: {other:?}"),
    }

    send_client(&mut ws, ClientMessage::GetBlackboard).await;
    let reply = recv_server(&mut ws).await.unwrap();
    match reply.message {
        ServerMessage::BlackboardSnapshot { blackboard } => {
            let entry = blackboard
                .entries
                .iter()
                .find(|e| e.key == "answer")
                .expect("answer entry");
            assert_eq!(entry.value.value, Some(serde_json::json!(42)));
        }
        other => panic!("unexpected message: {other:?}"),
    }

    server.handle.abort();
}

#[tokio::test]
async fn state_stream_pushes_observer_events_in_order() {
    let (mut tree, monitor) = simple_tree_with_blackboard();
    let server = TestServer::start(monitor, None).await;

    let mut ws = connect(server.addr).await;
    complete_handshake(&mut ws).await;

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut events = Vec::new();
    while events.len() < 3 {
        let envelope = recv_server(&mut ws).await.unwrap();
        match envelope.message {
            ServerMessage::Event { event } => events.push(event),
            other => panic!("unexpected message: {other:?}"),
        }
    }
    assert_eq!(events[0], MonitorEvent::TreeTickStarted { sequence: 1 });
    assert_eq!(
        events[1],
        MonitorEvent::NodeStateChanged {
            node: 0,
            old: MonitorNodeState::Idle,
            new: MonitorNodeState::Success,
            tick_seq: 1,
        }
    );
    assert_eq!(
        events[2],
        MonitorEvent::TreeTickFinished {
            sequence: 1,
            root_state: MonitorNodeState::Success,
        }
    );

    server.handle.abort();
}

#[tokio::test]
async fn handshake_validation_errors_reject_bad_connections() {
    let monitor = Monitor::new();
    let server = TestServer::start(monitor, None).await;

    // Protocol version mismatch
    let mut ws = connect(server.addr).await;
    let bad_version = ClientEnvelope {
        protocol_version: 99,
        message: ClientMessage::Hello { token: None },
    };
    send_raw(&mut ws, &serde_json::to_string(&bad_version).unwrap()).await;
    let reply = recv_server(&mut ws).await.unwrap();
    assert_eq!(reply.protocol_version, PROTOCOL_VERSION);
    match reply.message {
        ServerMessage::Error { code, .. } => assert_eq!(code, "unsupported_protocol_version"),
        other => panic!("unexpected message: {other:?}"),
    }

    // First message is not hello
    let mut ws = connect(server.addr).await;
    send_client(&mut ws, ClientMessage::GetTree).await;
    let reply = recv_server(&mut ws).await.unwrap();
    match reply.message {
        ServerMessage::Error { code, .. } => assert_eq!(code, "hello_expected"),
        other => panic!("unexpected message: {other:?}"),
    }

    // First message is not valid JSON
    let mut ws = connect(server.addr).await;
    send_raw(&mut ws, "{not json").await;
    let reply = recv_server(&mut ws).await.unwrap();
    match reply.message {
        ServerMessage::Error { code, .. } => assert_eq!(code, "invalid_message"),
        other => panic!("unexpected message: {other:?}"),
    }

    server.handle.abort();
}

#[tokio::test]
async fn token_is_required_when_configured() {
    let (_, monitor) = simple_tree_with_blackboard();
    let server = TestServer::start(monitor, Some("secret".into())).await;

    let mut ws = connect(server.addr).await;
    send_client(&mut ws, ClientMessage::Hello { token: None }).await;
    let reply = recv_server(&mut ws).await.unwrap();
    match reply.message {
        ServerMessage::Error { code, .. } => assert_eq!(code, "unauthorized"),
        other => panic!("unexpected message: {other:?}"),
    }

    let mut ws = connect(server.addr).await;
    send_client(
        &mut ws,
        ClientMessage::Hello {
            token: Some("wrong".into()),
        },
    )
    .await;
    let reply = recv_server(&mut ws).await.unwrap();
    match reply.message {
        ServerMessage::Error { code, .. } => assert_eq!(code, "unauthorized"),
        other => panic!("unexpected message: {other:?}"),
    }

    let mut ws = connect(server.addr).await;
    send_client(
        &mut ws,
        ClientMessage::Hello {
            token: Some("secret".into()),
        },
    )
    .await;
    let reply = recv_server(&mut ws).await.unwrap();
    assert!(matches!(reply.message, ServerMessage::Welcome { .. }));

    server.handle.abort();
}

#[tokio::test]
async fn invalid_message_returns_error_without_closing() {
    let (_tree, monitor) = simple_tree_with_blackboard();
    let server = TestServer::start(monitor, None).await;

    let mut ws = connect(server.addr).await;
    complete_handshake(&mut ws).await;

    send_raw(&mut ws, "{not json").await;
    let reply = recv_server(&mut ws).await.unwrap();
    match reply.message {
        ServerMessage::Error { code, .. } => assert_eq!(code, "invalid_message"),
        other => panic!("unexpected message: {other:?}"),
    }

    // The connection is still usable
    send_client(&mut ws, ClientMessage::GetBlackboard).await;
    let reply = recv_server(&mut ws).await.unwrap();
    assert!(matches!(
        reply.message,
        ServerMessage::BlackboardSnapshot { .. }
    ));

    server.handle.abort();
}

#[tokio::test]
async fn get_tree_without_snapshot_returns_error() {
    let server = TestServer::start(Monitor::new(), None).await;

    let mut ws = connect(server.addr).await;
    complete_handshake(&mut ws).await;

    send_client(&mut ws, ClientMessage::GetTree).await;
    let reply = recv_server(&mut ws).await.unwrap();
    match reply.message {
        ServerMessage::Error { code, .. } => assert_eq!(code, "snapshot_unavailable"),
        other => panic!("unexpected message: {other:?}"),
    }

    server.handle.abort();
}
