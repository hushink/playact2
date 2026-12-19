//! Graphviz (DOT) export observer.

use std::fs;
use std::path::PathBuf;

use playact2::{NodeKind, NodeState, Observer, ObserverEvent, TreeSnapshot};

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

    /// Renders a tree snapshot as a Graphviz DOT graph with node kinds as shapes and states as colors.
    pub fn to_dot(snapshot: &TreeSnapshot) -> String {
        let mut out = String::from("digraph playact2 {\n  rankdir=TB;\n");
        for node in &snapshot.nodes {
            out.push_str(&format!(
                "  n{} [label=\"{}\\n{}\\n{}\", shape={}, style=filled, fillcolor=\"{}\"];\n",
                node.id.raw(),
                escape_dot(&node.name),
                kind_label(node.kind),
                state_label(node.state),
                kind_shape(node.kind),
                state_color(node.state),
            ));
        }
        for node in &snapshot.nodes {
            for child in &node.children {
                out.push_str(&format!("  n{} -> n{};\n", node.id.raw(), child.raw()));
            }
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
        if let Some(node) = snapshot.nodes.iter_mut().find(|node| node.id == change.node) {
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

fn kind_label(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Action => "Action",
        NodeKind::Condition => "Condition",
        NodeKind::Decorator => "Decorator",
        NodeKind::Control => "Control",
    }
}

fn kind_shape(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Action => "box",
        NodeKind::Condition => "diamond",
        NodeKind::Decorator => "trapezium",
        NodeKind::Control => "ellipse",
    }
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

fn state_color(state: NodeState) -> &'static str {
    match state {
        NodeState::Idle => "white",
        NodeState::Running => "yellow",
        NodeState::Success => "green",
        NodeState::Failure => "red",
        NodeState::Skipped => "gray",
    }
}
