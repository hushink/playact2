use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use playact2_monitor::*;
use rcgen::{BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair};
use rustls::pki_types::{PrivatePkcs8KeyDer, ServerName};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

#[allow(deprecated)]
fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

struct MtlsMaterial {
    ca_pem: String,
    ca_cert_der: rustls::pki_types::CertificateDer<'static>,
    server_cert_pem: String,
    server_key_pem: String,
    client_cert_der: rustls::pki_types::CertificateDer<'static>,
    client_key_der: PrivatePkcs8KeyDer<'static>,
}

fn mtls_material() -> MtlsMaterial {
    let ca_key = KeyPair::generate().unwrap();
    let mut ca_params = CertificateParams::new(Vec::new()).unwrap();
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca_cert = ca_params.self_signed(&ca_key).unwrap();
    let issuer = Issuer::new(ca_params, ca_key);

    let server_key = KeyPair::generate().unwrap();
    let mut server_params = CertificateParams::new(vec!["localhost".to_string()]).unwrap();
    server_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let server_cert = server_params.signed_by(&server_key, &issuer).unwrap();

    let client_key = KeyPair::generate().unwrap();
    let mut client_params = CertificateParams::new(vec!["client".to_string()]).unwrap();
    client_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
    let client_cert = client_params.signed_by(&client_key, &issuer).unwrap();

    MtlsMaterial {
        ca_pem: ca_cert.pem(),
        ca_cert_der: ca_cert.der().clone(),
        server_cert_pem: server_cert.pem(),
        server_key_pem: server_key.serialize_pem(),
        client_cert_der: client_cert.der().clone(),
        client_key_der: PrivatePkcs8KeyDer::from(client_key.serialize_der()),
    }
}

async fn connect_tls(
    addr: std::net::SocketAddr,
    root_cert: rustls::pki_types::CertificateDer<'static>,
    client_identity: Option<(Vec<rustls::pki_types::CertificateDer<'static>>, PrivatePkcs8KeyDer<'static>)>,
) -> Result<
    tokio_tungstenite::WebSocketStream<tokio_rustls::client::TlsStream<tokio::net::TcpStream>>,
    String,
> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(root_cert).unwrap();
    let builder = rustls::ClientConfig::builder_with_provider(crypto_provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots);
    let client_config = match client_identity {
        Some((certs, key)) => builder.with_client_auth_cert(certs, key.into()).unwrap(),
        None => builder.with_no_client_auth(),
    };
    let connector = tokio_rustls::TlsConnector::from(Arc::new(client_config));
    let tcp = tokio::net::TcpStream::connect(addr)
        .await
        .map_err(|err| err.to_string())?;
    let tls = tokio::time::timeout(
        Duration::from_secs(3),
        connector.connect(ServerName::try_from("localhost".to_string()).unwrap(), tcp),
    )
    .await
    .map_err(|_| "tls timeout".to_string())?
    .map_err(|err| err.to_string())?;
    let (ws, _) = tokio_tungstenite::client_async(format!("wss://localhost:{}/", addr.port()), tls)
        .await
        .map_err(|err| err.to_string())?;
    Ok(ws)
}

async fn start_mtls_server(material: &MtlsMaterial) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let config = MonitorServerConfig::loopback(0)
        .with_tls_pem(material.server_cert_pem.as_str(), material.server_key_pem.as_str())
        .with_client_ca_pem(material.ca_pem.as_str());
    let server = MonitorServer::bind(config, Monitor::new()).await.unwrap();
    let addr = server.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = server.run().await;
    });
    (addr, handle)
}

#[tokio::test]
async fn mtls_rejects_client_without_certificate() {
    let material = mtls_material();
    let (addr, handle) = start_mtls_server(&material).await;
    let mut ws = match connect_tls(addr, material.ca_cert_der.clone(), None).await {
        Err(_) => {
            handle.abort();
            return;
        }
        Ok(ws) => ws,
    };
    let hello = json!({"protocol_version": 1, "message": {"type": "hello"}});
    let result = tokio::time::timeout(Duration::from_secs(2), async {
        let _ = ws.send(Message::text(hello.to_string())).await;
        match ws.next().await {
            None | Some(Err(_)) => true,
            Some(Ok(Message::Close(_))) => true,
            Some(Ok(_)) => false,
        }
    })
    .await;
    assert_eq!(result.ok(), Some(true), "server must require a client certificate");
    handle.abort();
}

#[tokio::test]
async fn mtls_accepts_client_with_valid_certificate() {
    let material = mtls_material();
    let (addr, handle) = start_mtls_server(&material).await;
    let mut ws = connect_tls(
        addr,
        material.ca_cert_der,
        Some((vec![material.client_cert_der], material.client_key_der)),
    )
    .await
    .expect("mTLS client should connect");
    let hello = json!({"protocol_version": 1, "message": {"type": "hello"}});
    ws.send(Message::text(hello.to_string())).await.unwrap();
    let reply = tokio::time::timeout(Duration::from_secs(5), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let envelope: ServerEnvelope = serde_json::from_str(&reply.into_text().unwrap()).unwrap();
    assert!(matches!(envelope.message, ServerMessage::Welcome { .. }));
    handle.abort();
}

#[test]
fn mtls_invalid_ca_pem_is_rejected() {
    let material = mtls_material();
    let config = MonitorServerConfig::loopback(0)
        .with_tls_pem(material.server_cert_pem.as_str(), material.server_key_pem.as_str())
        .with_client_ca_pem("not a ca cert");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let result = runtime.block_on(MonitorServer::bind(config, Monitor::new()));
    assert!(matches!(result, Err(MonitorError::Tls(_))));
}
