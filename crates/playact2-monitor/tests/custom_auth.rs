use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use playact2_monitor::*;
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderName;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct TestServer {
    addr: SocketAddr,
    _handle: JoinHandle<()>,
}

impl TestServer {
    async fn start(config: MonitorServerConfig) -> Self {
        let server = MonitorServer::bind(config, Monitor::new()).await.unwrap();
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

async fn connect(addr: SocketAddr, path_and_query: &str, header: Option<(&str, &str)>) -> Client {
    let mut request = format!("ws://{addr}{path_and_query}")
        .into_client_request()
        .unwrap();
    if let Some((name, value)) = header {
        request
            .headers_mut()
            .insert(name.parse::<HeaderName>().unwrap(), value.parse().unwrap());
    }
    connect_async(request).await.unwrap().0
}

async fn send_hello(ws: &mut Client, token: Option<&str>) {
    let envelope = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ClientMessage::Hello {
            token: token.map(str::to_string),
        },
    };
    ws.send(Message::text(serde_json::to_string(&envelope).unwrap()))
        .await
        .unwrap();
}

async fn recv_message(ws: &mut Client) -> Option<ServerMessage> {
    loop {
        let msg = timeout(Duration::from_secs(3), ws.next())
            .await
            .ok()??
            .ok()?;
        if let Message::Text(text) = msg {
            let envelope: ServerEnvelope = serde_json::from_str(&text.to_string()).unwrap();
            return Some(envelope.message);
        }
    }
}

async fn recv_until_matching(
    ws: &mut Client,
    mut predicate: impl FnMut(&ServerMessage) -> bool,
) -> ServerMessage {
    loop {
        let message = recv_message(ws)
            .await
            .expect("connection closed before expected message");
        if predicate(&message) {
            return message;
        }
    }
}

#[tokio::test]
async fn custom_authenticator_can_use_headers_query_and_hello_token() {
    let config =
        MonitorServerConfig::loopback(0).with_authenticator(|request: &MonitorAuthRequest| {
            if request.path != "/monitor" {
                return Err(format!("unexpected path '{}'", request.path));
            }
            let authorized = request.header("authorization") == Some("Bearer secret")
                || request.header("cookie") == Some("session=abc")
                || request.query_param("api_key") == Some("query-secret")
                || request.token.as_deref() == Some("hello-secret");
            if authorized {
                Ok(())
            } else {
                Err("custom auth denied".into())
            }
        });
    let server = TestServer::start(config).await;

    // Missing credentials are rejected with the custom message.
    let mut denied = connect(server.addr, "/monitor", None).await;
    send_hello(&mut denied, None).await;
    match recv_message(&mut denied).await.unwrap() {
        ServerMessage::Error { code, message } => {
            assert_eq!(code, "unauthorized");
            assert_eq!(message, "custom auth denied");
        }
        other => panic!("unexpected message: {other:?}"),
    }

    // Header auth.
    let mut header_ws = connect(
        server.addr,
        "/monitor",
        Some(("authorization", "Bearer secret")),
    )
    .await;
    send_hello(&mut header_ws, None).await;
    let welcome = recv_until_matching(&mut header_ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    assert!(matches!(welcome, ServerMessage::Welcome { .. }));

    // Cookie header auth.
    let mut cookie_ws = connect(server.addr, "/monitor", Some(("cookie", "session=abc"))).await;
    send_hello(&mut cookie_ws, None).await;
    let welcome = recv_until_matching(&mut cookie_ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    assert!(matches!(welcome, ServerMessage::Welcome { .. }));

    // Query parameter auth.
    let mut query_ws = connect(server.addr, "/monitor?api_key=query-secret", None).await;
    send_hello(&mut query_ws, None).await;
    let welcome = recv_until_matching(&mut query_ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    assert!(matches!(welcome, ServerMessage::Welcome { .. }));

    // Hello token auth (the authenticator receives the token too).
    let mut token_ws = connect(server.addr, "/monitor", None).await;
    send_hello(&mut token_ws, Some("hello-secret")).await;
    let welcome = recv_until_matching(&mut token_ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    assert!(matches!(welcome, ServerMessage::Welcome { .. }));
}

#[test]
fn server_config_allows_setting_a_custom_port() {
    let config = MonitorServerConfig::loopback(0).with_port(1667);
    assert_eq!(config.port(), 1667);
    assert_eq!(
        config.bind_addr(),
        SocketAddr::from(([127, 0, 0, 1], 1667))
    );
    let ephemeral = config.with_port(0);
    assert_eq!(ephemeral.port(), 0);
}

#[tokio::test]
async fn custom_authenticator_allows_non_loopback_configuration() {
    let config = MonitorServerConfig::new_with_authenticator(
        SocketAddr::from(([0, 0, 0, 0], 1667)),
        |request: &MonitorAuthRequest| {
            if request.remote_addr.port() > 0 || request.remote_addr.ip().is_unspecified() {
                Err("missing peer".into())
            } else {
                Ok(())
            }
        },
    );
    assert!(config.bind_addr().ip().is_unspecified());
    assert_eq!(config.bind_addr().port(), 1667);
    assert!(!format!("{config:?}").contains("closure"));
}
