use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use playact2::*;
use playact2_monitor::*;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn start(
    config: MonitorServerConfig,
    monitor: Monitor,
) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let server = MonitorServer::bind(config, monitor).await.unwrap();
    let addr = server.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = server.run().await;
    });
    (addr, handle)
}

async fn handshake(addr: SocketAddr) -> Client {
    let (mut ws, _) = connect_async(format!("ws://{addr}")).await.unwrap();
    let hello = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ClientMessage::Hello { token: None },
    };
    ws.send(Message::text(serde_json::to_string(&hello).unwrap()))
        .await
        .unwrap();
    loop {
        if let Some(ServerEnvelope { message, .. }) = recv(&mut ws).await
            && matches!(message, ServerMessage::ControlState { .. })
        {
            break;
        }
    }
    ws
}

async fn recv(ws: &mut Client) -> Option<ServerEnvelope> {
    loop {
        let message = timeout(Duration::from_secs(3), ws.next())
            .await
            .ok()??
            .ok()?;
        if let Message::Text(text) = message {
            let text = text.to_string();
            return Some(serde_json::from_str(&text).unwrap());
        }
        if matches!(message, Message::Close(_)) {
            return None;
        }
    }
}

async fn send(ws: &mut Client, message: ClientMessage) {
    let envelope = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message,
    };
    ws.send(Message::text(serde_json::to_string(&envelope).unwrap()))
        .await
        .unwrap();
}

#[tokio::test]
async fn server_serves_audit_recording_over_protocol() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success().named("root"))
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    let (addr, handle) = start(MonitorServerConfig::loopback(0), monitor).await;
    let mut ws = handshake(addr).await;

    send(&mut ws, ClientMessage::StartRecording).await;
    loop {
        if let Some(ServerEnvelope { message, .. }) = recv(&mut ws).await
            && matches!(
                message,
                ServerMessage::ControlState {
                    recording: true,
                    ..
                }
            )
        {
            break;
        }
    }
    tree.tick_once().unwrap();
    send(&mut ws, ClientMessage::StopRecording).await;
    send(&mut ws, ClientMessage::GetAuditRecording).await;

    let recording = loop {
        match recv(&mut ws).await {
            Some(ServerEnvelope {
                message: ServerMessage::AuditRecording { recording },
                ..
            }) => break recording,
            Some(_) => {}
            None => panic!("connection closed before audit recording"),
        }
    };
    assert!(recording.initial_tree.is_some());
    assert_eq!(recording.events.len(), 3);
    assert_eq!(
        recording.events[0].event,
        MonitorEvent::TreeTickStarted { sequence: 1 }
    );
    assert!(matches!(
        recording.events[2].event,
        MonitorEvent::TreeTickFinished { .. }
    ));
    handle.abort();
}

#[tokio::test]
async fn server_streams_timestamped_events_when_enabled() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success().named("root"))
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    let (addr, handle) = start(MonitorServerConfig::loopback(0), monitor).await;
    let mut ws = handshake(addr).await;
    send(&mut ws, ClientMessage::SetEventTimestamps { enabled: true }).await;
    loop {
        if let Some(ServerEnvelope { message, .. }) = recv(&mut ws).await
            && matches!(message, ServerMessage::EventTimestamps { enabled: true })
        {
            break;
        }
    }
    tree.tick_once().unwrap();

    let mut records = Vec::new();
    while records.len() < 3 {
        match recv(&mut ws).await {
            Some(ServerEnvelope {
                message: ServerMessage::TimestampedEvent { record },
                ..
            }) => records.push(record),
            Some(_) => {}
            None => panic!("connection closed before timestamped events"),
        }
    }
    assert!(matches!(
        records[0].event,
        MonitorEvent::TreeTickStarted { sequence: 1 }
    ));
    assert!(records[2].tick_duration_us.is_some());
    handle.abort();
}

#[tokio::test]
async fn server_sends_configured_heartbeat_messages() {
    let monitor = Monitor::new();
    let config =
        MonitorServerConfig::loopback(0).with_heartbeat_interval(Duration::from_millis(20));
    let (addr, handle) = start(config, monitor).await;
    let mut ws = handshake(addr).await;
    let mut saw_heartbeat = false;
    for _ in 0..10 {
        match recv(&mut ws).await {
            Some(ServerEnvelope {
                message: ServerMessage::Heartbeat { elapsed_ms },
                ..
            }) => {
                let _ = elapsed_ms;
                saw_heartbeat = true;
                break;
            }
            Some(_) => {}
            None => break,
        }
    }
    assert!(saw_heartbeat, "expected heartbeat message");
    handle.abort();
}

#[tokio::test]
async fn server_closes_connection_when_handshake_times_out() {
    let monitor = Monitor::new();
    let config = MonitorServerConfig::loopback(0).with_handshake_timeout(Duration::from_millis(30));
    let (addr, handle) = start(config, monitor).await;
    let (mut ws, _) = connect_async(format!("ws://{addr}")).await.unwrap();
    let result = timeout(Duration::from_millis(800), async {
        loop {
            match ws.next().await {
                None => break true,
                Some(Err(_)) => break true,
                Some(Ok(Message::Close(_))) => break true,
                Some(Ok(_)) => continue,
            }
        }
    })
    .await;
    assert!(
        matches!(result, Ok(true)),
        "expected handshake timeout close"
    );
    handle.abort();
}
