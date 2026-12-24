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

#[derive(BTNode)]
#[node(name = "TwoPorts", kind = "action")]
struct TwoPorts {
    #[port(input, default = "1")]
    a: Input<u32>,
    #[port(input, default = "2")]
    b: Input<u32>,
}

impl Node for TwoPorts {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let _ = self.a.get(ctx)?;
        let _ = self.b.get(ctx)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

struct TestServer {
    addr: SocketAddr,
    _handle: JoinHandle<()>,
}

impl TestServer {
    async fn start(monitor: Monitor) -> Self {
        let config = MonitorServerConfig::loopback(0);
        let server = MonitorServer::bind(config, monitor).await.unwrap();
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

async fn handshake(ws: &mut Client) {
    send_message(ws, ClientMessage::Hello { token: None }).await;
    let _ = wait_message(ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    let _ = wait_message(ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;
}

#[test]
fn port_value_filter_protocol_round_trip_and_schema() {
    assert!(CAPABILITIES.contains(&"port_value_filter"));
    let schema = protocol_schema().to_string();
    for expected in ["set_port_value_filter", "port_value_filter"] {
        assert!(schema.contains(expected), "schema missing {expected}");
    }
    let message = ClientMessage::SetPortValueFilter {
        nodes: Some(vec![0]),
        ports: Some(vec!["a".into()]),
        min_interval_ms: Some(50),
    };
    let json = serde_json::to_value(&message).unwrap();
    assert_eq!(json["type"], "set_port_value_filter");
    assert_eq!(json["nodes"], json!([0]));
    assert_eq!(json["min_interval_ms"], json!(50));
    let back: ClientMessage = serde_json::from_value(json).unwrap();
    assert_eq!(back, message);

    let ack = ServerEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ServerMessage::PortValueFilter {
            nodes: Some(vec![0]),
            ports: Some(vec!["a".into()]),
            min_interval_ms: Some(50),
        },
    };
    let json = serde_json::to_value(&ack).unwrap();
    assert_eq!(json["message"]["type"], "port_value_filter");
    let back: ServerEnvelope = serde_json::from_value(json).unwrap();
    assert_eq!(back, ack);
}

#[tokio::test]
async fn server_filters_port_values_by_node_and_port() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(node(TwoPorts::default()))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let server = TestServer::start(monitor).await;
    let mut ws = connect(server.addr).await;
    handshake(&mut ws).await;

    send_message(
        &mut ws,
        ClientMessage::SubscribePortValues { enabled: true },
    )
    .await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValuesSubscription { .. })
    })
    .await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValuesSnapshot { .. })
    })
    .await
    {
        ServerMessage::PortValuesSnapshot { values } => {
            assert!(values.iter().any(|value| value.port == "a"));
            assert!(values.iter().any(|value| value.port == "b"));
        }
        _ => unreachable!(),
    }

    send_message(
        &mut ws,
        ClientMessage::SetPortValueFilter {
            nodes: Some(vec![0]),
            ports: Some(vec!["a".into()]),
            min_interval_ms: None,
        },
    )
    .await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValueFilter { .. })
    })
    .await
    {
        ServerMessage::PortValueFilter {
            nodes,
            ports,
            min_interval_ms,
        } => {
            assert_eq!(nodes, Some(vec![0]));
            assert_eq!(ports, Some(vec!["a".into()]));
            assert_eq!(min_interval_ms, None);
        }
        _ => unreachable!(),
    }
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValuesSnapshot { .. })
    })
    .await
    {
        ServerMessage::PortValuesSnapshot { values } => {
            assert_eq!(values.len(), 1);
            assert_eq!(values[0].port, "a");
        }
        _ => unreachable!(),
    }

    let _tree = tree;
    // Use a separate monitor-side tick call below via a spawned task? Tree is owned here; tick it.
    let mut tree = _tree;
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValues { .. })
    })
    .await
    {
        ServerMessage::PortValues { values } => {
            assert_eq!(values.len(), 1);
            assert_eq!(values[0].port, "a");
            assert_eq!(values[0].tick_seq, 2);
        }
        _ => unreachable!(),
    }

    send_message(
        &mut ws,
        ClientMessage::SetPortValueFilter {
            nodes: None,
            ports: Some(vec!["b".into()]),
            min_interval_ms: None,
        },
    )
    .await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValueFilter { .. })
    })
    .await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValuesSnapshot { .. })
    })
    .await
    {
        ServerMessage::PortValuesSnapshot { values } => {
            assert_eq!(values.len(), 1);
            assert_eq!(values[0].port, "b");
        }
        _ => unreachable!(),
    }
    send_message(&mut ws, ClientMessage::GetPortValues).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValuesSnapshot { .. })
    })
    .await
    {
        ServerMessage::PortValuesSnapshot { values } => {
            assert_eq!(values.len(), 1);
            assert_eq!(values[0].port, "b");
        }
        _ => unreachable!(),
    }

    // Excluding everything yields empty snapshots and no delta pushes.
    send_message(
        &mut ws,
        ClientMessage::SetPortValueFilter {
            nodes: Some(vec![999]),
            ports: None,
            min_interval_ms: None,
        },
    )
    .await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValueFilter { .. })
    })
    .await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValuesSnapshot { .. })
    })
    .await
    {
        ServerMessage::PortValuesSnapshot { values } => assert!(values.is_empty()),
        _ => unreachable!(),
    }
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let saw_finished = timeout(Duration::from_secs(3), async {
        loop {
            let msg = ws.next().await.unwrap().unwrap();
            if let Message::Text(text) = msg {
                let envelope: ServerEnvelope = serde_json::from_str(&text.to_string()).unwrap();
                match envelope.message {
                    ServerMessage::PortValues { .. } => return false,
                    ServerMessage::Event {
                        event: MonitorEvent::TreeTickFinished { sequence: 3, .. },
                    } => return true,
                    _ => {}
                }
            }
        }
    })
    .await
    .unwrap();
    assert!(saw_finished);
}

#[tokio::test]
async fn server_coalesces_port_values_with_min_interval() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(node(TwoPorts::default()))
        .unwrap();
    let server = TestServer::start(monitor).await;
    let mut ws = connect(server.addr).await;
    handshake(&mut ws).await;
    send_message(
        &mut ws,
        ClientMessage::SetPortValueFilter {
            nodes: None,
            ports: None,
            min_interval_ms: Some(150),
        },
    )
    .await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValueFilter { .. })
    })
    .await;
    send_message(
        &mut ws,
        ClientMessage::SubscribePortValues { enabled: true },
    )
    .await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValuesSubscription { .. })
    })
    .await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValuesSnapshot { .. })
    })
    .await;

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValues { .. })
    })
    .await
    {
        ServerMessage::PortValues { values } => {
            assert!(values.iter().all(|value| value.tick_seq == 2));
        }
        _ => unreachable!(),
    }
}
