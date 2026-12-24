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
fn recording_captures_port_values_and_replay_state_accumulates() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(sleep(0).named("wait"))
        .unwrap();

    monitor.start_recording();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    monitor.stop_recording();

    let records = monitor.recorded_port_values();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].tick_seq, 1);
    assert_eq!(records[1].tick_seq, 2);
    assert!(records[0].elapsed_us <= records[1].elapsed_us);
    let port = records[0]
        .values
        .iter()
        .find(|value| value.port == "msec")
        .expect("msec port record");
    assert_eq!(port.node, 0);
    assert_eq!(port.value.type_name, std::any::type_name::<u64>());
    assert_eq!(port.value.value, Some(json!(0)));

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(monitor.recorded_port_values().len(), 2);

    let replay = PortValuesReplayState::from_records(&records);
    assert_eq!(replay.tick_sequence, 2);
    assert_eq!(replay.records_applied, 2);
    assert_eq!(replay.elapsed_us, records[1].elapsed_us);
    let port = replay
        .values
        .get(&(0, "msec".to_string()))
        .expect("replayed port");
    assert_eq!(port.value.value, Some(json!(0)));

    assert!(!monitor.audit_recording().events.is_empty());

    monitor.start_recording();
    assert!(monitor.recorded_port_values().is_empty());
    monitor.stop_recording();
}

#[test]
fn port_values_recording_protocol_round_trip_and_schema() {
    assert!(CAPABILITIES.contains(&"port_value_recording"));
    let schema = protocol_schema().to_string();
    assert!(schema.contains("get_port_values_recording"));
    assert!(schema.contains("port_values_recording"));
    assert!(schema.contains("RecordedPortValues"));

    let record = RecordedPortValues {
        elapsed_us: 12,
        tick_seq: 3,
        values: vec![MonitorResolvedPort {
            node: 0,
            port: "msec".into(),
            key: "msec".into(),
            direction: MonitorPortDirection::Input,
            value: MonitorValue {
                type_name: "u64".into(),
                value: Some(json!(0)),
            },
            source: MonitorPortSource::Default,
            tick_seq: 3,
        }],
    };
    let client = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ClientMessage::GetPortValuesRecording,
    };
    assert_eq!(
        serde_json::to_value(&client).unwrap()["message"]["type"],
        "get_port_values_recording"
    );
    let server = ServerEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ServerMessage::PortValuesRecording {
            records: vec![record],
        },
    };
    let json = serde_json::to_value(&server).unwrap();
    assert_eq!(json["message"]["type"], "port_values_recording");
    let back: ServerEnvelope = serde_json::from_value(json).unwrap();
    assert_eq!(back, server);
}

#[tokio::test]
async fn server_returns_recorded_port_values() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(sleep(0).named("wait"))
        .unwrap();
    monitor.start_recording();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    monitor.stop_recording();

    let server = TestServer::start(monitor).await;
    let mut ws = connect(server.addr).await;
    send_message(&mut ws, ClientMessage::Hello { token: None }).await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    let _ = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;
    send_message(&mut ws, ClientMessage::GetPortValuesRecording).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::PortValuesRecording { .. })
    })
    .await
    {
        ServerMessage::PortValuesRecording { records } => {
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].tick_seq, 1);
            assert!(
                records[0]
                    .values
                    .iter()
                    .any(|value| value.port == "msec")
            );
        }
        _ => unreachable!(),
    }
}
