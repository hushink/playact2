use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use playact2::*;
use playact2_monitor::*;
use serde_json::json;
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct TestServer {
    addr: SocketAddr,
    _handle: JoinHandle<()>,
}

impl TestServer {
    async fn start_multi(multi: MultiMonitor) -> Self {
        let config = MonitorServerConfig::loopback(0);
        let server = MonitorServer::bind_multi(config, multi).await.unwrap();
        let addr = server.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = server.run().await;
        });
        Self {
            addr,
            _handle: handle,
        }
    }
}

async fn connect(addr: SocketAddr) -> Client {
    connect_async(format!("ws://{addr}")).await.unwrap().0
}

async fn send_message(ws: &mut Client, message: ClientMessage) {
    let envelope = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message,
    };
    ws.send(Message::text(serde_json::to_string(&envelope).unwrap()))
        .await
        .unwrap();
}

async fn wait_message(
    ws: &mut Client,
    mut predicate: impl FnMut(&ServerMessage) -> bool,
) -> ServerMessage {
    loop {
        let msg = timeout(Duration::from_secs(3), ws.next())
            .await
            .expect("timeout waiting for server message")
            .expect("connection closed")
            .expect("websocket error");
        if let Message::Text(text) = msg {
            let envelope: ServerEnvelope = serde_json::from_str(&text.to_string()).unwrap();
            assert_eq!(envelope.protocol_version, PROTOCOL_VERSION);
            if predicate(&envelope.message) {
                return envelope.message;
            }
        }
    }
}

async fn set_up_trees() -> (MultiMonitor, Tree, Tree) {
    let multi = MultiMonitor::new();
    let alpha = multi.add_tree("alpha");
    let beta = multi.add_tree("beta");
    let mut tree_alpha = TreeBuilder::new()
        .with_observer(Box::new(alpha.observer()))
        .build(always_success().named("alpha_root"))
        .unwrap();
    tree_alpha
        .set_blackboard(&Key::<u32>::new("tree_id"), 1)
        .unwrap();
    let mut tree_beta = TreeBuilder::new()
        .with_observer(Box::new(beta.observer()))
        .build(always_success().named("beta_root"))
        .unwrap();
    tree_beta
        .set_blackboard(&Key::<u32>::new("tree_id"), 2)
        .unwrap();
    (multi, tree_alpha, tree_beta)
}

fn blackboard_value(
    blackboard: &MonitorBlackboardSnapshot,
    key: &str,
) -> Option<serde_json::Value> {
    blackboard
        .entries
        .iter()
        .find(|entry| entry.key == key)
        .and_then(|entry| entry.value.value.clone())
}

#[tokio::test]
async fn multi_tree_server_lists_and_selects_trees() {
    let (multi, tree_alpha, _tree_beta) = set_up_trees().await;
    let server = TestServer::start_multi(multi).await;
    let mut ws = connect(server.addr).await;

    send_message(&mut ws, ClientMessage::Hello { token: None }).await;
    let welcome = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    match welcome {
        ServerMessage::Welcome { capabilities, .. } => {
            assert!(capabilities.contains(&"multi_tree".to_string()));
            assert!(capabilities.contains(&"interactive".to_string()));
        }
        _ => unreachable!(),
    }
    let list = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::TreeList { .. })
    })
    .await;
    match list {
        ServerMessage::TreeList { trees } => assert_eq!(trees, vec!["alpha", "beta"]),
        _ => unreachable!(),
    }

    // No tree selected yet.
    send_message(&mut ws, ClientMessage::GetTree).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Error { .. })
    })
    .await
    {
        ServerMessage::Error { code, .. } => assert_eq!(code, "tree_not_selected"),
        _ => unreachable!(),
    }

    // Select beta.
    send_message(
        &mut ws,
        ClientMessage::SelectTree {
            tree: "beta".into(),
        },
    )
    .await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::TreeSelected { .. })
    })
    .await
    {
        ServerMessage::TreeSelected { tree } => assert_eq!(tree, "beta"),
        _ => unreachable!(),
    }
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;
    send_message(&mut ws, ClientMessage::GetTree).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::TreeSnapshot { .. })
    })
    .await
    {
        ServerMessage::TreeSnapshot { tree } => {
            assert_eq!(tree.nodes[0].name, "beta_root");
        }
        _ => unreachable!(),
    }
    send_message(&mut ws, ClientMessage::GetBlackboard).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::BlackboardSnapshot { .. })
    })
    .await
    {
        ServerMessage::BlackboardSnapshot { blackboard } => {
            assert_eq!(blackboard_value(&blackboard, "tree_id"), Some(json!(2)));
        }
        _ => unreachable!(),
    }

    // Unknown tree keeps the current selection.
    send_message(
        &mut ws,
        ClientMessage::SelectTree {
            tree: "missing".into(),
        },
    )
    .await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Error { .. })
    })
    .await
    {
        ServerMessage::Error { code, .. } => assert_eq!(code, "unknown_tree"),
        _ => unreachable!(),
    }
    send_message(&mut ws, ClientMessage::GetBlackboard).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::BlackboardSnapshot { .. })
    })
    .await
    {
        ServerMessage::BlackboardSnapshot { blackboard } => {
            assert_eq!(blackboard_value(&blackboard, "tree_id"), Some(json!(2)));
        }
        _ => unreachable!(),
    }

    // Switch to alpha and verify its data, list_trees, and live event stream.
    send_message(
        &mut ws,
        ClientMessage::SelectTree {
            tree: "alpha".into(),
        },
    )
    .await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::TreeSelected { .. })
    })
    .await
    {
        ServerMessage::TreeSelected { tree } => assert_eq!(tree, "alpha"),
        _ => unreachable!(),
    }
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;
    send_message(&mut ws, ClientMessage::GetBlackboard).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::BlackboardSnapshot { .. })
    })
    .await
    {
        ServerMessage::BlackboardSnapshot { blackboard } => {
            assert_eq!(blackboard_value(&blackboard, "tree_id"), Some(json!(1)));
        }
        _ => unreachable!(),
    }
    send_message(&mut ws, ClientMessage::ListTrees).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::TreeList { .. })
    })
    .await
    {
        ServerMessage::TreeList { trees } => assert_eq!(trees, vec!["alpha", "beta"]),
        _ => unreachable!(),
    }

    let mut tree_alpha = tree_alpha;
    assert_eq!(tree_alpha.tick_once().unwrap(), NodeState::Success);
    match wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::Event {
                event: MonitorEvent::TreeTickFinished { sequence: 1, .. }
            }
        )
    })
    .await
    {
        ServerMessage::Event { .. } => {}
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn single_tree_server_rejects_multi_tree_messages() {
    let monitor = Monitor::new();
    let tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success().named("root"))
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    let config = MonitorServerConfig::loopback(0);
    let server = MonitorServer::bind(config, monitor).await.unwrap();
    let addr = server.local_addr().unwrap();
    let _handle = tokio::spawn(async move {
        let _ = server.run().await;
    });
    let mut ws = connect(addr).await;
    send_message(&mut ws, ClientMessage::Hello { token: None }).await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;

    send_message(&mut ws, ClientMessage::ListTrees).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Error { .. })
    })
    .await
    {
        ServerMessage::Error { code, .. } => assert_eq!(code, "unsupported_message"),
        _ => unreachable!(),
    }
    send_message(
        &mut ws,
        ClientMessage::SelectTree {
            tree: "root".into(),
        },
    )
    .await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Error { .. })
    })
    .await
    {
        ServerMessage::Error { code, .. } => assert_eq!(code, "unsupported_message"),
        _ => unreachable!(),
    }
}
