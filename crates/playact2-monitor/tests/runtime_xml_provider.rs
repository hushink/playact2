use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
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
fn xml_provider_protocol_round_trip_and_schema() {
    assert!(CAPABILITIES.contains(&"runtime_xml"));
    assert!(CAPABILITIES.contains(&"tree_definition"));
    let schema = protocol_schema().to_string();
    for expected in [
        "get_runtime_xml",
        "get_tree_definition",
        "runtime_xml",
        "tree_definition",
    ] {
        assert!(schema.contains(expected), "schema missing {expected}");
    }

    let client = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ClientMessage::GetRuntimeXml,
    };
    assert_eq!(
        serde_json::to_value(&client).unwrap()["message"]["type"],
        "get_runtime_xml"
    );
    let client = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ClientMessage::GetTreeDefinition,
    };
    assert_eq!(
        serde_json::to_value(&client).unwrap()["message"]["type"],
        "get_tree_definition"
    );
    for message in [
        ServerMessage::RuntimeXml {
            xml: "<root/>".into(),
        },
        ServerMessage::TreeDefinition {
            xml: "<root definition/>".into(),
        },
    ] {
        let envelope = ServerEnvelope {
            protocol_version: PROTOCOL_VERSION,
            message: message.clone(),
        };
        let json = serde_json::to_value(&envelope).unwrap();
        let back: ServerEnvelope = serde_json::from_value(json).unwrap();
        assert_eq!(back.message, message);
    }
}

#[tokio::test]
async fn server_serves_configured_xml_providers() {
    let monitor = Monitor::new();
    let server = TestServer::start(monitor.clone()).await;
    let mut ws = connect(server.addr).await;
    handshake(&mut ws).await;

    send_message(&mut ws, ClientMessage::GetRuntimeXml).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Error { .. })
    })
    .await
    {
        ServerMessage::Error { code, .. } => assert_eq!(code, "runtime_xml_unavailable"),
        _ => unreachable!(),
    }
    send_message(&mut ws, ClientMessage::GetTreeDefinition).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Error { .. })
    })
    .await
    {
        ServerMessage::Error { code, .. } => assert_eq!(code, "tree_definition_unavailable"),
        _ => unreachable!(),
    }

    monitor.set_runtime_xml_provider(|| Ok("<root live=\"1\"/>".into()));
    monitor.set_tree_definition_provider(|| Ok("<root definition=\"1\"/>".into()));

    send_message(&mut ws, ClientMessage::GetRuntimeXml).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::RuntimeXml { .. })
    })
    .await
    {
        ServerMessage::RuntimeXml { xml } => assert_eq!(xml, "<root live=\"1\"/>"),
        _ => unreachable!(),
    }
    send_message(&mut ws, ClientMessage::GetTreeDefinition).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::TreeDefinition { .. })
    })
    .await
    {
        ServerMessage::TreeDefinition { xml } => assert_eq!(xml, "<root definition=\"1\"/>"),
        _ => unreachable!(),
    }

    monitor.set_runtime_xml_provider(|| Err("not ready".into()));
    send_message(&mut ws, ClientMessage::GetRuntimeXml).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Error { .. })
    })
    .await
    {
        ServerMessage::Error { code, message } => {
            assert_eq!(code, "runtime_xml_error");
            assert_eq!(message, "not ready");
        }
        _ => unreachable!(),
    }
}
