use std::time::Duration;

use playact2_monitor::{Monitor, MonitorServer, MonitorServerConfig};

#[tokio::test]
async fn run_with_shutdown_stops_server_and_releases_listener() {
    let server = MonitorServer::bind(MonitorServerConfig::loopback(0), Monitor::new())
        .await
        .unwrap();
    let addr = server.local_addr().unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let handle = tokio::spawn(server.run_with_shutdown(async move {
        let _ = shutdown_rx.await;
    }));

    let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    drop(stream);

    shutdown_tx.send(()).unwrap();
    let result = tokio::time::timeout(Duration::from_secs(3), handle)
        .await
        .expect("server task should finish after shutdown")
        .unwrap();
    assert!(result.is_ok());
    assert!(tokio::net::TcpStream::connect(addr).await.is_err());
}

#[tokio::test]
async fn run_with_shutdown_returns_when_shutdown_is_already_ready() {
    let server = MonitorServer::bind(MonitorServerConfig::loopback(0), Monitor::new())
        .await
        .unwrap();
    let result = tokio::time::timeout(
        Duration::from_secs(3),
        server.run_with_shutdown(std::future::ready(())),
    )
    .await
    .expect("already-ready shutdown should return immediately");
    assert!(result.is_ok());
}
