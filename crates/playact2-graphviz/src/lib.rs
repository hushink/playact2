//! Graphviz (DOT) export observer.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use petgraph::stable_graph::StableGraph;
use petgraph::visit::{EdgeRef, IntoEdgeReferences};
use playact2::{NodeState, Observer, ObserverEvent, TreeSnapshot};

/// Observer that exports the tree as a Graphviz DOT file, rewriting it whenever the structure or a node state changes.
pub struct GraphvizObserver {
    path: PathBuf,
    snapshot: Option<TreeSnapshot>,
    dirty: bool,
    last_error: Option<String>,
}

impl GraphvizObserver {
    /// Creates an observer that writes to `path` (creating or overwriting the file).
    pub fn to_file(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            snapshot: None,
            dirty: false,
            last_error: None,
        }
    }

    /// Renders a tree snapshot as a Graphviz DOT graph with unified ellipse nodes, single-line
    /// name labels, and state fill colors (idle nodes stay white with a black outline).
    pub fn to_dot(snapshot: &TreeSnapshot) -> String {
        let graph = snapshot_graph(snapshot);
        let mut out = String::from(
            "digraph playact2 {\n  rankdir=TB;\n  nodesep=0.4;\n  ranksep=0.6;\n  node [shape=ellipse, fontsize=12];\n  edge [arrowsize=0.7];\n",
        );
        for index in graph.node_indices() {
            let node = graph[index];
            let label = escape_dot(&node.name);
            match state_fill(node.state) {
                Some(fill) => out.push_str(&format!(
                    "  n{} [label=\"{label}\", style=filled, fillcolor=\"{fill}\"];\n",
                    node.id.raw(),
                )),
                None => out.push_str(&format!("  n{} [label=\"{label}\"];\n", node.id.raw())),
            }
        }
        for edge in graph.edge_references() {
            out.push_str(&format!(
                "  n{} -> n{};\n",
                graph[edge.source()].id.raw(),
                graph[edge.target()].id.raw()
            ));
        }
        out.push_str("}\n");
        out
    }

    /// Most recent write error (`Observer` callbacks cannot return errors, so it is recorded here).
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    fn write_if_dirty(&mut self) {
        if !self.dirty {
            return;
        }
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let dot = Self::to_dot(snapshot);
        self.dirty = false;
        if let Err(err) = fs::write(&self.path, dot) {
            self.last_error = Some(err.to_string());
        }
    }
}

impl Observer for GraphvizObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        let ObserverEvent::NodeStateChanged(change) = event else {
            return;
        };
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

    fn on_tree_snapshot(&mut self, snapshot: &TreeSnapshot) {
        self.snapshot = Some(snapshot.clone());
        self.dirty = true;
        self.write_if_dirty();
    }

    fn flush(&mut self) {
        self.write_if_dirty();
    }
}

fn snapshot_graph(snapshot: &TreeSnapshot) -> StableGraph<&playact2::NodeSnapshot, ()> {
    let mut graph = StableGraph::new();
    let mut index_by_id = HashMap::with_capacity(snapshot.nodes.len());
    for node in &snapshot.nodes {
        index_by_id.insert(node.id, graph.add_node(node));
    }
    for node in &snapshot.nodes {
        let Some(&source) = index_by_id.get(&node.id) else {
            continue;
        };
        for child in &node.children {
            if let Some(&target) = index_by_id.get(child) {
                graph.add_edge(source, target, ());
            }
        }
    }
    graph
}

fn escape_dot(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            other => out.push(other),
        }
    }
    out
}

fn state_fill(state: NodeState) -> Option<&'static str> {
    match state {
        NodeState::Idle => None,
        NodeState::Running => Some("yellow"),
        NodeState::Success => Some("green"),
        NodeState::Failure => Some("red"),
        NodeState::Skipped => Some("gray"),
    }
}
