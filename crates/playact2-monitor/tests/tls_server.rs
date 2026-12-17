use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use playact2_monitor::*;
use rustls::pki_types::ServerName;
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

#[allow(deprecated)]
fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn self_signed() -> (String, String, rustls::pki_types::CertificateDer<'static>) {
    let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let cert_pem = certified.cert.pem();
    let key_pem = certified.signing_key.serialize_pem();
    let cert_der = certified.cert.der().clone();
    (cert_pem, key_pem, cert_der)
}

async fn connect_tls(
    addr: std::net::SocketAddr,
    cert_der: rustls::pki_types::CertificateDer<'static>,
) -> tokio_tungstenite::WebSocketStream<tokio_rustls::client::TlsStream<tokio::net::TcpStream>> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert_der).unwrap();
    let client_config = rustls::ClientConfig::builder_with_provider(crypto_provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = tokio_rustls::TlsConnector::from(Arc::new(client_config));
    let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    let tls = connector
        .connect(ServerName::try_from("localhost".to_string()).unwrap(), tcp)
        .await
        .unwrap();
    tokio_tungstenite::client_async(format!("wss://localhost:{}/", addr.port()), tls)
        .await
        .unwrap()
        .0
}

#[tokio::test]
async fn tls_server_accepts_wss_handshake() {
    let (cert_pem, key_pem, cert_der) = self_signed();
    let config = MonitorServerConfig::loopback(0).with_tls_pem(cert_pem, key_pem);
    let server = MonitorServer::bind(config, Monitor::new()).await.unwrap();
    let addr = server.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = server.run().await;
    });

    let mut ws = connect_tls(addr, cert_der).await;
    let hello = json!({
        "protocol_version": 1,
        "message": {"type": "hello"}
    });
    ws.send(Message::text(hello.to_string())).await.unwrap();
    let reply = tokio::time::timeout(Duration::from_secs(5), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let text = reply.into_text().unwrap();
    let envelope: ServerEnvelope = serde_json::from_str(&text).unwrap();
    assert!(matches!(envelope.message, ServerMessage::Welcome { .. }));

    handle.abort();
}

#[tokio::test]
async fn invalid_tls_pem_returns_monitor_error() {
    let config = MonitorServerConfig::loopback(0).with_tls_pem("not a cert", "not a key");
    let err = match MonitorServer::bind(config, Monitor::new()).await {
        Ok(_) => panic!("expected TLS configuration error"),
        Err(err) => err,
    };
    assert!(matches!(err, MonitorError::Tls(_)), "{err}");
    assert!(err.to_string().contains("TLS"), "{err}");
}

#[tokio::test]
async fn tls_files_are_loaded_from_paths() {
    let (cert_pem, key_pem, _) = self_signed();
    let dir = std::env::temp_dir();
    let stem = format!("playact2-tls-{}", std::process::id());
    let cert_path = dir.join(format!("{stem}.cert.pem"));
    let key_path = dir.join(format!("{stem}.key.pem"));
    std::fs::write(&cert_path, &cert_pem).unwrap();
    std::fs::write(&key_path, &key_pem).unwrap();

    let config = MonitorServerConfig::loopback(0)
        .with_tls_files(&cert_path, &key_path)
        .unwrap();
    let server = MonitorServer::bind(config, Monitor::new()).await.unwrap();
    assert!(server.local_addr().unwrap().port() > 0);

    let missing = MonitorServerConfig::loopback(0)
        .with_tls_files(dir.join("playact2-missing-cert.pem"), &key_path);
    assert!(missing.is_err());

    let _ = std::fs::remove_file(cert_path);
    let _ = std::fs::remove_file(key_path);
}
