use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use playact2::*;
use playact2_visualizer_multi::{MultiTreeVisualizer, MultiVisualizerError};
use serde_json::Value;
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
    for _ in 0..200 {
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

fn apply_frame(trees: &mut BTreeMap<String, Value>, frame: &str) {
    let message: Value = serde_json::from_str(frame).unwrap();
    match message["type"].as_str() {
        Some("snapshot") => {
            trees.clear();
            for tree in message["trees"].as_array().unwrap() {
                trees.insert(tree["id"].as_str().unwrap().to_string(), tree.clone());
            }
        }
        Some("update") => {
            let tree = message["tree"].clone();
            trees.insert(tree["id"].as_str().unwrap().to_string(), tree);
        }
        Some("removed") => {
            trees.remove(message["id"].as_str().unwrap());
        }
        other => panic!("unexpected websocket message type {other:?}: {frame}"),
    }
}

fn read_trees_until(
    socket: &mut TestSocket,
    mut trees: BTreeMap<String, Value>,
    matches: impl Fn(&BTreeMap<String, Value>) -> bool,
) -> (BTreeMap<String, Value>, Vec<String>) {
    let mut frames = Vec::new();
    for _ in 0..200 {
        let frame = match socket.read().unwrap() {
            Message::Text(text) => text.to_string(),
            Message::Close(_) => panic!("websocket closed before expected tree state"),
            Message::Ping(payload) => {
                socket.send(Message::Pong(payload)).unwrap();
                continue;
            }
            _ => continue,
        };
        apply_frame(&mut trees, &frame);
        frames.push(frame);
        if matches(&trees) {
            return (trees, frames);
        }
    }
    panic!("expected tree state not received");
}

fn node<'a>(tree: &'a Value, name: &str) -> &'a Value {
    tree["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["name"] == name)
        .unwrap_or_else(|| panic!("node {name} not found in {tree}"))
}

#[test]
fn browser_page_serves_multiple_tree_instances_with_isolated_node_ids() {
    let visualizer = MultiTreeVisualizer::browser(0).unwrap();
    let url = visualizer.url().unwrap().to_string();
    let addr = url.strip_prefix("http://").unwrap().to_string();

    let page = http_get(&addr, "/");
    assert!(page.contains("200 OK"), "{page}");
    assert!(page.contains("multi-tree visualizer"), "{page}");
    assert!(page.contains("id=\"tree-list\""), "{page}");
    assert!(page.contains("id=\"graph\""), "{page}");
    assert!(page.contains("WebSocket"), "{page}");
    assert!(page.contains("</script>\n</body>\n</html>"), "{page}");

    let mut socket = ws_connect(&addr);
    let observer_a = visualizer.observer("agent-a").unwrap();
    let observer_b = visualizer.observer("agent-b").unwrap();
    let mut tree_a = TreeBuilder::new()
        .with_observer(Box::new(observer_a))
        .build(
            seq()
                .named("root-a")
                .child(always_success().named("leaf-a")),
        )
        .unwrap();
    let mut tree_b = TreeBuilder::new()
        .with_observer(Box::new(observer_b))
        .build(
            seq()
                .named("root-b")
                .child(always_success().named("leaf-b")),
        )
        .unwrap();

    let (trees, _) = read_trees_until(&mut socket, BTreeMap::<String, Value>::new(), |trees| {
        trees.contains_key("agent-a") && trees.contains_key("agent-b")
    });
    assert_eq!(trees.len(), 2);

    let a = &trees["agent-a"];
    let b = &trees["agent-b"];
    assert_eq!(a["root"], 0);
    assert_eq!(b["root"], 0);
    assert_eq!(node(a, "root-a")["state_label"], "IDLE");
    assert_eq!(node(a, "leaf-a")["state_label"], "IDLE");
    assert!(
        a["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n["name"] != "root-b")
    );
    assert_eq!(node(b, "root-b")["state_label"], "IDLE");
    assert_eq!(node(b, "leaf-b")["state_label"], "IDLE");
    assert!(
        b["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n["name"] != "root-a")
    );

    tree_a.tick_once().unwrap();
    let (trees, frames) = read_trees_until(&mut socket, trees, |trees| {
        trees.get("agent-a").is_some_and(|tree| tree["tick"] == 1)
    });
    assert!(frames.iter().all(|frame| !frame.contains("agent-b")));
    let a = &trees["agent-a"];
    let b = &trees["agent-b"];
    assert_eq!(a["tick"], 1);
    assert_eq!(node(a, "root-a")["state_label"], "SUCCESS");
    assert_eq!(b["tick"], 0);
    assert_eq!(node(b, "root-b")["state_label"], "IDLE");
    assert_eq!(node(b, "leaf-b")["state_label"], "IDLE");

    tree_b.tick_once().unwrap();
    let (trees, _) = read_trees_until(&mut socket, trees, |trees| {
        trees.get("agent-b").is_some_and(|tree| tree["tick"] == 1)
    });
    assert_eq!(node(&trees["agent-b"], "root-b")["state_label"], "SUCCESS");
    assert_eq!(node(&trees["agent-a"], "root-a")["state_label"], "SUCCESS");
}

#[test]
fn duplicate_instance_id_is_rejected_until_existing_observer_is_dropped() {
    let visualizer = MultiTreeVisualizer::browser(0).unwrap();
    let first = visualizer.observer("agent-a").unwrap();

    let err = visualizer.observer("agent-a").unwrap_err();
    assert!(
        matches!(err, MultiVisualizerError::DuplicateTreeId(ref id) if id == "agent-a"),
        "{err}"
    );

    drop(first);
    assert!(visualizer.observer("agent-a").is_ok());
}

#[test]
fn dropping_one_observer_removes_only_its_tree_and_keeps_server_running() {
    let visualizer = MultiTreeVisualizer::browser(0).unwrap();
    let url = visualizer.url().unwrap().to_string();
    let addr = url.strip_prefix("http://").unwrap().to_string();
    let mut socket = ws_connect(&addr);

    let observer_a = visualizer.observer("agent-a").unwrap();
    let observer_b = visualizer.observer("agent-b").unwrap();
    let tree_a = TreeBuilder::new()
        .with_observer(Box::new(observer_a))
        .build(
            seq()
                .named("root-a")
                .child(always_success().named("leaf-a")),
        )
        .unwrap();
    let mut tree_b = TreeBuilder::new()
        .with_observer(Box::new(observer_b))
        .build(
            seq()
                .named("root-b")
                .child(always_success().named("leaf-b")),
        )
        .unwrap();
    let _ = read_trees_until(&mut socket, BTreeMap::<String, Value>::new(), |trees| {
        trees.contains_key("agent-a") && trees.contains_key("agent-b")
    });

    drop(tree_a);
    let removed = read_ws_frame(&mut socket, |frame| {
        frame.contains("\"type\":\"removed\"") && frame.contains("agent-a")
    });
    let removed: Value = serde_json::from_str(&removed).unwrap();
    assert_eq!(removed["type"], "removed");
    assert_eq!(removed["id"], "agent-a");

    let mut second_socket = ws_connect(&addr);
    let (second_trees, _) = read_trees_until(
        &mut second_socket,
        BTreeMap::<String, Value>::new(),
        |trees| trees.contains_key("agent-b") && !trees.contains_key("agent-a"),
    );
    assert!(!second_trees.contains_key("agent-a"));
    assert!(second_trees.contains_key("agent-b"));

    tree_b.tick_once().unwrap();
    let (trees, _) = read_trees_until(&mut socket, BTreeMap::<String, Value>::new(), |trees| {
        trees.get("agent-b").is_some_and(|tree| tree["tick"] == 1)
    });
    assert_eq!(node(&trees["agent-b"], "root-b")["state_label"], "SUCCESS");
}

#[test]
fn server_stays_alive_while_observer_lives_and_shuts_down_after_last_handle_drops() {
    let visualizer = MultiTreeVisualizer::browser(0).unwrap();
    let url = visualizer.url().unwrap().to_string();
    let addr = url.strip_prefix("http://").unwrap().to_string();
    let observer = visualizer.observer("agent-a").unwrap();
    drop(visualizer);

    let mut socket = ws_connect(&addr);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(seq().named("root").child(always_success().named("leaf")))
        .unwrap();
    let (trees, _) = read_trees_until(&mut socket, BTreeMap::<String, Value>::new(), |trees| {
        trees.contains_key("agent-a")
    });
    tree.tick_once().unwrap();
    let _ = read_trees_until(&mut socket, trees, |trees| {
        trees.get("agent-a").is_some_and(|tree| tree["tick"] == 1)
    });

    drop(socket);
    drop(tree);

    let sock_addr: SocketAddr = addr.parse().unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if TcpStream::connect_timeout(&sock_addr, Duration::from_millis(150)).is_err() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "server still accepting connections after all handles dropped"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}
