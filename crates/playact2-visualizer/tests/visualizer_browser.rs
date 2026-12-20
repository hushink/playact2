#![cfg(feature = "browser")]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use playact2::*;
use playact2_visualizer::VisualizerObserver;
use tungstenite::Message;

type TestSocket = tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>;

fn http_get(addr: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

fn ws_connect(addr: &str) -> TestSocket {
    let url = format!("ws://{addr}/ws");
    let (mut socket, response) = tungstenite::connect(url.as_str()).unwrap();
    assert_eq!(response.status().as_u16(), 101);
    if let tungstenite::stream::MaybeTlsStream::Plain(stream) = socket.get_mut() {
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
    }
    socket
}

fn read_ws_frame(socket: &mut TestSocket, matches: impl Fn(&str) -> bool) -> String {
    for _ in 0..40 {
        match socket.read().unwrap() {
            Message::Text(text) => {
                let frame = text.to_string();
                if matches(&frame) {
                    return frame;
                }
            }
            Message::Close(_) => panic!("websocket closed before expected frame"),
            Message::Ping(payload) => {
                socket.send(Message::Pong(payload)).unwrap();
            }
            _ => {}
        }
    }
    panic!("expected websocket frame not received");
}

#[test]
fn browser_visualizer_serves_page_and_streams_live_updates() {
    let observer = VisualizerObserver::browser(0).unwrap();
    let url = observer.url().unwrap().to_string();
    let addr = url.strip_prefix("http://").unwrap().to_string();

    let page = http_get(&addr, "/");
    assert!(page.contains("200 OK"), "{page}");
    assert!(page.contains("WebSocket"), "{page}");

    let mut socket = ws_connect(&addr);

    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(seq().named("root").child(always_success().named("leaf")))
        .unwrap();

    let initial = read_ws_frame(&mut socket, |frame| {
        frame.contains("IDLE") && frame.contains("root")
    });
    assert!(initial.contains("leaf"), "{initial}");

    tree.tick_once().unwrap();
    let updated = read_ws_frame(&mut socket, |frame| {
        frame.contains("SUCCESS") && frame.contains("root")
    });
    assert!(updated.contains("leaf"), "{updated}");
    drop(tree);
}

#[test]
fn browser_visualizer_page_is_interactive_and_streams_graph_json() {
    let observer = VisualizerObserver::browser(0).unwrap();
    let url = observer.url().unwrap().to_string();
    let addr = url.strip_prefix("http://").unwrap().to_string();

    let page = http_get(&addr, "/");
    assert!(page.contains("id=\"graph\""), "{page}");
    assert!(page.contains("LEGEND"), "{page}");
    assert!(page.contains("WebSocket"), "{page}");
    assert!(page.contains("wheel"), "{page}");
    assert!(page.contains("pointerdown"), "{page}");
    assert!(page.contains("data-action=\"fit\""), "{page}");

    let mut socket = ws_connect(&addr);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(seq().named("root").child(always_success().named("leaf")))
        .unwrap();

    let initial = read_ws_frame(&mut socket, |frame| {
        frame.contains("\"tick\":0") && frame.contains("\"state_label\":\"IDLE\"")
    });
    assert!(initial.contains("\"name\":\"root\""), "{initial}");
    assert!(initial.contains("\"name\":\"leaf\""), "{initial}");

    tree.tick_once().unwrap();
    let updated = read_ws_frame(&mut socket, |frame| {
        frame.contains("\"tick\":1") && frame.contains("\"state_label\":\"SUCCESS\"")
    });
    assert!(updated.contains("\"name\":\"root\""), "{updated}");
    assert!(updated.contains("\"name\":\"leaf\""), "{updated}");
    drop(tree);
}
