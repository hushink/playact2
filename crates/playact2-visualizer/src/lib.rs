//! Live tree visualizer observer with terminal, interactive HTML file, and browser WebSocket backends.
//!
//! Each backend is gated by a cargo feature: `terminal`, `file`, or `browser`.
#![cfg(any(feature = "terminal", feature = "file", feature = "browser"))]

#[cfg(any(feature = "terminal", feature = "file"))]
use std::collections::BTreeMap;
#[cfg(any(feature = "terminal", feature = "file"))]
use std::fmt::Write as _;
#[cfg(feature = "file")]
use std::path::PathBuf;

#[cfg(any(feature = "terminal", feature = "browser"))]
use std::io::Write;
#[cfg(feature = "browser")]
use std::io::{Cursor, Read};
#[cfg(feature = "browser")]
use std::net::{Ipv4Addr, TcpListener, TcpStream};
#[cfg(feature = "browser")]
use std::sync::{Arc, Condvar, Mutex};
#[cfg(feature = "browser")]
use std::time::Duration;
#[cfg(feature = "browser")]
use tungstenite::{Message, accept};

#[cfg(any(feature = "terminal", feature = "file"))]
use playact2::{NodeId, NodeSnapshot};
use playact2::{NodeKind, NodeState, Observer, ObserverEvent, TreeSnapshot};

/// Observer that renders the tree structure and node states for humans.
///
/// Backends are selected at construction and gated by cargo features:
/// - `terminal`: ANSI colored redraw in a terminal (`terminal` / `terminal_with_writer`)
/// - `file`: interactive dark graph HTML file refreshed on every change (`file`)
/// - `browser`: HTTP page with live graph updates over `WebSocket` via `tungstenite` (`browser`)
pub struct VisualizerObserver {
    snapshot: Option<TreeSnapshot>,
    dirty: bool,
    tick_seq: u64,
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
            tick_seq: 0,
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
            tick_seq: 0,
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
            tick_seq: 0,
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
                let html = render_html_page(&snapshot, self.tick_seq);
                std::fs::write(path, html).err().map(|err| err.to_string())
            }
            #[cfg(feature = "browser")]
            Backend::Browser { shared, .. } => {
                let mut inner = shared.inner.lock().unwrap();
                inner.snapshot = Some(snapshot);
                inner.tick = self.tick_seq;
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

#[cfg(any(feature = "terminal", feature = "file"))]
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

#[cfg(feature = "file")]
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
const VISUALIZER_CSS: &str = r##"
:root {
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
#status-bar { position: fixed; top: 14px; left: 18px; z-index: 5; display: flex; align-items: center; gap: 12px; color: #cbd5e1; font-size: 13px; letter-spacing: .02em; pointer-events: none; }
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
#controls { position: fixed; left: 18px; bottom: 18px; z-index: 5; display: flex; gap: 6px; padding: 6px; }
#controls button { background: transparent; border: 1px solid transparent; color: #cbd5e1; font: inherit; font-size: 12px; padding: 5px 9px; border-radius: 5px; cursor: pointer; }
#controls button:hover { background: #172235; border-color: #2a3a52; color: #fff; }
#hint { position: fixed; left: 50%; bottom: 22px; transform: translateX(-50%); color: #64748b; font-size: 11px; pointer-events: none; z-index: 4; white-space: nowrap; }
#details { position: fixed; right: 18px; bottom: 18px; width: 280px; padding: 12px 14px; font-size: 12px; z-index: 5; }
#details.hidden { display: none; }
#detail-name { font-size: 15px; color: #fff; margin-bottom: 8px; word-break: break-all; }
.detail-row { display: flex; justify-content: space-between; gap: 10px; margin: 4px 0; color: var(--muted); }
.detail-row strong { color: #dbe5f3; font-weight: 500; text-align: right; word-break: break-all; }
#tree { display: none; }
.row { white-space: pre; }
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
@media (max-width: 720px) { #hint { display: none; } #legend { font-size: 11px; min-width: 140px; } #details { width: 220px; } }
"##;

#[cfg(any(feature = "file", feature = "browser"))]
const VISUALIZER_JS: &str = r##"
(function () {
  const SVG_NS = "http://www.w3.org/2000/svg";
  const COL_GAP = 200;
  const ROW_GAP = 44;
  const VIEW_KEY = "playact2-visualizer-view";
  const svg = document.getElementById("graph");
  const viewport = document.createElementNS(SVG_NS, "g");
  svg.appendChild(viewport);
  const connectionEl = document.getElementById("connection");
  const connectionDot = document.getElementById("connection-dot");
  const tickEl = document.getElementById("tick");
  const countEl = document.getElementById("node-count");
  const detailsEl = document.getElementById("details");
  const detailName = document.getElementById("detail-name");
  const detailMeta = document.getElementById("detail-meta");
  const detailPath = document.getElementById("detail-path");
  let snapshot = null;
  let nodeById = new Map();
  let layout = new Map();
  let view = { x: 0, y: 0, scale: 1 };
  let selectedId = null;
  let fitted = false;
  let dragging = null;

  function setConnection(text, connected, reconnecting) {
    connectionEl.textContent = text;
    connectionDot.className = "status-dot" + (connected ? " connected" : reconnecting ? " reconnecting" : "");
  }
  function saveView() {
    try {
      if (window.sessionStorage) sessionStorage.setItem(VIEW_KEY, JSON.stringify(view));
    } catch (_) {}
  }
  function applyView() {
    viewport.setAttribute("transform", "translate(" + view.x + " " + view.y + ") scale(" + view.scale + ")");
  }
  function restoreView() {
    try {
      if (!window.sessionStorage) return false;
      const raw = sessionStorage.getItem(VIEW_KEY);
      if (!raw) return false;
      const parsed = JSON.parse(raw);
      if (!parsed || !isFinite(parsed.x) || !isFinite(parsed.y) || !isFinite(parsed.scale)) return false;
      view = { x: parsed.x, y: parsed.y, scale: Math.max(0.2, Math.min(3.5, parsed.scale)) };
      applyView();
      return true;
    } catch (_) {
      return false;
    }
  }
  function computeLayout() {
    layout = new Map();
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
    if (!snapshot) return;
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
    if (!layout.size) return;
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
    view.scale = Math.max(0.2, Math.min(1.6, Math.min(width / spanX, height / spanY)));
    view.x = (width - (minX + maxX) * view.scale) / 2;
    view.y = (height - (minY + maxY) * view.scale) / 2 + 14;
    applyView();
    saveView();
  }
  function zoomAt(factor, clientX, clientY) {
    const rect = svg.getBoundingClientRect();
    const cx = clientX - rect.left;
    const cy = clientY - rect.top;
    const next = Math.max(0.2, Math.min(3.5, view.scale * factor));
    const ratio = next / view.scale;
    view.x = cx - (cx - view.x) * ratio;
    view.y = cy - (cy - view.y) * ratio;
    view.scale = next;
    applyView();
    saveView();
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
    selectedId = id;
    updateDetails(nodeById.get(String(id)));
    renderGraph();
  }
  function clearSelection() {
    selectedId = null;
    updateDetails(null);
    renderGraph();
  }
  function render(data) {
    if (!data || !Array.isArray(data.nodes)) return;
    snapshot = data;
    nodeById = new Map();
    snapshot.nodes.forEach(function (node) { nodeById.set(String(node.id), node); });
    computeLayout();
    tickEl.textContent = String(snapshot.tick);
    countEl.textContent = String(snapshot.nodes.length);
    if (!fitted) {
      fitted = true;
      if (!restoreView()) fitView();
    }
    if (selectedId !== null && !nodeById.has(String(selectedId))) {
      selectedId = null;
      updateDetails(null);
    } else if (selectedId !== null) {
      updateDetails(nodeById.get(String(selectedId)));
    }
    renderGraph();
    if (LIVE) setConnection("connected", true, false);
  }
  svg.addEventListener("pointerdown", function (event) {
    if (event.button !== 0 && event.button !== undefined) return;
    if (event.target && event.target.closest && event.target.closest(".node")) return;
    dragging = { x: event.clientX, y: event.clientY, vx: view.x, vy: view.y, moved: false };
    svg.classList.add("dragging");
  });
  svg.addEventListener("pointermove", function (event) {
    if (!dragging) return;
    const dx = event.clientX - dragging.x;
    const dy = event.clientY - dragging.y;
    if (Math.abs(dx) + Math.abs(dy) > 3) dragging.moved = true;
    view.x = dragging.vx + dx;
    view.y = dragging.vy + dy;
    applyView();
  });
  function endDrag(event) {
    if (!dragging) return;
    const moved = dragging.moved;
    dragging = null;
    svg.classList.remove("dragging");
    if (moved) {
      saveView();
    } else if (event && event.target === svg) {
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
      selectedId = null;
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
  if (INITIAL_SNAPSHOT) {
    if (!LIVE) setConnection("snapshot", true, false);
    render(INITIAL_SNAPSHOT);
  } else if (!LIVE) {
    setConnection("snapshot", true, false);
  }
  if (LIVE) {
    setConnection("connecting", false, false);
    const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
    const source = new WebSocket(protocol + "//" + window.location.host + "/ws");
    source.onopen = function () { setConnection("connected", true, false); };
    source.onmessage = function (event) {
      try {
        render(JSON.parse(event.data));
      } catch (err) {
        if (window.console) console.error(err);
      }
    };
    source.onerror = function () { setConnection("reconnecting", false, true); };
  }
})();
"##;

#[cfg(any(feature = "file", feature = "browser"))]
const PAGE_SHELL: &str = r##"<body>
<header id="status-bar">
  <span class="status-dot" id="connection-dot"></span>
  <span id="connection">__CONNECTION__</span>
  <span class="sep"></span>
  <span>tick: <strong id="tick">__TICK__</strong></span>
  <span class="sep"></span>
  <span><strong id="node-count">__COUNT__</strong> nodes</span>
</header>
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
<noscript><div id="tree">__ROWS__</div></noscript>
<script>
const INITIAL_SNAPSHOT = __INITIAL__;
const LIVE = __LIVE__;
__SCRIPT__
</script>
</body>
"##;

#[cfg(feature = "file")]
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

#[cfg(any(feature = "file", feature = "browser"))]
fn state_key(state: NodeState) -> &'static str {
    match state {
        NodeState::Idle => "idle",
        NodeState::Running => "running",
        NodeState::Success => "success",
        NodeState::Failure => "failure",
        NodeState::Skipped => "skipped",
    }
}

#[cfg(any(feature = "file", feature = "browser"))]
fn snapshot_payload(snapshot: &TreeSnapshot, tick: u64) -> String {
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
        "tick": tick,
        "root": snapshot.root.raw(),
        "nodes": nodes,
    })
    .to_string()
}

#[cfg(feature = "file")]
fn json_for_script(payload: &str) -> String {
    payload
        .replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

#[cfg(any(feature = "file", feature = "browser"))]
fn render_document(
    connection: &str,
    tick: u64,
    node_count: usize,
    initial_json: &str,
    live: bool,
    refresh: bool,
    rows: &str,
) -> String {
    let mut out =
        String::from("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    if refresh {
        out.push_str("<meta http-equiv=\"refresh\" content=\"1\">\n");
    }
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    out.push_str("<title>playact2 visualizer</title>\n<style>\n");
    out.push_str(VISUALIZER_CSS);
    out.push_str("\n</style>\n</head>\n");
    let shell = PAGE_SHELL
        .replace("__CONNECTION__", connection)
        .replace("__TICK__", &tick.to_string())
        .replace("__COUNT__", &node_count.to_string())
        .replace("__ROWS__", rows)
        .replace("__INITIAL__", initial_json)
        .replace("__LIVE__", if live { "true" } else { "false" })
        .replace("__SCRIPT__", VISUALIZER_JS);
    out.push_str(&shell);
    out.push_str("</html>\n");
    out
}

#[cfg(feature = "file")]
fn render_html_page(snapshot: &TreeSnapshot, tick: u64) -> String {
    let payload = snapshot_payload(snapshot, tick);
    let initial = json_for_script(&payload);
    let rows = render_rows(snapshot);
    render_document(
        "snapshot",
        tick,
        snapshot.nodes.len(),
        &initial,
        false,
        true,
        &rows,
    )
}

#[cfg(feature = "browser")]
fn browser_page() -> String {
    render_document("connecting", 0, 0, "null", true, false, "")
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
                tick: 0,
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
    tick: u64,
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
            let page = browser_page();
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
struct PrefixedStream {
    prefix: Cursor<Vec<u8>>,
    inner: TcpStream,
}

#[cfg(feature = "browser")]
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

#[cfg(feature = "browser")]
impl Write for PrefixedStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(feature = "browser")]
fn browser_handle_websocket(stream: TcpStream, request: Vec<u8>, shared: Arc<BrowserShared>) {
    let prefixed = PrefixedStream {
        prefix: Cursor::new(request),
        inner: stream,
    };
    let Ok(mut websocket) = accept(prefixed) else {
        return;
    };
    let mut last_version = None;
    loop {
        let (snapshot, tick, version) = {
            let mut inner = shared.inner.lock().unwrap();
            loop {
                if inner.shutdown {
                    let _ = websocket.close(None);
                    return;
                }
                if let Some(snapshot) = &inner.snapshot
                    && Some(inner.version) != last_version
                {
                    break (snapshot.clone(), inner.tick, inner.version);
                }
                inner = shared
                    .ready
                    .wait_timeout(inner, Duration::from_millis(100))
                    .unwrap()
                    .0;
            }
        };
        let data = snapshot_payload(&snapshot, tick);
        if websocket.send(Message::text(data)).is_err() {
            return;
        }
        last_version = Some(version);
    }
}
