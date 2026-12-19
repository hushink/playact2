//! Live tree visualizer observer with terminal, HTML file, and browser (SSE) backends.
//!
//! Each backend is gated by a cargo feature: `terminal`, `file`, or `browser`.
#![cfg(any(feature = "terminal", feature = "file", feature = "browser"))]

use std::collections::BTreeMap;
use std::fmt::Write as _;
#[cfg(feature = "file")]
use std::path::PathBuf;

#[cfg(any(feature = "terminal", feature = "browser"))]
use std::io::Write;
#[cfg(feature = "browser")]
use std::io::Read;
#[cfg(feature = "browser")]
use std::net::{Ipv4Addr, TcpListener, TcpStream};
#[cfg(feature = "browser")]
use std::sync::{Arc, Condvar, Mutex};
#[cfg(feature = "browser")]
use std::time::Duration;

use playact2::{NodeId, NodeKind, NodeSnapshot, NodeState, Observer, ObserverEvent, TreeSnapshot};

/// Observer that renders the tree structure and node states for humans.
///
/// Backends are selected at construction and gated by cargo features:
/// - `terminal`: ANSI colored redraw in a terminal (`terminal` / `terminal_with_writer`)
/// - `file`: self-contained HTML file refreshed on every change (`file`)
/// - `browser`: HTTP page with live updates over Server-Sent Events (`browser`)
pub struct VisualizerObserver {
    snapshot: Option<TreeSnapshot>,
    dirty: bool,
    last_error: Option<String>,
    backend: Backend,
}

enum Backend {
    #[cfg(feature = "terminal")]
    Terminal {
        writer: Box<dyn Write + Send>,
        write_failed: bool,
    },
    #[cfg(feature = "file")]
    File { path: PathBuf },
    #[cfg(feature = "browser")]
    Browser {
        shared: Arc<BrowserShared>,
        url: String,
    },
}

impl VisualizerObserver {
    /// Writes ANSI colored frames to standard output.
    #[cfg(feature = "terminal")]
    pub fn terminal() -> Self {
        Self::terminal_with_writer(std::io::stdout())
    }

    /// Writes ANSI colored frames to the given writer.
    #[cfg(feature = "terminal")]
    pub fn terminal_with_writer<W: Write + Send + 'static>(writer: W) -> Self {
        Self {
            snapshot: None,
            dirty: false,
            last_error: None,
            backend: Backend::Terminal {
                writer: Box::new(writer),
                write_failed: false,
            },
        }
    }

    /// Rewrites a self-contained HTML snapshot file (auto-refreshing in the browser) on every change.
    #[cfg(feature = "file")]
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self {
            snapshot: None,
            dirty: false,
            last_error: None,
            backend: Backend::File { path: path.into() },
        }
    }

    /// Starts a loopback HTTP server on `127.0.0.1:port` that serves a live tree page (port 0 picks a free port).
    #[cfg(feature = "browser")]
    pub fn browser(port: u16) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let addr = listener.local_addr()?;
        listener.set_nonblocking(true)?;
        let shared = Arc::new(BrowserShared::new());
        let thread_shared = Arc::clone(&shared);
        std::thread::spawn(move || browser_accept_loop(listener, thread_shared));
        Ok(Self {
            snapshot: None,
            dirty: false,
            last_error: None,
            backend: Backend::Browser {
                shared,
                url: format!("http://{addr}"),
            },
        })
    }

    /// Browser URL for a browser-backed observer; `None` for other backends.
    #[cfg(feature = "browser")]
    pub fn url(&self) -> Option<&str> {
        match &self.backend {
            Backend::Browser { url, .. } => Some(url),
            #[cfg(any(feature = "terminal", feature = "file"))]
            _ => None,
        }
    }

    /// Most recent write error (`Observer` callbacks cannot return errors, so it is recorded here).
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    fn publish(&mut self) {
        self.dirty = false;
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let error = match &mut self.backend {
            #[cfg(feature = "terminal")]
            Backend::Terminal {
                writer,
                write_failed,
            } => {
                if *write_failed {
                    None
                } else {
                    let frame = render_terminal(&snapshot);
                    match writer
                        .write_all(frame.as_bytes())
                        .and_then(|_| writer.flush())
                    {
                        Ok(()) => None,
                        Err(err) => {
                            *write_failed = true;
                            Some(err.to_string())
                        }
                    }
                }
            }
            #[cfg(feature = "file")]
            Backend::File { path } => {
                let html = render_html_page(&snapshot);
                std::fs::write(path, html).err().map(|err| err.to_string())
            }
            #[cfg(feature = "browser")]
            Backend::Browser { shared, .. } => {
                let mut inner = shared.inner.lock().unwrap();
                inner.snapshot = Some(snapshot);
                inner.version += 1;
                shared.ready.notify_all();
                None
            }
        };
        if let Some(err) = error {
            self.last_error = Some(err);
        }
    }
}

impl Observer for VisualizerObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        let ObserverEvent::NodeStateChanged(change) = event else {
            return;
        };
        let Some(snapshot) = self.snapshot.as_mut() else {
            return;
        };
        if let Some(node) = snapshot.nodes.iter_mut().find(|node| node.id == change.node) {
            node.state = change.new;
            self.dirty = true;
        }
    }

    fn on_tree_snapshot(&mut self, snapshot: &TreeSnapshot) {
        self.snapshot = Some(snapshot.clone());
        self.dirty = true;
        self.publish();
    }

    fn flush(&mut self) {
        if self.dirty {
            self.publish();
        }
    }
}

#[cfg(feature = "browser")]
impl Drop for VisualizerObserver {
    fn drop(&mut self) {
        match &self.backend {
            Backend::Browser { shared, .. } => {
                let mut inner = shared.inner.lock().unwrap();
                inner.shutdown = true;
                shared.ready.notify_all();
            }
            #[cfg(any(feature = "terminal", feature = "file"))]
            _ => {}
        }
    }
}

fn walk_tree(snapshot: &TreeSnapshot) -> Vec<(usize, &NodeSnapshot)> {
    let mut by_id: BTreeMap<NodeId, &NodeSnapshot> = BTreeMap::new();
    for node in &snapshot.nodes {
        by_id.insert(node.id, node);
    }
    let mut ordered = Vec::with_capacity(snapshot.nodes.len());
    let mut stack = Vec::new();
    if let Some(root) = by_id.get(&snapshot.root) {
        stack.push((*root, 0usize));
    }
    while let Some((node, depth)) = stack.pop() {
        ordered.push((depth, node));
        for child in node.children.iter().rev() {
            if let Some(child_node) = by_id.get(child) {
                stack.push((*child_node, depth + 1));
            }
        }
    }
    ordered
}

fn state_label(state: NodeState) -> &'static str {
    match state {
        NodeState::Idle => "IDLE",
        NodeState::Running => "RUNNING",
        NodeState::Success => "SUCCESS",
        NodeState::Failure => "FAILURE",
        NodeState::Skipped => "SKIPPED",
    }
}

fn kind_label(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Action => "Action",
        NodeKind::Condition => "Condition",
        NodeKind::Decorator => "Decorator",
        NodeKind::Control => "Control",
    }
}

#[cfg(feature = "terminal")]
fn render_terminal(snapshot: &TreeSnapshot) -> String {
    let mut frame = String::from("\x1b[2J\x1b[H");
    for (depth, node) in walk_tree(snapshot) {
        let color = match node.state {
            NodeState::Idle => "\x1b[37m",
            NodeState::Running => "\x1b[33m",
            NodeState::Success => "\x1b[32m",
            NodeState::Failure => "\x1b[31m",
            NodeState::Skipped => "\x1b[90m",
        };
        frame.push_str(&"  ".repeat(depth));
        let _ = writeln!(
            frame,
            "{color}[{}] {}\x1b[0m ({})",
            state_label(node.state),
            node.name,
            kind_label(node.kind)
        );
    }
    frame
}

#[cfg(any(feature = "file", feature = "browser"))]
fn state_class(state: NodeState) -> &'static str {
    match state {
        NodeState::Idle => "state-idle",
        NodeState::Running => "state-running",
        NodeState::Success => "state-success",
        NodeState::Failure => "state-failure",
        NodeState::Skipped => "state-skipped",
    }
}

#[cfg(any(feature = "file", feature = "browser"))]
fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(any(feature = "file", feature = "browser"))]
const TREE_STYLE: &str = "\
body { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; margin: 16px; background: #fafafa; color: #222; }\n\
#tree { line-height: 1.7; }\n\
.row { white-space: pre; }\n\
.state-idle { color: #6b7280; }\n\
.state-running { color: #b45309; }\n\
.state-success { color: #15803d; }\n\
.state-failure { color: #b91c1c; }\n\
.state-skipped { color: #7c3aed; }\n\
.kind { color: #6b7280; font-size: 0.9em; }";

#[cfg(any(feature = "file", feature = "browser"))]
fn render_rows(snapshot: &TreeSnapshot) -> String {
    let mut html = String::new();
    for (depth, node) in walk_tree(snapshot) {
        let _ = write!(
            html,
            "<div class=\"row {}\" style=\"padding-left:{}px\"><span class=\"status\">[{}]</span> {} <span class=\"kind\">{}</span></div>",
            state_class(node.state),
            depth * 24,
            state_label(node.state),
            escape_html(&node.name),
            kind_label(node.kind),
        );
    }
    html
}

#[cfg(feature = "file")]
fn render_html_page(snapshot: &TreeSnapshot) -> String {
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta http-equiv=\"refresh\" content=\"1\">\n<title>playact2 visualizer</title>\n<style>\n{TREE_STYLE}\n</style>\n</head>\n<body>\n<h1>playact2 tree</h1>\n<div id=\"tree\">{rows}</div>\n</body>\n</html>\n",
        rows = render_rows(snapshot),
    )
}

#[cfg(feature = "browser")]
fn browser_page() -> String {
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>playact2 visualizer</title>\n<style>\n{TREE_STYLE}\n</style>\n</head>\n<body>\n<h1>playact2 tree</h1>\n<div id=\"tree\"></div>\n<script>\nconst tree = document.getElementById(\"tree\");\nconst source = new EventSource(\"/events\");\nsource.onmessage = (event) => {{ tree.innerHTML = JSON.parse(event.data); }};\n</script>\n</body>\n</html>\n"
    )
}

#[cfg(feature = "browser")]
struct BrowserShared {
    inner: Mutex<BrowserInner>,
    ready: Condvar,
}

#[cfg(feature = "browser")]
impl BrowserShared {
    fn new() -> Self {
        Self {
            inner: Mutex::new(BrowserInner {
                snapshot: None,
                version: 0,
                shutdown: false,
            }),
            ready: Condvar::new(),
        }
    }
}

#[cfg(feature = "browser")]
struct BrowserInner {
    snapshot: Option<TreeSnapshot>,
    version: u64,
    shutdown: bool,
}

#[cfg(feature = "browser")]
fn browser_accept_loop(listener: TcpListener, shared: Arc<BrowserShared>) {
    loop {
        if shared.inner.lock().unwrap().shutdown {
            return;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || browser_handle_connection(stream, shared));
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => return,
        }
    }
}

#[cfg(feature = "browser")]
fn browser_handle_connection(mut stream: TcpStream, shared: Arc<BrowserShared>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut request = Vec::new();
    let mut buffer = [0u8; 1024];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return,
            Ok(read) => {
                request.extend_from_slice(&buffer[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n")
                    || request.len() >= 8192
                {
                    break;
                }
            }
            Err(_) => return,
        }
    }
    let text = String::from_utf8_lossy(&request);
    let target = text
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/");
    match target.split('?').next().unwrap_or("/") {
        "/" => {
            let page = browser_page();
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "text/html; charset=utf-8",
                page.as_bytes(),
            );
        }
        "/events" => browser_stream_events(stream, shared),
        _ => {
            let _ = write_http_response(
                &mut stream,
                "404 Not Found",
                "text/plain; charset=utf-8",
                b"not found",
            );
        }
    }
}

#[cfg(feature = "browser")]
fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)?;
    stream.flush()
}

#[cfg(feature = "browser")]
fn browser_stream_events(mut stream: TcpStream, shared: Arc<BrowserShared>) {
    let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\n\r\n";
    if stream
        .write_all(headers.as_bytes())
        .and_then(|_| stream.flush())
        .is_err()
    {
        return;
    }
    let mut last_version = None;
    loop {
        let (snapshot, version) = {
            let mut inner = shared.inner.lock().unwrap();
            loop {
                if inner.shutdown {
                    return;
                }
                if let Some(snapshot) = &inner.snapshot
                    && Some(inner.version) != last_version
                {
                    break (snapshot.clone(), inner.version);
                }
                inner = shared
                    .ready
                    .wait_timeout(inner, Duration::from_millis(100))
                    .unwrap()
                    .0;
            }
        };
        let rows = render_rows(&snapshot);
        let Ok(data) = serde_json::to_string(&rows) else {
            return;
        };
        if write!(stream, "data: {data}\n\n")
            .and_then(|_| stream.flush())
            .is_err()
        {
            return;
        }
        last_version = Some(version);
    }
}
