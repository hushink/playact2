//! Multi-tree browser visualizer for `playact2`.
//!
//! One loopback HTTP/WebSocket server observes multiple named tree instances. Each instance
//! gets its own [`MultiTreeObserver`] that can be attached to a separate tree or tree instance.
//! The browser page lists all registered instances and renders the selected tree live.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use playact2::{NodeKind, NodeState, Observer, ObserverEvent, TreeSnapshot};
use tungstenite::{Message, accept};

/// Error returned when registering a tree instance with the multi-tree visualizer.
#[derive(Debug, PartialEq, Eq)]
pub enum MultiVisualizerError {
    /// Another live observer already uses this tree instance id.
    DuplicateTreeId(String),
}

impl std::fmt::Display for MultiVisualizerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DuplicateTreeId(id) => {
                write!(formatter, "tree instance `{id}` is already active")
            }
        }
    }
}

impl std::error::Error for MultiVisualizerError {}

/// Shared multi-tree visualizer server.
pub struct MultiTreeVisualizer {
    shared: Arc<Shared>,
    url: String,
}

/// Observer bound to one named tree instance of a [`MultiTreeVisualizer`].
pub struct MultiTreeObserver {
    shared: Arc<Shared>,
    id: String,
    token: u64,
    snapshot: Option<TreeSnapshot>,
    tick_seq: u64,
    dirty: bool,
}

struct Shared {
    inner: Mutex<Inner>,
    ready: Condvar,
}

impl std::fmt::Debug for MultiTreeVisualizer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MultiTreeVisualizer")
            .field("url", &self.url)
            .finish()
    }
}

impl std::fmt::Debug for MultiTreeObserver {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MultiTreeObserver")
            .field("id", &self.id)
            .finish()
    }
}

struct Inner {
    trees: BTreeMap<String, TreeEntry>,
    revision: u64,
    next_token: u64,
    handles: usize,
    shutdown: bool,
}

struct TreeEntry {
    token: u64,
    snapshot: Option<TreeSnapshot>,
    tick: u64,
    version: u64,
}

impl MultiTreeVisualizer {
    /// Starts a loopback HTTP server on `127.0.0.1:port` (port 0 picks a free port).
    pub fn browser(port: u16) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let addr = listener.local_addr()?;
        listener.set_nonblocking(true)?;
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                trees: BTreeMap::new(),
                revision: 0,
                next_token: 0,
                handles: 1,
                shutdown: false,
            }),
            ready: Condvar::new(),
        });
        let thread_shared = Arc::clone(&shared);
        std::thread::spawn(move || browser_accept_loop(listener, thread_shared));
        Ok(Self {
            shared,
            url: format!("http://{addr}"),
        })
    }

    /// Browser URL for this visualizer.
    pub fn url(&self) -> Option<&str> {
        Some(&self.url)
    }

    /// Registers a named tree instance and returns an observer bound to it.
    ///
    /// Instance ids must be unique among live observers; the id becomes available again after
    /// the observer is dropped.
    pub fn observer(
        &self,
        id: impl Into<String>,
    ) -> Result<MultiTreeObserver, MultiVisualizerError> {
        let id = id.into();
        let mut inner = self
            .shared
            .inner
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        if inner.trees.contains_key(&id) {
            return Err(MultiVisualizerError::DuplicateTreeId(id));
        }
        inner.next_token += 1;
        let token = inner.next_token;
        inner.trees.insert(
            id.clone(),
            TreeEntry {
                token,
                snapshot: None,
                tick: 0,
                version: 0,
            },
        );
        inner.handles += 1;
        Ok(MultiTreeObserver {
            shared: Arc::clone(&self.shared),
            id,
            token,
            snapshot: None,
            tick_seq: 0,
            dirty: false,
        })
    }
}

impl Drop for MultiTreeVisualizer {
    fn drop(&mut self) {
        release_handle(&self.shared, None);
    }
}

impl MultiTreeObserver {
    fn publish(&mut self) {
        self.dirty = false;
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let mut inner = self
            .shared
            .inner
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let token = inner.trees.get(&self.id).map(|entry| entry.token);
        if token != Some(self.token) {
            return;
        }
        inner.revision += 1;
        let revision = inner.revision;
        if let Some(entry) = inner.trees.get_mut(&self.id) {
            entry.version = revision;
            entry.snapshot = Some(snapshot.clone());
            entry.tick = self.tick_seq;
        }
        self.shared.ready.notify_all();
    }
}

impl Observer for MultiTreeObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        match event {
            ObserverEvent::NodeStateChanged(change) => {
                self.tick_seq = self.tick_seq.max(change.tick_seq);
                let Some(snapshot) = self.snapshot.as_mut() else {
                    return;
                };
                if let Some(node) = snapshot
                    .nodes
                    .iter_mut()
                    .find(|node| node.id == change.node)
                {
                    node.state = change.new;
                    self.dirty = true;
                }
            }
            ObserverEvent::TreeTickStarted { sequence }
            | ObserverEvent::TreeTickFinished { sequence, .. } => {
                self.tick_seq = self.tick_seq.max(*sequence);
                if matches!(event, ObserverEvent::TreeTickFinished { .. }) {
                    self.dirty = true;
                }
            }
            _ => {}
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

impl Drop for MultiTreeObserver {
    fn drop(&mut self) {
        release_handle(&self.shared, Some((&self.id, self.token)));
    }
}

fn release_handle(shared: &Shared, remove: Option<(&str, u64)>) {
    let mut inner = shared.inner.lock().unwrap_or_else(|err| err.into_inner());
    if let Some((id, token)) = remove {
        let matches = inner
            .trees
            .get(id)
            .is_some_and(|entry| entry.token == token);
        if matches {
            inner.trees.remove(id);
            inner.revision += 1;
        }
    }
    inner.handles = inner.handles.saturating_sub(1);
    if inner.handles == 0 {
        inner.shutdown = true;
    }
    shared.ready.notify_all();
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

fn state_key(state: NodeState) -> &'static str {
    match state {
        NodeState::Idle => "idle",
        NodeState::Running => "running",
        NodeState::Success => "success",
        NodeState::Failure => "failure",
        NodeState::Skipped => "skipped",
    }
}

fn state_class(state: NodeState) -> &'static str {
    match state {
        NodeState::Idle => "state-idle",
        NodeState::Running => "state-running",
        NodeState::Success => "state-success",
        NodeState::Failure => "state-failure",
        NodeState::Skipped => "state-skipped",
    }
}

fn tree_payload(id: &str, tick: u64, snapshot: &TreeSnapshot) -> serde_json::Value {
    let nodes: Vec<serde_json::Value> = snapshot
        .nodes
        .iter()
        .map(|node| {
            serde_json::json!({
                "id": node.id.raw(),
                "name": node.name,
                "full_path": node.full_path,
                "kind": kind_label(node.kind),
                "state": state_key(node.state),
                "state_label": state_label(node.state),
                "class": state_class(node.state),
                "children": node.children.iter().map(|child| child.raw()).collect::<Vec<_>>(),
            })
        })
        .collect();
    serde_json::json!({
        "id": id,
        "tick": tick,
        "root": snapshot.root.raw(),
        "nodes": nodes,
    })
}

fn render_page() -> String {
    let mut out = String::new();
    out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    out.push_str("<title>playact2 multi-tree visualizer</title>\n<style>\n");
    out.push_str(VISUALIZER_CSS);
    out.push_str("\n</style>\n</head>\n");
    out.push_str(PAGE_BODY);
    out.push_str("\n<script>\n");
    out.push_str(VISUALIZER_JS);
    out.push_str("\n</script>\n</body>\n</html>\n");
    out
}

fn browser_accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    loop {
        if shared
            .inner
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .shutdown
        {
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

fn browser_handle_connection(mut stream: TcpStream, shared: Arc<Shared>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut request = Vec::new();
    let mut buffer = [0u8; 1024];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return,
            Ok(read) => {
                request.extend_from_slice(&buffer[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") || request.len() >= 8192 {
                    break;
                }
            }
            Err(_) => return,
        }
    }
    let path = {
        let text = String::from_utf8_lossy(&request);
        text.lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or("/")
            .split('?')
            .next()
            .unwrap_or("/")
            .to_string()
    };
    match path.as_str() {
        "/" => {
            let page = render_page();
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "text/html; charset=utf-8",
                page.as_bytes(),
            );
        }
        "/ws" => browser_handle_websocket(stream, request, shared),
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

struct PrefixedStream {
    prefix: Cursor<Vec<u8>>,
    inner: TcpStream,
}

impl Read for PrefixedStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.prefix.read(buf)?;
        if read > 0 {
            Ok(read)
        } else {
            self.inner.read(buf)
        }
    }
}

impl Write for PrefixedStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn browser_handle_websocket(stream: TcpStream, request: Vec<u8>, shared: Arc<Shared>) {
    let prefixed = PrefixedStream {
        prefix: Cursor::new(request),
        inner: stream,
    };
    let Ok(mut websocket) = accept(prefixed) else {
        return;
    };
    let mut sent_versions: BTreeMap<String, u64> = BTreeMap::new();
    let (initial, mut last_revision) = {
        let inner = shared.inner.lock().unwrap_or_else(|err| err.into_inner());
        let trees: Vec<serde_json::Value> = inner
            .trees
            .iter()
            .filter_map(|(id, entry)| {
                entry.snapshot.as_ref().map(|snapshot| {
                    sent_versions.insert(id.clone(), entry.version);
                    tree_payload(id, entry.tick, snapshot)
                })
            })
            .collect();
        (
            serde_json::json!({ "type": "snapshot", "trees": trees }).to_string(),
            inner.revision,
        )
    };
    if websocket.send(Message::text(initial)).is_err() {
        return;
    }
    loop {
        let (updates, removed) = {
            let mut inner = shared.inner.lock().unwrap_or_else(|err| err.into_inner());
            loop {
                if inner.shutdown {
                    let _ = websocket.close(None);
                    return;
                }
                if inner.revision != last_revision {
                    let mut updates = Vec::new();
                    for (id, entry) in &inner.trees {
                        if let Some(snapshot) = &entry.snapshot
                            && sent_versions.get(id).copied() != Some(entry.version)
                        {
                            updates.push((
                                id.clone(),
                                entry.version,
                                tree_payload(id, entry.tick, snapshot),
                            ));
                        }
                    }
                    let removed: Vec<String> = sent_versions
                        .keys()
                        .filter(|id| !inner.trees.contains_key(id.as_str()))
                        .cloned()
                        .collect();
                    last_revision = inner.revision;
                    for (id, version, _) in &updates {
                        sent_versions.insert(id.clone(), *version);
                    }
                    for id in &removed {
                        sent_versions.remove(id);
                    }
                    break (updates, removed);
                }
                inner = shared
                    .ready
                    .wait_timeout(inner, Duration::from_millis(100))
                    .unwrap()
                    .0;
            }
        };
        for (_, _, tree) in updates {
            let message = serde_json::json!({ "type": "update", "tree": tree }).to_string();
            if websocket.send(Message::text(message)).is_err() {
                return;
            }
        }
        for id in removed {
            let message = serde_json::json!({ "type": "removed", "id": id }).to_string();
            if websocket.send(Message::text(message)).is_err() {
                return;
            }
        }
    }
}

const PAGE_BODY: &str = r##"<body>
<header id="status-bar">
  <span class="status-dot" id="connection-dot"></span>
  <span id="connection">connecting</span>
  <span class="sep"></span>
  <span>tree: <strong id="selected-tree">-</strong></span>
  <span class="sep"></span>
  <span>tick: <strong id="tick">0</strong></span>
  <span class="sep"></span>
  <span><strong id="node-count">0</strong> nodes</span>
</header>
<aside id="tree-sidebar" class="panel">
  <div class="panel-title">TREES</div>
  <div id="tree-list"></div>
</aside>
<div id="empty-state">waiting for trees...</div>
<div id="legend" class="panel">
  <div class="panel-title">LEGEND</div>
  <div class="legend-row"><span class="legend-dot running"></span>Running</div>
  <div class="legend-row"><span class="legend-dot success"></span>Success</div>
  <div class="legend-row"><span class="legend-dot failure"></span>Failure</div>
  <div class="legend-row"><span class="legend-dot skipped"></span>Skipped</div>
  <div class="legend-row"><span class="legend-dot idle"></span>Idle / not visited</div>
</div>
<svg id="graph" role="img" aria-label="Behavior tree graph"></svg>
<div id="controls" class="panel">
  <button type="button" data-action="fit">Fit</button>
  <button type="button" data-action="zoom-in">+</button>
  <button type="button" data-action="zoom-out">−</button>
  <button type="button" data-action="reset">Reset</button>
</div>
<div id="hint">drag to pan · scroll to zoom · click a node for details</div>
<aside id="details" class="panel hidden" aria-live="polite">
  <div class="panel-title">NODE</div>
  <div id="detail-name"></div>
  <div class="detail-row">state / kind <strong id="detail-meta"></strong></div>
  <div class="detail-row">path <strong id="detail-path"></strong></div>
</aside>
<noscript>This visualizer requires JavaScript.</noscript>"##;

const VISUALIZER_CSS: &str = r##":root {
  color-scheme: dark;
  --bg: #080c14;
  --panel: rgba(15, 22, 35, 0.92);
  --border: #1f2a3a;
  --muted: #8b98ad;
  --text: #e6edf7;
  --running: #f5c542;
  --success: #22c55e;
  --failure: #ef5b3f;
  --idle: #5b6578;
  --skipped: #a78bfa;
}
* { box-sizing: border-box; }
html, body { width: 100%; height: 100%; margin: 0; overflow: hidden; background: radial-gradient(circle at 20% 20%, #101827 0, var(--bg) 55%); color: var(--text); font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }
#graph { position: fixed; inset: 0; width: 100%; height: 100%; cursor: grab; touch-action: none; }
#graph.dragging { cursor: grabbing; }
#status-bar { position: fixed; top: 14px; left: 18px; z-index: 6; display: flex; align-items: center; gap: 12px; color: #cbd5e1; font-size: 13px; letter-spacing: .02em; pointer-events: none; }
#status-bar strong { color: #f8fafc; font-weight: 600; }
.status-dot { width: 8px; height: 8px; border-radius: 50%; background: var(--idle); box-shadow: 0 0 0 3px rgba(100,116,139,.15); display: inline-block; }
.status-dot.connected { background: var(--success); box-shadow: 0 0 10px rgba(34,197,94,.7); }
.status-dot.reconnecting { background: var(--failure); box-shadow: 0 0 10px rgba(239,91,63,.6); }
.sep { width: 1px; height: 14px; background: #263244; }
.panel { background: var(--panel); border: 1px solid var(--border); border-radius: 8px; box-shadow: 0 10px 30px rgba(0,0,0,.35); }
#legend { position: fixed; top: 14px; right: 18px; z-index: 5; padding: 12px 14px; min-width: 170px; font-size: 12px; }
.panel-title { color: var(--muted); font-size: 10px; letter-spacing: .14em; margin-bottom: 9px; text-transform: uppercase; }
.legend-row { display: flex; align-items: center; gap: 9px; color: #d6deeb; margin: 6px 0; }
.legend-dot { width: 12px; height: 12px; border-radius: 50%; display: inline-block; border: 1px solid rgba(255,255,255,.15); }
.legend-dot.running { background: var(--running); }
.legend-dot.success { background: var(--success); }
.legend-dot.failure { background: var(--failure); }
.legend-dot.skipped { background: var(--skipped); }
.legend-dot.idle { background: #0d1420; border-color: var(--idle); }
#tree-sidebar { position: fixed; top: 52px; left: 18px; z-index: 5; width: 220px; max-height: calc(100vh - 130px); overflow: auto; padding: 10px; }
#tree-list { display: flex; flex-direction: column; gap: 6px; }
.tree-item { display: flex; flex-direction: column; gap: 3px; width: 100%; text-align: left; background: transparent; border: 1px solid transparent; border-radius: 6px; padding: 7px 8px; color: #cbd5e1; font: inherit; font-size: 12px; cursor: pointer; }
.tree-item:hover { background: #172235; border-color: #2a3a52; color: #fff; }
.tree-item.active { background: #172235; border-color: #3b82f6; color: #fff; }
.tree-name { color: inherit; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.tree-meta { color: var(--muted); font-size: 10px; }
#empty-state { position: fixed; inset: 0; display: flex; align-items: center; justify-content: center; color: #64748b; font-size: 14px; pointer-events: none; z-index: 2; }
#empty-state.hidden { display: none; }
#controls { position: fixed; left: 18px; bottom: 18px; z-index: 5; display: flex; gap: 6px; padding: 6px; }
#controls button { background: transparent; border: 1px solid transparent; color: #cbd5e1; font: inherit; font-size: 12px; padding: 5px 9px; border-radius: 5px; cursor: pointer; }
#controls button:hover { background: #172235; border-color: #2a3a52; color: #fff; }
#hint { position: fixed; left: 50%; bottom: 22px; transform: translateX(-50%); color: #64748b; font-size: 11px; pointer-events: none; z-index: 4; white-space: nowrap; }
#details { position: fixed; right: 18px; bottom: 18px; width: 280px; padding: 12px 14px; font-size: 12px; z-index: 5; }
#details.hidden { display: none; }
#detail-name { font-size: 15px; color: #fff; margin-bottom: 8px; word-break: break-all; }
.detail-row { display: flex; justify-content: space-between; gap: 10px; margin: 4px 0; color: var(--muted); }
.detail-row strong { color: #dbe5f3; font-weight: 500; text-align: right; word-break: break-all; }
.state-idle { --state-color: var(--idle); }
.state-running { --state-color: var(--running); }
.state-success { --state-color: var(--success); }
.state-failure { --state-color: var(--failure); }
.state-skipped { --state-color: var(--skipped); }
.node { cursor: pointer; }
.node circle { stroke-width: 2; transition: r .12s ease, stroke-width .12s ease; }
.node:hover circle { stroke-width: 3.5; }
.node.state-idle circle { fill: #0d1420; stroke: #5b6578; }
.node.state-running circle { fill: var(--running); stroke: #ffe08a; }
.node.state-success circle { fill: var(--success); stroke: #7df0a4; }
.node.state-failure circle { fill: var(--failure); stroke: #ff9a86; }
.node.state-skipped circle { fill: var(--skipped); stroke: #d3c4ff; }
.node.selected circle { stroke: #ffffff; stroke-width: 3.5; }
.node text { fill: #dce5f2; font-size: 12px; font-family: inherit; paint-order: stroke; stroke: rgba(5,9,15,.85); stroke-width: 4px; stroke-linejoin: round; pointer-events: none; }
.node.state-idle text { fill: #b6c2d6; }
.edge { fill: none; stroke: #2e3a4d; stroke-width: 1.5; }
.edge.state-running { stroke: rgba(245,197,66,.78); stroke-width: 2; }
.edge.state-success { stroke: rgba(34,197,94,.75); stroke-width: 2; }
.edge.state-failure { stroke: rgba(239,91,63,.75); stroke-width: 2; }
.edge.state-skipped { stroke: rgba(167,139,250,.7); stroke-width: 2; }
@media (max-width: 720px) { #hint { display: none; } #legend { font-size: 11px; min-width: 140px; } #details { width: 220px; } #tree-sidebar { width: 160px; } }
"##;

const VISUALIZER_JS: &str = r##"(function () {
  const SVG_NS = "http://www.w3.org/2000/svg";
  const COL_GAP = 200;
  const ROW_GAP = 44;
  const svg = document.getElementById("graph");
  const viewport = document.createElementNS(SVG_NS, "g");
  svg.appendChild(viewport);
  const connectionEl = document.getElementById("connection");
  const connectionDot = document.getElementById("connection-dot");
  const selectedTreeEl = document.getElementById("selected-tree");
  const tickEl = document.getElementById("tick");
  const countEl = document.getElementById("node-count");
  const detailsEl = document.getElementById("details");
  const detailName = document.getElementById("detail-name");
  const detailMeta = document.getElementById("detail-meta");
  const detailPath = document.getElementById("detail-path");
  const treeListEl = document.getElementById("tree-list");
  const emptyEl = document.getElementById("empty-state");
  let trees = new Map();
  let treeStates = new Map();
  let selectedTreeId = null;
  let nodeById = new Map();
  let layout = new Map();
  let dragging = null;

  function setConnection(text, connected, reconnecting) {
    connectionEl.textContent = text;
    connectionDot.className = "status-dot" + (connected ? " connected" : reconnecting ? " reconnecting" : "");
  }
  function treeState(id) {
    let state = treeStates.get(id);
    if (!state) {
      state = { view: { x: 0, y: 0, scale: 1 }, fitted: false, selectedId: null };
      treeStates.set(id, state);
    }
    return state;
  }
  function activeState() {
    return selectedTreeId === null ? null : treeState(selectedTreeId);
  }
  function currentTree() {
    return selectedTreeId === null ? null : (trees.get(selectedTreeId) || null);
  }
  function applyView() {
    const state = activeState();
    const view = state ? state.view : { x: 0, y: 0, scale: 1 };
    viewport.setAttribute("transform", "translate(" + view.x + " " + view.y + ") scale(" + view.scale + ")");
  }
  function computeLayout() {
    layout = new Map();
    const snapshot = currentTree();
    if (!snapshot) return;
    const root = nodeById.get(String(snapshot.root)) || snapshot.nodes[0];
    let nextRow = 0;
    const visiting = new Set();
    function measure(node, depth) {
      const id = String(node.id);
      if (visiting.has(id)) return nextRow;
      visiting.add(id);
      const kids = (node.children || []).map(function (child) {
        return nodeById.get(String(child));
      }).filter(Boolean);
      let row;
      if (kids.length === 0) {
        row = nextRow;
        nextRow += 1;
      } else {
        const rows = kids.map(function (kid) { return measure(kid, depth + 1); });
        row = (rows[0] + rows[rows.length - 1]) / 2;
      }
      layout.set(id, { x: depth * COL_GAP, y: row * ROW_GAP });
      visiting.delete(id);
      return row;
    }
    if (root) measure(root, 0);
    snapshot.nodes.forEach(function (node) {
      const id = String(node.id);
      if (!layout.has(id)) {
        layout.set(id, { x: 0, y: nextRow * ROW_GAP });
        nextRow += 1;
      }
    });
  }
  function make(tag, attrs) {
    const el = document.createElementNS(SVG_NS, tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) { el.setAttribute(key, attrs[key]); });
    }
    return el;
  }
  function renderGraph() {
    while (viewport.firstChild) viewport.removeChild(viewport.firstChild);
    const snapshot = currentTree();
    if (!snapshot) {
      applyView();
      return;
    }
    const state = activeState();
    const selectedId = state ? state.selectedId : null;
    const edges = make("g", { class: "edges" });
    const nodes = make("g", { class: "nodes" });
    viewport.appendChild(edges);
    viewport.appendChild(nodes);
    snapshot.nodes.forEach(function (node) {
      const from = layout.get(String(node.id));
      if (!from) return;
      (node.children || []).forEach(function (childId) {
        const child = nodeById.get(String(childId));
        const to = layout.get(String(childId));
        if (!child || !to) return;
        const x1 = from.x + 10;
        const x2 = to.x - 9;
        const mid = (x1 + x2) / 2;
        edges.appendChild(make("path", {
          d: "M " + x1 + " " + from.y + " C " + mid + " " + from.y + ", " + mid + " " + to.y + ", " + x2 + " " + to.y,
          class: "edge state-" + child.state
        }));
      });
    });
    snapshot.nodes.forEach(function (node) {
      const pos = layout.get(String(node.id));
      if (!pos) return;
      const classes = "node state-" + node.state + (String(node.id) === String(selectedId) ? " selected" : "");
      const group = make("g", { class: classes, transform: "translate(" + pos.x + " " + pos.y + ")", "data-id": node.id });
      const title = make("title");
      title.textContent = node.name + " — " + node.state_label + " (" + node.kind + ")";
      group.appendChild(title);
      group.appendChild(make("circle", { r: 8 }));
      const label = make("text", { x: 15, y: 4 });
      label.textContent = node.name;
      group.appendChild(label);
      group.addEventListener("click", function (event) {
        event.stopPropagation();
        selectNode(node.id);
      });
      nodes.appendChild(group);
    });
    applyView();
  }
  function fitView() {
    const state = activeState();
    if (!state || !layout.size) return;
    const rect = svg.getBoundingClientRect();
    const width = Math.max(rect.width || window.innerWidth || 800, 320);
    const height = Math.max(rect.height || window.innerHeight || 600, 240);
    let minX = Infinity, maxX = -Infinity, minY = Infinity, maxY = -Infinity;
    layout.forEach(function (pos) {
      minX = Math.min(minX, pos.x);
      maxX = Math.max(maxX, pos.x);
      minY = Math.min(minY, pos.y);
      maxY = Math.max(maxY, pos.y);
    });
    const padX = 120, padY = 90;
    const spanX = Math.max(maxX - minX + padX * 2, 1);
    const spanY = Math.max(maxY - minY + padY * 2, 1);
    state.view.scale = Math.max(0.2, Math.min(1.6, Math.min(width / spanX, height / spanY)));
    state.view.x = (width - (minX + maxX) * state.view.scale) / 2;
    state.view.y = (height - (minY + maxY) * state.view.scale) / 2 + 14;
    state.fitted = true;
    applyView();
  }
  function zoomAt(factor, clientX, clientY) {
    const state = activeState();
    if (!state) return;
    const view = state.view;
    const rect = svg.getBoundingClientRect();
    const cx = clientX - rect.left;
    const cy = clientY - rect.top;
    const next = Math.max(0.2, Math.min(3.5, view.scale * factor));
    const ratio = next / view.scale;
    view.x = cx - (cx - view.x) * ratio;
    view.y = cy - (cy - view.y) * ratio;
    view.scale = next;
    applyView();
  }
  function updateDetails(node) {
    if (!node) {
      detailsEl.classList.add("hidden");
      return;
    }
    detailName.textContent = node.name;
    detailMeta.textContent = node.state_label + " · " + node.kind;
    detailPath.textContent = node.full_path;
    detailsEl.classList.remove("hidden");
  }
  function selectNode(id) {
    const state = activeState();
    if (!state) return;
    state.selectedId = id;
    updateDetails(nodeById.get(String(id)));
    renderGraph();
  }
  function clearSelection() {
    const state = activeState();
    if (!state) return;
    state.selectedId = null;
    updateDetails(null);
    renderGraph();
  }
  function renderStatus() {
    const snapshot = currentTree();
    selectedTreeEl.textContent = selectedTreeId === null ? "-" : selectedTreeId;
    tickEl.textContent = snapshot ? String(snapshot.tick) : "0";
    countEl.textContent = snapshot && Array.isArray(snapshot.nodes) ? String(snapshot.nodes.length) : "0";
    if (emptyEl) emptyEl.classList.toggle("hidden", trees.size > 0);
  }
  function renderTreeList() {
    treeListEl.textContent = "";
    Array.from(trees.keys()).sort().forEach(function (id) {
      const snapshot = trees.get(id);
      const button = document.createElement("button");
      button.type = "button";
      button.className = "tree-item" + (id === selectedTreeId ? " active" : "");
      button.setAttribute("data-tree-id", id);
      const name = document.createElement("span");
      name.className = "tree-name";
      name.textContent = id;
      const meta = document.createElement("span");
      meta.className = "tree-meta";
      const count = snapshot && Array.isArray(snapshot.nodes) ? snapshot.nodes.length : 0;
      meta.textContent = "tick " + (snapshot ? snapshot.tick : 0) + " · " + count + " nodes";
      button.appendChild(name);
      button.appendChild(meta);
      button.addEventListener("click", function () { selectTree(id); });
      treeListEl.appendChild(button);
    });
  }
  function refreshSelected() {
    if (selectedTreeId === null) return;
    const snapshot = currentTree();
    if (!snapshot || !Array.isArray(snapshot.nodes)) return;
    nodeById = new Map();
    snapshot.nodes.forEach(function (node) { nodeById.set(String(node.id), node); });
    computeLayout();
    const state = activeState();
    if (!state.fitted) {
      state.fitted = true;
      fitView();
    }
    if (state.selectedId !== null && !nodeById.has(String(state.selectedId))) {
      state.selectedId = null;
    }
    updateDetails(state.selectedId !== null ? nodeById.get(String(state.selectedId)) : null);
    renderGraph();
    renderStatus();
  }
  function selectTree(id) {
    if (!trees.has(id)) return;
    selectedTreeId = id;
    refreshSelected();
    renderTreeList();
  }
  function pickDefaultTree() {
    if (selectedTreeId !== null && trees.has(selectedTreeId)) return selectedTreeId;
    const ids = Array.from(trees.keys()).sort();
    return ids.length ? ids[0] : null;
  }
  function handleSnapshot(message) {
    trees = new Map();
    (message.trees || []).forEach(function (tree) {
      if (tree && typeof tree.id === "string") trees.set(String(tree.id), tree);
    });
    Array.from(treeStates.keys()).forEach(function (id) {
      if (!trees.has(id)) treeStates.delete(id);
    });
    selectedTreeId = pickDefaultTree();
    if (selectedTreeId !== null) {
      refreshSelected();
    } else {
      nodeById = new Map();
      layout = new Map();
      updateDetails(null);
      renderGraph();
      renderStatus();
    }
    renderTreeList();
  }
  function handleUpdate(tree) {
    if (!tree || typeof tree.id !== "string") return;
    const id = String(tree.id);
    trees.set(id, tree);
    if (selectedTreeId === null) {
      selectedTreeId = id;
      refreshSelected();
    } else if (selectedTreeId === id) {
      refreshSelected();
    } else {
      renderStatus();
    }
    renderTreeList();
  }
  function handleRemoved(id) {
    trees.delete(id);
    treeStates.delete(id);
    if (selectedTreeId === id) {
      selectedTreeId = pickDefaultTree();
    }
    if (selectedTreeId !== null) {
      refreshSelected();
    } else {
      nodeById = new Map();
      layout = new Map();
      updateDetails(null);
      renderGraph();
      renderStatus();
    }
    renderTreeList();
  }
  svg.addEventListener("pointerdown", function (event) {
    const state = activeState();
    if (!state) return;
    if (event.button !== 0 && event.button !== undefined) return;
    if (event.target && event.target.closest && event.target.closest(".node")) return;
    dragging = { x: event.clientX, y: event.clientY, vx: state.view.x, vy: state.view.y, moved: false };
    svg.classList.add("dragging");
  });
  svg.addEventListener("pointermove", function (event) {
    const state = activeState();
    if (!dragging || !state) return;
    const dx = event.clientX - dragging.x;
    const dy = event.clientY - dragging.y;
    if (Math.abs(dx) + Math.abs(dy) > 3) dragging.moved = true;
    state.view.x = dragging.vx + dx;
    state.view.y = dragging.vy + dy;
    applyView();
  });
  function endDrag(event) {
    if (!dragging) return;
    const moved = dragging.moved;
    dragging = null;
    svg.classList.remove("dragging");
    if (!moved && event && event.target === svg) {
      clearSelection();
    }
  }
  svg.addEventListener("pointerup", endDrag);
  svg.addEventListener("pointercancel", endDrag);
  svg.addEventListener("wheel", function (event) {
    event.preventDefault();
    zoomAt(event.deltaY < 0 ? 1.12 : 1 / 1.12, event.clientX, event.clientY);
  }, { passive: false });
  svg.addEventListener("dblclick", function (event) {
    if (event.target === svg) fitView();
  });
  document.getElementById("controls").addEventListener("click", function (event) {
    const target = event.target.closest ? event.target.closest("[data-action]") : null;
    if (!target) return;
    const action = target.getAttribute("data-action");
    if (action === "fit") {
      fitView();
    } else if (action === "reset") {
      const state = activeState();
      if (state) state.selectedId = null;
      updateDetails(null);
      fitView();
      renderGraph();
    } else {
      const rect = svg.getBoundingClientRect();
      const cx = rect.left + rect.width / 2;
      const cy = rect.top + rect.height / 2;
      if (action === "zoom-in") zoomAt(1.25, cx, cy);
      if (action === "zoom-out") zoomAt(1 / 1.25, cx, cy);
    }
  });
  window.addEventListener("resize", applyView);
  renderStatus();
  renderTreeList();
  setConnection("connecting", false, false);
  const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
  const source = new WebSocket(protocol + "//" + window.location.host + "/ws");
  source.onopen = function () { setConnection("connected", true, false); };
  source.onmessage = function (event) {
    try {
      const message = JSON.parse(event.data);
      if (!message || typeof message.type !== "string") return;
      if (message.type === "snapshot") handleSnapshot(message);
      else if (message.type === "update") handleUpdate(message.tree);
      else if (message.type === "removed") handleRemoved(String(message.id));
    } catch (err) {
      if (window.console) console.error(err);
    }
  };
  source.onerror = function () { setConnection("reconnecting", false, true); };
})();
"##;
