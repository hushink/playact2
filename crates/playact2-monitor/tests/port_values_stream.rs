use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use playact2::*;
use playact2_monitor::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Meters {
    value: f64,
}

impl PortValue for Meters {
    fn from_port_str(text: &str) -> Result<Self, String> {
        text.parse::<f64>()
            .map(|value| Meters { value })
            .map_err(|err| err.to_string())
    }

    fn to_port_str(&self) -> Result<String, String> {
        Ok(self.value.to_string())
    }
}

#[derive(BTNode)]
#[node(name = "MeterProbe", kind = "action")]
struct MeterProbe {
    #[port(input, default = "2.5")]
    distance: Input<Meters>,
}

impl Node for MeterProbe {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let _ = self.distance.get(ctx)?;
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

async fn handshake_single(ws: &mut Client) {
    send_message(ws, ClientMessage::Hello { token: None }).await;
    let welcome = wait_message(ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    match welcome {
        ServerMessage::Welcome { capabilities, .. } => {
            assert!(capabilities.contains(&"tree_metadata".to_string()));
            assert!(capabilities.contains(&"resolved_ports".to_string()));
        }
        _ => unreachable!(),
    }
    let _ = wait_message(ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;
}

fn sample_resolved_port() -> MonitorResolvedPort {
    MonitorResolvedPort {
        node: 0,
        port: "msec".into(),
        key: "msec".into(),
        direction: MonitorPortDirection::Input,
        value: MonitorValue {
            type_name: "u64".into(),
            value: Some(json!(0)),
        },
        source: MonitorPortSource::Default,
        tick_seq: 1,
    }
}

#[test]
fn protocol_declares_metadata_and_port_value_messages() {
    assert!(CAPABILITIES.contains(&"tree_metadata"));
    assert!(CAPABILITIES.contains(&"resolved_ports"));
    let schema = protocol_schema().to_string();
    for expected in [
        "get_tree_metadata",
        "subscribe_port_values",
        "tree_metadata",
        "port_values_subscription",
        "port_values_snapshot",
        "port_values",
    ] {
        assert!(schema.contains(expected), "schema missing {expected}");
    }

    let get_metadata = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ClientMessage::GetTreeMetadata,
    };
    let json = serde_json::to_value(&get_metadata).unwrap();
    assert_eq!(json["message"]["type"], "get_tree_metadata");
    assert_eq!(
        serde_json::from_value::<ClientEnvelope>(json).unwrap(),
        get_metadata
    );

    let subscribe = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ClientMessage::SubscribePortValues { enabled: true },
    };
    let json = serde_json::to_value(&subscribe).unwrap();
    assert_eq!(json["message"]["type"], "subscribe_port_values");
    assert_eq!(json["message"]["enabled"], true);
    assert_eq!(
        serde_json::from_value::<ClientEnvelope>(json).unwrap(),
        subscribe
    );

    let messages = vec![
        ServerMessage::TreeMetadata {
            metadata: MonitorTreeMetadata {
                tree_id: Some("Main".into()),
                root: 0,
                nodes: vec![MonitorNodeMetadata {
                    id: 0,
                    name: "root".into(),
                    full_path: "root".into(),
                    kind: MonitorNodeKind::Action,
                    registration_name: Some("Sleep".into()),
                    ports: vec![MonitorPortBinding {
                        port: "msec".into(),
                        value: "0".into(),
                    }],
                }],
            },
        },
        ServerMessage::PortValuesSubscription { enabled: true },
        ServerMessage::PortValuesSnapshot {
            values: vec![sample_resolved_port()],
        },
        ServerMessage::PortValues {
            values: vec![sample_resolved_port()],
        },
    ];
    for message in &messages {
        let envelope = ServerEnvelope {
            protocol_version: PROTOCOL_VERSION,
            message: message.clone(),
        };
        let json = serde_json::to_value(&envelope).unwrap();
        let back: ServerEnvelope = serde_json::from_value(json).unwrap();
        assert_eq!(&back.message, message);
    }
}

#[test]
fn monitor_captures_port_values_without_subscribers_and_streams_on_subscribe() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(sleep(0).named("wait"))
        .unwrap();

    assert!(monitor.observer().wants_port_values());
    tree.tick_once().unwrap();
    let snapshot = monitor.resolved_ports_snapshot();
    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot[0].node, 0);
    assert_eq!(snapshot[0].port, "msec");
    assert_eq!(snapshot[0].key, "msec");
    assert_eq!(snapshot[0].direction, MonitorPortDirection::Input);
    assert_eq!(snapshot[0].value.type_name, std::any::type_name::<u64>());
    assert_eq!(snapshot[0].value.value, Some(json!(0)));
    assert_eq!(snapshot[0].source, MonitorPortSource::Default);
    assert_eq!(snapshot[0].tick_seq, 1);

    // Subscribing after ticks have already happened still gets streaming updates; dropping the
    // receiver does not turn capture off because another client may subscribe at any time.
    let mut rx = monitor.subscribe_port_values();
    tree.tick_once().unwrap();
    let update = rx.try_recv().expect("port values update");
    assert_eq!(update.tick_seq, 2);
    let port = update
        .values
        .iter()
        .find(|value| value.port == "msec")
        .expect("msec port");
    assert_eq!(port.node, NodeId::new(0));
    assert_eq!(port.key, "msec");
    assert_eq!(port.direction, PortDirection::Input);
    assert_eq!(port.type_name, std::any::type_name::<u64>());
    assert_eq!(port.value.downcast_ref::<u64>(), Some(&0));
    assert_eq!(port.source, PortValueSource::Default);

    drop(rx);
    assert!(monitor.observer().wants_port_values());
    tree.tick_once().unwrap();
    assert_eq!(monitor.resolved_ports_snapshot()[0].tick_seq, 3);
}

#[tokio::test]
async fn server_streams_subscribed_port_values_with_metadata() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(sleep(0).named("wait"))
        .unwrap();
    let server = TestServer::start(monitor.clone()).await;
    let mut ws = connect(server.addr).await;
    handshake_single(&mut ws).await;

    send_message(&mut ws, ClientMessage::GetTreeMetadata).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::TreeMetadata { .. })
    })
    .await
    {
        ServerMessage::TreeMetadata { metadata } => {
            assert_eq!(metadata.root, 0);
            assert_eq!(metadata.nodes.len(), 1);
            let node = &metadata.nodes[0];
            assert_eq!(node.name, "wait");
            assert_eq!(node.full_path, "wait");
            assert_eq!(node.kind, MonitorNodeKind::Action);
            assert_eq!(node.registration_name.as_deref(), Some("Sleep"));
            assert_eq!(
                node.ports,
                vec![MonitorPortBinding {
                    port: "msec".into(),
                    value: "0".into()
                }]
            );
        }
        _ => unreachable!(),
    }

    // Port capture stays active without subscribers, and unsubscribed clients receive no pushes.
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(monitor.resolved_ports_snapshot()[0].tick_seq, 1);

    send_message(
        &mut ws,
        ClientMessage::SubscribePortValues { enabled: true },
    )
    .await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValuesSubscription { .. })
    })
    .await
    {
        ServerMessage::PortValuesSubscription { enabled } => assert!(enabled),
        _ => unreachable!(),
    }
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValuesSnapshot { .. })
    })
    .await
    {
        ServerMessage::PortValuesSnapshot { values } => {
            let port = values.iter().find(|value| value.port == "msec").unwrap();
            assert_eq!(port.value.value, Some(json!(0)));
            assert_eq!(port.tick_seq, 1);
        }
        _ => unreachable!(),
    }

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValues { .. })
    })
    .await
    {
        ServerMessage::PortValues { values } => {
            let port = values
                .iter()
                .find(|value| value.port == "msec")
                .expect("msec port update");
            assert_eq!(port.node, 0);
            assert_eq!(port.key, "msec");
            assert_eq!(port.direction, MonitorPortDirection::Input);
            assert_eq!(port.value.type_name, std::any::type_name::<u64>());
            assert_eq!(port.value.value, Some(json!(0)));
            assert_eq!(port.source, MonitorPortSource::Default);
            assert_eq!(port.tick_seq, 2);
        }
        _ => unreachable!(),
    }

    send_message(
        &mut ws,
        ClientMessage::SubscribePortValues { enabled: false },
    )
    .await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValuesSubscription { .. })
    })
    .await
    {
        ServerMessage::PortValuesSubscription { enabled } => assert!(!enabled),
        _ => unreachable!(),
    }

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let mut saw_finished = false;
    while !saw_finished {
        let msg = timeout(Duration::from_secs(3), ws.next())
            .await
            .expect("timeout waiting for tick finished")
            .expect("connection closed")
            .expect("websocket error");
        let Message::Text(text) = msg else {
            continue;
        };
        let envelope: ServerEnvelope = serde_json::from_str(&text.to_string()).unwrap();
        match envelope.message {
            ServerMessage::Event {
                event: MonitorEvent::TreeTickFinished { sequence: 3, .. },
            } => saw_finished = true,
            ServerMessage::PortValues { .. } | ServerMessage::PortValuesSnapshot { .. } => {
                panic!("received port values after unsubscribing")
            }
            _ => {}
        }
    }
}

#[tokio::test]
async fn server_encodes_custom_port_value_types_with_registered_codecs() {
    let monitor = Monitor::new();
    monitor.register_json_value_codec::<Meters>();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(node(MeterProbe::default()))
        .unwrap();
    let server = TestServer::start(monitor.clone()).await;
    let mut ws = connect(server.addr).await;
    handshake_single(&mut ws).await;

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
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValues { .. })
    })
    .await
    {
        ServerMessage::PortValues { values } => {
            let port = values
                .iter()
                .find(|value| value.port == "distance")
                .expect("distance port update");
            assert_eq!(port.value.type_name, std::any::type_name::<Meters>());
            assert_eq!(port.value.value, Some(json!({ "value": 2.5 })));
            assert_eq!(port.source, MonitorPortSource::Default);
        }
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn multi_tree_server_resubscribes_port_values_across_tree_selection() {
    let multi = MultiMonitor::new();
    let alpha = multi.add_tree("alpha");
    let beta = multi.add_tree("beta");
    let mut tree_alpha = TreeBuilder::new()
        .with_observer(Box::new(alpha.observer()))
        .build(sleep(11).named("alpha_wait"))
        .unwrap();
    let mut tree_beta = TreeBuilder::new()
        .with_observer(Box::new(beta.observer()))
        .build(sleep(22).named("beta_wait"))
        .unwrap();
    let server = TestServer::start_multi(multi).await;
    let mut ws = connect(server.addr).await;

    send_message(&mut ws, ClientMessage::Hello { token: None }).await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::TreeList { .. })
    })
    .await;

    send_message(&mut ws, ClientMessage::GetTreeMetadata).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Error { .. })
    })
    .await
    {
        ServerMessage::Error { code, .. } => assert_eq!(code, "tree_not_selected"),
        _ => unreachable!(),
    }

    send_message(
        &mut ws,
        ClientMessage::SelectTree {
            tree: "alpha".into(),
        },
    )
    .await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::TreeSelected { .. })
    })
    .await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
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

    let _ = tree_alpha.tick_once().unwrap();
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValues { .. })
    })
    .await
    {
        ServerMessage::PortValues { values } => {
            let port = values.iter().find(|value| value.port == "msec").unwrap();
            assert_eq!(port.value.value, Some(json!(11)));
        }
        _ => unreachable!(),
    }

    send_message(
        &mut ws,
        ClientMessage::SelectTree {
            tree: "beta".into(),
        },
    )
    .await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::TreeSelected { .. })
    })
    .await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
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

    send_message(&mut ws, ClientMessage::GetTreeMetadata).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::TreeMetadata { .. })
    })
    .await
    {
        ServerMessage::TreeMetadata { metadata } => {
            assert_eq!(metadata.nodes[0].name, "beta_wait");
        }
        _ => unreachable!(),
    }

    // Ticking the old tree must not leak port values after switching trees.
    let _ = tree_alpha.tick_once().unwrap();
    let _ = tree_beta.tick_once().unwrap();
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValues { .. })
    })
    .await
    {
        ServerMessage::PortValues { values } => {
            let port = values.iter().find(|value| value.port == "msec").unwrap();
            assert_eq!(port.value.value, Some(json!(22)));
            assert_eq!(port.tick_seq, 1);
        }
        _ => unreachable!(),
    }
}
