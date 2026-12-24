//! Live XML observer for `playact2` runtime trees.
//!
//! [`RuntimeXmlObserver`] receives the static structure metadata
//! ([`TreeMetadataSnapshot`]: tree ID, registration names, raw port values, hierarchy) and the
//! runtime state snapshot/events from the engine, and maps the live tree to XML nodes:
//!
//! - [`RuntimeXmlObserver::render_xml`] renders a well-formed, behavior-tree-shaped live XML view
//!   using real node registration tags plus `_state` / `_id` metadata attributes and root
//!   `tick_seq` / `root_state` attributes. It falls back to the node kind tag (`Action`, `Control`,
//!   ...) when a node has no registration name, and works even without a tree ID.
//! - [`RuntimeXmlObserver::tree_definition`] / [`RuntimeXmlObserver::render_definition_xml`] build
//!   a loadable [`TreeDefinition`] (and `<root PLAYACT_format="1">` XML) from the captured static
//!   metadata; they require a tree ID and registration names for every node.
//!
//! The observer is cheap to clone; clones share the same live state, so a GUI/monitor thread can
//! keep a clone and call `render_xml()` while the tick thread feeds the boxed observer.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex};

use playact2::{
    NodeDef, NodeId, NodeKind, NodeMetadataSnapshot, NodeState, Observer, ObserverEvent,
    TreeDefinition, TreeMetadataSnapshot, TreeSnapshot,
};
use playact2_xml::write_xml;

/// Errors from converting captured runtime metadata into a definition or definition XML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeXmlError {
    /// The observer has not received tree structure metadata yet (not attached or not built).
    NotReady,
    /// Definition XML requires a non-empty tree ID (`TreeBuilder::named` / `Factory::instantiate_tree`).
    MissingTreeId,
    /// A node has no registration name, so a loadable tag cannot be determined.
    MissingRegistrationName { node: String },
    /// Captured metadata is internally inconsistent (missing node or cycle).
    InvalidStructure { node: String },
    /// `playact2-xml` serialization rejected the definition.
    Serialization(String),
}

impl fmt::Display for RuntimeXmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RuntimeXmlError::NotReady => {
                f.write_str("runtime XML observer has not received structure metadata")
            }
            RuntimeXmlError::MissingTreeId => {
                f.write_str("tree has no stored tree ID; call TreeBuilder::named(...) before build")
            }
            RuntimeXmlError::MissingRegistrationName { node } => write!(
                f,
                "node '{node}' has no registration name for XML export; use NodeBuilder::with_definition_name or build via Factory::instantiate_tree"
            ),
            RuntimeXmlError::InvalidStructure { node } => {
                write!(f, "invalid tree structure metadata at '{node}'")
            }
            RuntimeXmlError::Serialization(message) => {
                write!(f, "XML serialization failed: {message}")
            }
        }
    }
}

impl std::error::Error for RuntimeXmlError {}

#[derive(Default)]
struct State {
    metadata: Option<TreeMetadataSnapshot>,
    snapshot: Option<TreeSnapshot>,
    tick_seq: u64,
}

/// Observer that maintains a live XML representation of a runtime tree.
///
/// Clones share the same underlying state.
#[derive(Clone, Default)]
pub struct RuntimeXmlObserver {
    state: Arc<Mutex<State>>,
}

impl RuntimeXmlObserver {
    pub fn new() -> Self {
        Self::default()
    }

    /// Renders the current live tree as well-formed XML, or `None` before structure metadata arrives.
    ///
    /// The document uses behavior-tree tags (registration names, falling back to kind tags) with
    /// runtime attributes `_id` (NodeId) and `_state` (`idle`/`running`/`success`/`failure`/`skipped`),
    /// plus `tick_seq` and `root_state` on `<root>`. Port values are emitted as node attributes.
    pub fn render_xml(&self) -> Option<String> {
        let state = self.state.lock().unwrap();
        render_live_xml(&state)
    }

    /// Builds a static loadable [`TreeDefinition`] from the captured structure metadata.
    ///
    /// Requires a non-empty tree ID and a registration name for every node; returns
    /// [`RuntimeXmlError::NotReady`] before structure metadata is received.
    pub fn tree_definition(&self) -> Result<TreeDefinition, RuntimeXmlError> {
        let state = self.state.lock().unwrap();
        build_definition(&state)
    }

    /// Serializes the static definition as `<root PLAYACT_format="1">` XML via `playact2-xml`.
    pub fn render_definition_xml(&self) -> Result<String, RuntimeXmlError> {
        let definition = self.tree_definition()?;
        write_xml(&definition).map_err(|err| RuntimeXmlError::Serialization(err.to_string()))
    }

    /// Latest observed tick sequence.
    pub fn tick_seq(&self) -> u64 {
        self.state.lock().unwrap().tick_seq
    }
}

impl Observer for RuntimeXmlObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        let mut state = self.state.lock().unwrap();
        match event {
            ObserverEvent::NodeStateChanged(change) => {
                state.tick_seq = state.tick_seq.max(change.tick_seq);
                if let Some(snapshot) = &mut state.snapshot
                    && let Some(node) = snapshot
                        .nodes
                        .iter_mut()
                        .find(|node| node.id == change.node)
                {
                    node.state = change.new;
                }
            }
            ObserverEvent::TreeTickStarted { sequence } => {
                state.tick_seq = state.tick_seq.max(*sequence);
            }
            ObserverEvent::TreeTickFinished {
                sequence,
                root_state,
            } => {
                state.tick_seq = state.tick_seq.max(*sequence);
                if let Some(snapshot) = &mut state.snapshot {
                    let root = snapshot.root;
                    if let Some(node) = snapshot.nodes.iter_mut().find(|node| node.id == root) {
                        node.state = *root_state;
                    }
                }
            }
            _ => {}
        }
    }

    fn on_tree_snapshot(&mut self, snapshot: &TreeSnapshot) {
        self.state.lock().unwrap().snapshot = Some(snapshot.clone());
    }

    fn on_tree_structure(&mut self, metadata: &TreeMetadataSnapshot) {
        self.state.lock().unwrap().metadata = Some(metadata.clone());
    }
}

fn render_live_xml(state: &State) -> Option<String> {
    let metadata = state.metadata.as_ref()?;
    let nodes: HashMap<NodeId, &NodeMetadataSnapshot> =
        metadata.nodes.iter().map(|node| (node.id, node)).collect();
    let states: HashMap<NodeId, NodeState> = state
        .snapshot
        .as_ref()
        .map(|snapshot| {
            snapshot
                .nodes
                .iter()
                .map(|node| (node.id, node.state))
                .collect()
        })
        .unwrap_or_default();
    let root_state = states
        .get(&metadata.root)
        .copied()
        .unwrap_or(NodeState::Idle);
    let tree_id = metadata.tree_id.as_deref().filter(|id| !id.is_empty());

    let mut out = String::from("<root PLAYACT_format=\"1\"");
    if let Some(id) = tree_id {
        out.push_str(&format!(" main_tree_to_execute=\"{}\"", escape_attr(id)));
    }
    out.push_str(&format!(
        " tick_seq=\"{}\" root_state=\"{}\">\n",
        state.tick_seq,
        state_name(root_state)
    ));
    match tree_id {
        Some(id) => out.push_str(&format!("  <BehaviorTree ID=\"{}\">\n", escape_attr(id))),
        None => out.push_str("  <BehaviorTree>\n"),
    }
    if let Some(root) = nodes.get(&metadata.root) {
        render_node(root, &nodes, &states, 2, &mut out);
    }
    out.push_str("  </BehaviorTree>\n</root>\n");
    Some(out)
}

fn render_node(
    node: &NodeMetadataSnapshot,
    nodes: &HashMap<NodeId, &NodeMetadataSnapshot>,
    states: &HashMap<NodeId, NodeState>,
    depth: usize,
    out: &mut String,
) {
    let pad = "  ".repeat(depth);
    let tag = node
        .registration_name
        .as_deref()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| kind_tag(node.kind));
    let state = states.get(&node.id).copied().unwrap_or(NodeState::Idle);
    out.push_str(&format!("{pad}<{tag} name=\"{}\"", escape_attr(&node.name)));
    for port in &node.ports {
        if matches!(port.port.as_str(), "name" | "_id" | "_state") {
            continue;
        }
        out.push_str(&format!(" {}=\"{}\"", port.port, escape_attr(&port.value)));
    }
    out.push_str(&format!(
        " _id=\"{}\" _state=\"{}\"",
        node.id.raw(),
        state_name(state)
    ));
    if node.children.is_empty() {
        out.push_str("/>\n");
        return;
    }
    out.push_str(">\n");
    for child_id in &node.children {
        if let Some(child) = nodes.get(child_id) {
            render_node(child, nodes, states, depth + 1, out);
        }
    }
    out.push_str(&format!("{pad}</{tag}>\n"));
}

fn build_definition(state: &State) -> Result<TreeDefinition, RuntimeXmlError> {
    let metadata = state.metadata.as_ref().ok_or(RuntimeXmlError::NotReady)?;
    let tree_id = metadata
        .tree_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .ok_or(RuntimeXmlError::MissingTreeId)?
        .to_string();
    let nodes: HashMap<NodeId, &NodeMetadataSnapshot> =
        metadata.nodes.iter().map(|node| (node.id, node)).collect();
    let mut visiting = HashSet::new();
    let root = build_node_def(metadata.root, &nodes, &mut visiting)?;
    Ok(TreeDefinition::new(tree_id, root))
}

fn build_node_def(
    id: NodeId,
    nodes: &HashMap<NodeId, &NodeMetadataSnapshot>,
    visiting: &mut HashSet<NodeId>,
) -> Result<NodeDef, RuntimeXmlError> {
    let node = nodes
        .get(&id)
        .ok_or_else(|| RuntimeXmlError::InvalidStructure {
            node: format!("missing node id {}", id.raw()),
        })?;
    if !visiting.insert(id) {
        return Err(RuntimeXmlError::InvalidStructure {
            node: node.full_path.clone(),
        });
    }
    let registration_name = node
        .registration_name
        .as_deref()
        .filter(|name| !name.is_empty())
        .ok_or_else(|| RuntimeXmlError::MissingRegistrationName {
            node: node.full_path.clone(),
        })?;
    let mut def = NodeDef::new(registration_name).with_instance_name(node.name.clone());
    for port in &node.ports {
        def = def.with_port(port.port.clone(), port.value.clone());
    }
    for child in &node.children {
        def = def.with_child(build_node_def(*child, nodes, visiting)?);
    }
    visiting.remove(&id);
    Ok(def)
}

fn kind_tag(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Action => "Action",
        NodeKind::Condition => "Condition",
        NodeKind::Control => "Control",
        NodeKind::Decorator => "Decorator",
    }
}

fn state_name(state: NodeState) -> &'static str {
    match state {
        NodeState::Idle => "idle",
        NodeState::Running => "running",
        NodeState::Success => "success",
        NodeState::Failure => "failure",
        NodeState::Skipped => "skipped",
    }
}

fn escape_attr(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            ch if (ch as u32) < 0x20 => {}
            ch => out.push(ch),
        }
    }
    out
}
