#![cfg(feature = "browser")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use playact2::*;
use playact2_visualizer::VisualizerObserver;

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

#[test]
fn browser_visualizer_serves_page_and_streams_live_updates() {
    let observer = VisualizerObserver::browser(0).unwrap();
    let url = observer.url().unwrap().to_string();
    let addr = url.strip_prefix("http://").unwrap().to_string();

    let page = http_get(&addr, "/");
    assert!(page.contains("200 OK"), "{page}");
    assert!(page.contains("EventSource"), "{page}");

    let mut stream = TcpStream::connect(&addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    write!(
        stream,
        "GET /events HTTP/1.1\r\nHost: {addr}\r\nAccept: text/event-stream\r\n\r\n"
    )
    .unwrap();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(line.contains("200 OK"), "{line}");
    loop {
        line.clear();
        reader.read_line(&mut line).unwrap();
        if line == "\r\n" || line.is_empty() {
            break;
        }
    }

    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(seq().named("root").child(always_success().named("leaf")))
        .unwrap();

    let initial = read_sse_frame(&mut reader, &mut line, |frame| {
        frame.contains("IDLE") && frame.contains("root")
    });
    assert!(initial.contains("leaf"), "{initial}");

    tree.tick_once().unwrap();
    let updated = read_sse_frame(&mut reader, &mut line, |frame| {
        frame.contains("SUCCESS") && frame.contains("root")
    });
    assert!(updated.contains("leaf"), "{updated}");
    drop(tree);
}

fn read_sse_frame(
    reader: &mut BufReader<TcpStream>,
    line: &mut String,
    matches: impl Fn(&str) -> bool,
) -> String {
    for _ in 0..40 {
        line.clear();
        reader.read_line(line).unwrap();
        if let Some(data) = line.strip_prefix("data: ") {
            let frame = data.trim_end().to_string();
            if matches(&frame) {
                return frame;
            }
        }
    }
    panic!("expected SSE frame not received");
}
