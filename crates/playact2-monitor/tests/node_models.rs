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

#[test]
fn node_models_round_trip_and_schema() {
    assert!(CAPABILITIES.contains(&"node_models"));
    let schema = protocol_schema().to_string();
    assert!(schema.contains("get_node_models"));
    assert!(schema.contains("node_models"));
    assert!(schema.contains("MonitorNodeModel"));

    let model = MonitorNodeModel {
        id: "Sleep".into(),
        kind: MonitorNodeKind::Action,
        description: Some("sleeps".into()),
        ports: vec![MonitorPortModel {
            name: "msec".into(),
            direction: MonitorPortDirection::Input,
            type_name: Some("u64".into()),
            default_value: None,
            description: Some("duration".into()),
        }],
    };
    let client = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ClientMessage::GetNodeModels,
    };
    assert_eq!(
        serde_json::to_value(&client).unwrap()["message"]["type"],
        "get_node_models"
    );
    let server = ServerEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ServerMessage::NodeModels {
            models: vec![model],
        },
    };
    assert_eq!(
        serde_json::to_value(&server).unwrap()["message"]["type"],
        "node_models"
    );
}

#[test]
fn monitor_publishes_initial_blackboard_and_serves_node_models() {
    let monitor = Monitor::new();
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    monitor.set_node_models(factory.node_models());

    let models = monitor.node_models();
    let sleep = models
        .iter()
        .find(|model| model.id == "Sleep")
        .expect("Sleep model");
    assert_eq!(sleep.kind, MonitorNodeKind::Action);
    assert!(!sleep.description.as_deref().unwrap_or_default().is_empty());
    let msec = sleep
        .ports
        .iter()
        .find(|port| port.name == "msec")
        .expect("msec port");
    assert_eq!(msec.direction, MonitorPortDirection::Input);
    assert!(msec.type_name.as_deref().unwrap_or_default().contains("u64"));

    let mut blackboard = Blackboard::new();
    blackboard.set(&Key::<u32>::new("hp"), 5).unwrap();
    let _tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .with_blackboard(blackboard)
        .build(always_success())
        .unwrap();
    let snapshot = monitor.blackboard_snapshot();
    let hp = snapshot
        .entries
        .iter()
        .find(|entry| entry.key == "hp")
        .expect("initial blackboard entry");
    assert_eq!(hp.value.value, Some(serde_json::json!(5)));
}

#[tokio::test]
async fn server_returns_registered_node_models() {
    let monitor = Monitor::new();
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    monitor.set_node_models(factory.node_models());

    let server = TestServer::start(monitor).await;
    let mut ws = connect(server.addr).await;
    send_message(&mut ws, ClientMessage::Hello { token: None }).await;
    let welcome = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    match welcome {
        ServerMessage::Welcome { capabilities, .. } => {
            assert!(capabilities.contains(&"node_models".to_string()));
        }
        _ => unreachable!(),
    }
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;

    send_message(&mut ws, ClientMessage::GetNodeModels).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::NodeModels { .. })
    })
    .await
    {
        ServerMessage::NodeModels { models } => {
            assert!(models.iter().any(|model| model.id == "Sleep"));
        }
        _ => unreachable!(),
    }
}
