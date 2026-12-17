use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use playact2_monitor::{
    ClientEnvelope, ClientMessage, Monitor, MonitorServer, MonitorServerConfig, PROTOCOL_VERSION,
};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

#[tokio::test]
async fn shutdown_aborts_active_client_connections() {
    let server = MonitorServer::bind(MonitorServerConfig::loopback(0), Monitor::new())
        .await
        .unwrap();
    let addr = server.local_addr().unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let handle = tokio::spawn(server.run_with_shutdown(async move {
        let _ = shutdown_rx.await;
    }));

    let (mut ws, _) = connect_async(format!("ws://{addr}")).await.unwrap();
    let hello = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ClientMessage::Hello { token: None },
    };
    ws.send(Message::text(serde_json::to_string(&hello).unwrap()))
        .await
        .unwrap();
    for label in ["welcome", "control_state"] {
        let next = tokio::time::timeout(Duration::from_secs(3), ws.next())
            .await
            .unwrap_or_else(|_| panic!("timeout waiting for {label}"))
            .unwrap_or_else(|| panic!("connection closed before {label}"))
            .unwrap_or_else(|_| panic!("{label} error"));
        assert!(matches!(next, Message::Text(_)));
    }

    shutdown_tx.send(()).unwrap();
    let result = tokio::time::timeout(Duration::from_secs(3), handle)
        .await
        .expect("server task should finish after shutdown")
        .unwrap();
    assert!(result.is_ok());

    let closed = tokio::time::timeout(Duration::from_secs(3), ws.next())
        .await
        .expect("client connection should close after server shutdown");
    match closed {
        None | Some(Err(_)) | Some(Ok(Message::Close(_))) => {}
        other => panic!("expected closed connection, got {other:?}"),
    }
}
