//! playact2's own monitor protocol wire types and JSON Schema contract (WebSocket text frames + JSON).
//! Currently unified at protocol version 1 (every envelope carries `protocol_version`).

use playact2::{
    BlackboardChangeKind, BlackboardSnapshot, NodeKind, NodeModel, NodeModelKind, NodeState,
    ObserverEvent, PortDirection, PortModel, PortModelDirection, PortValueSource, ResolvedPortValue,
    TreeMetadataSnapshot, TreeSnapshot, ValueView,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::replay::{AuditRecording, RecordedMonitorEvent, RecordedPortValues};

/// Current protocol version (unified at 1 during development).
pub const PROTOCOL_VERSION: u32 = 1;

/// Capabilities declared by the server in `Welcome`.
pub const CAPABILITIES: &[&str] = &[
    "tree_snapshot",
    "state_stream",
    "blackboard_snapshot",
    "blackboard_changes",
    "interactive",
    "control",
    "breakpoints",
    "blackboard_edit",
    "recording",
    "audit_recording",
    "event_timestamps",
    "heartbeat",
    "tree_metadata",
    "resolved_ports",
    "node_models",
    "port_value_recording",
    "runtime_xml",
    "tree_definition",
    "port_value_breakpoints",
    "port_value_filter",
    "tree_replacement",
    "script_breakpoints",
];

/// Extra capability advertised by multi-tree monitor servers.
pub const MULTI_TREE_CAPABILITY: &str = "multi_tree";

/// Client → server envelope (every message carries the protocol version).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClientEnvelope {
    pub protocol_version: u32,
    pub message: ClientMessage,
}

/// Client request messages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// Handshake; non-loopback connections must provide a token.
    Hello {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
    },
    /// Requests the tree structure and current node-state snapshot.
    GetTree,
    /// Requests a read-only blackboard snapshot.
    GetBlackboard,
    /// Pause: the next host `before_tick` blocks (does not interrupt an in-progress tick).
    Pause,
    /// Resumes execution and clears unconsumed step permits.
    Resume,
    /// Step: allows one tick (if not paused, pauses first and then allows one).
    Step,
    /// Adds/updates a breakpoint.
    AddBreakpoint {
        id: String,
        condition: BreakpointCondition,
    },
    /// Removes a breakpoint; returns `unknown_breakpoint` error if it does not exist.
    RemoveBreakpoint {
        id: String,
    },
    /// Modifies a blackboard value online (applied between host ticks or while paused in a node hook).
    SetBlackboard {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        key: String,
        value: Value,
        /// Target type: `bool`/`i8`..`i64`/`u8`..`u64`/`f32`/`f64`/`string`;
        /// when omitted, inferred from an existing entry's type (new keys must specify it explicitly).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value_type: Option<String>,
    },
    /// Removes a blackboard entry online (applied at host tick boundaries or while a node hook is paused and waiting).
    UnsetBlackboard {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        key: String,
    },
    /// Clears all blackboard entries online (`command_result.key` is fixed to `"*"`).
    ClearBlackboard {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
    },
    /// Halts the whole tree or a specified node online (applied at host tick boundaries; omitting `node` means the whole tree).
    /// `command_result.key` is `"*"` (whole tree) or the node number.
    Halt {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<u32>,
    },
    StartRecording,
    StopRecording,
    GetRecording,
    /// Gets the full recording document with timestamps, initial snapshots, and control command audits.
    GetAuditRecording,
    /// Toggles whether the real-time event stream carries timing metadata (when enabled, pushes `timestamped_event` instead).
    SetEventTimestamps {
        enabled: bool,
    },
    /// Lists the tree names available on a multi-tree monitor server.
    ListTrees,
    /// Selects the active tree on a multi-tree monitor server.
    SelectTree {
        tree: String,
    },
    /// Requests static tree structure metadata (tree ID, registration names, raw port values).
    GetTreeMetadata,
    /// Subscribes to resolved port values for the active tree (sending a snapshot on enable, then
    /// per-tick updates); disabling stops updates and releases capture when no subscriber remains.
    SubscribePortValues {
        enabled: bool,
    },
    /// Requests registered node models (port declarations, defaults, descriptions).
    GetNodeModels,
    /// Requests resolved port value records captured by `start_recording`.
    GetPortValuesRecording,
    /// Requests the live runtime XML rendered by the host-registered provider.
    GetRuntimeXml,
    /// Requests the loadable tree definition XML from the host-registered provider.
    GetTreeDefinition,
    /// Sets the per-connection resolved port value filter/throttle (`None` means unrestricted).
    SetPortValueFilter {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nodes: Option<Vec<u32>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ports: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_interval_ms: Option<u64>,
    },
    /// Requests a full resolved port value snapshot for the active tree using the current filter.
    GetPortValues,
    /// Queues an atomic whole-tree replacement from a definition XML (applied at the host tick boundary via `Monitor::before_tick` / `apply_pending_commands`).
    ReplaceTreeDefinition {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        xml: String,
        #[serde(default)]
        preserve_blackboard: bool,
    },
}

/// Breakpoint trigger conditions (event breakpoints are evaluated when observer events arrive; `node_before_tick` is evaluated by a runtime hook before the node ticks).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BreakpointCondition {
    /// The specified node enters the specified state (pauses the next tick on a hit).
    NodeState { node: u32, state: MonitorNodeState },
    /// Node execution error (`node` omitted means any node).
    NodeError {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<u32>,
    },
    /// Pauses just before the specified node ticks (the host must drive it through `Monitor::before_tick` to install the hook).
    NodeBeforeTick { node: u32 },
    /// Pauses after the specified node's tick returns (`after_tick` hook phase, before state updates).
    NodeAfterTick { node: u32 },
    /// Blackboard entry changes (`key` omitted means any key); pauses the next tick on a hit.
    BlackboardChanged {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
    },
    /// A resolved port value matches (`node`/`type_name`/`value` omitted match any); pauses the next tick on a hit.
    PortValue {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<u32>,
        port: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<Value>,
    },
    /// Script execution reaches the specified line (`node`/`column` omitted match any); pauses inside script evaluation.
    ScriptLine {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<u32>,
        line: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        column: Option<u32>,
    },
}

/// Breakpoint definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BreakpointInfo {
    pub id: String,
    pub condition: BreakpointCondition,
}

/// Control-state snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ControlStateInfo {
    pub paused: bool,
    pub pending_steps: u32,
    pub recording: bool,
    pub breakpoints: Vec<BreakpointInfo>,
}

/// Breakpoint hit notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BreakpointHitInfo {
    pub id: String,
    pub node: u32,
    pub message: String,
}

/// Blackboard-change breakpoint hit notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlackboardBreakpointHitInfo {
    pub id: String,
    pub key: String,
    pub message: String,
}

/// Port-value breakpoint hit notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PortValueBreakpointHitInfo {
    pub id: String,
    pub node: u32,
    pub port: String,
    pub tick_seq: u64,
    pub message: String,
}

/// Script-line breakpoint hit notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScriptBreakpointHitInfo {
    pub id: String,
    pub node: u32,
    pub line: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
    pub message: String,
}

/// Online blackboard edit/halt result notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CommandResultInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    pub key: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Control-plane notification (used by `Monitor::subscribe_control` and server message conversion).
#[derive(Debug, Clone, PartialEq)]
pub enum ControlNotification {
    State(ControlStateInfo),
    BreakpointHit(BreakpointHitInfo),
    BlackboardBreakpointHit(BlackboardBreakpointHitInfo),
    PortValueBreakpointHit(PortValueBreakpointHitInfo),
    ScriptBreakpointHit(ScriptBreakpointHitInfo),
    CommandResult(CommandResultInfo),
}

/// Server → client envelope (every message carries the protocol version).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ServerEnvelope {
    pub protocol_version: u32,
    pub message: ServerMessage,
}

/// Server push/response messages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// Handshake succeeded.
    Welcome {
        server_version: String,
        capabilities: Vec<String>,
    },
    /// Tree structure and node-state snapshot.
    TreeSnapshot { tree: MonitorTreeSnapshot },
    /// Read-only blackboard snapshot.
    BlackboardSnapshot {
        blackboard: MonitorBlackboardSnapshot,
    },
    /// Real-time observer event.
    Event { event: MonitorEvent },
    /// Control state.
    ControlState {
        paused: bool,
        pending_steps: u32,
        recording: bool,
        breakpoints: Vec<BreakpointInfo>,
    },
    /// Breakpoint hit notification.
    BreakpointHit {
        id: String,
        node: u32,
        message: String,
    },
    /// Blackboard-change breakpoint hit notification.
    BlackboardBreakpointHit {
        id: String,
        key: String,
        message: String,
    },
    /// Port-value breakpoint hit notification.
    PortValueBreakpointHit {
        id: String,
        node: u32,
        port: String,
        tick_seq: u64,
        message: String,
    },
    /// Script-line breakpoint hit notification.
    ScriptBreakpointHit {
        id: String,
        node: u32,
        line: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        column: Option<u32>,
        message: String,
    },
    /// Online blackboard edit/halt result.
    CommandResult {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        key: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// List of recorded events.
    Recording { events: Vec<MonitorEvent> },
    /// Full audit recording document (initial snapshots + timestamped events + control command audits).
    AuditRecording { recording: AuditRecording },
    /// Real-time event with timestamp and tick duration (sent after the client enables `SetEventTimestamps`).
    TimestampedEvent { record: RecordedMonitorEvent },
    /// Acknowledgment of `SetEventTimestamps`.
    EventTimestamps { enabled: bool },
    /// Tree names available on a multi-tree monitor server.
    TreeList { trees: Vec<String> },
    /// Confirmation that the active tree was selected on a multi-tree monitor server.
    TreeSelected { tree: String },
    /// Static tree structure metadata.
    TreeMetadata { metadata: MonitorTreeMetadata },
    /// Acknowledgment of `SubscribePortValues`.
    PortValuesSubscription { enabled: bool },
    /// Full current resolved port values (sent when port-value streaming is enabled or resynced).
    PortValuesSnapshot { values: Vec<MonitorResolvedPort> },
    /// Incremental resolved port values captured during one tree tick.
    PortValues { values: Vec<MonitorResolvedPort> },
    /// Acknowledgment of `SetPortValueFilter`; subsequent snapshots/deltas use this filter.
    PortValueFilter {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nodes: Option<Vec<u32>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ports: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_interval_ms: Option<u64>,
    },
    /// Registered node models (response to `get_node_models`).
    NodeModels { models: Vec<MonitorNodeModel> },
    /// Recorded resolved port value updates (response to `get_port_values_recording`).
    PortValuesRecording {
        records: Vec<RecordedPortValues>,
    },
    /// Live runtime XML from the host-registered provider.
    RuntimeXml { xml: String },
    /// Loadable tree definition XML from the host-registered provider.
    TreeDefinition { xml: String },
    /// Server heartbeat (sent periodically when `with_heartbeat_interval` is enabled).
    Heartbeat { elapsed_ms: u64 },
    /// Error (code is a stable machine-readable identifier).
    Error { code: String, message: String },
}

impl ServerMessage {
    pub(crate) fn from_control(notification: ControlNotification) -> Self {
        match notification {
            ControlNotification::State(state) => ServerMessage::ControlState {
                paused: state.paused,
                pending_steps: state.pending_steps,
                recording: state.recording,
                breakpoints: state.breakpoints,
            },
            ControlNotification::BreakpointHit(hit) => ServerMessage::BreakpointHit {
                id: hit.id,
                node: hit.node,
                message: hit.message,
            },
            ControlNotification::BlackboardBreakpointHit(hit) => {
                ServerMessage::BlackboardBreakpointHit {
                    id: hit.id,
                    key: hit.key,
                    message: hit.message,
                }
            }
            ControlNotification::PortValueBreakpointHit(hit) => {
                ServerMessage::PortValueBreakpointHit {
                    id: hit.id,
                    node: hit.node,
                    port: hit.port,
                    tick_seq: hit.tick_seq,
                    message: hit.message,
                }
            }
            ControlNotification::ScriptBreakpointHit(hit) => {
                ServerMessage::ScriptBreakpointHit {
                    id: hit.id,
                    node: hit.node,
                    line: hit.line,
                    column: hit.column,
                    message: hit.message,
                }
            }
            ControlNotification::CommandResult(result) => ServerMessage::CommandResult {
                request_id: result.request_id,
                key: result.key,
                ok: result.ok,
                error: result.error,
            },
        }
    }
}

/// Wire node-kind enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MonitorNodeKind {
    Action,
    Condition,
    Control,
    Decorator,
}

impl From<NodeKind> for MonitorNodeKind {
    fn from(kind: NodeKind) -> Self {
        match kind {
            NodeKind::Action => MonitorNodeKind::Action,
            NodeKind::Condition => MonitorNodeKind::Condition,
            NodeKind::Control => MonitorNodeKind::Control,
            NodeKind::Decorator => MonitorNodeKind::Decorator,
        }
    }
}

/// Wire node-state enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MonitorNodeState {
    Idle,
    Running,
    Success,
    Failure,
    Skipped,
}

impl From<NodeState> for MonitorNodeState {
    fn from(state: NodeState) -> Self {
        match state {
            NodeState::Idle => MonitorNodeState::Idle,
            NodeState::Running => MonitorNodeState::Running,
            NodeState::Success => MonitorNodeState::Success,
            NodeState::Failure => MonitorNodeState::Failure,
            NodeState::Skipped => MonitorNodeState::Skipped,
        }
    }
}

/// Read-only tree snapshot (wire format).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MonitorTreeSnapshot {
    pub root: u32,
    pub nodes: Vec<MonitorNodeSnapshot>,
}

impl From<TreeSnapshot> for MonitorTreeSnapshot {
    fn from(snapshot: TreeSnapshot) -> Self {
        Self {
            root: snapshot.root.raw(),
            nodes: snapshot
                .nodes
                .into_iter()
                .map(|node| MonitorNodeSnapshot {
                    id: node.id.raw(),
                    name: node.name,
                    full_path: node.full_path,
                    kind: node.kind.into(),
                    state: node.state.into(),
                    children: node.children.into_iter().map(|id| id.raw()).collect(),
                })
                .collect(),
        }
    }
}

/// Wire snapshot of a single node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MonitorNodeSnapshot {
    pub id: u32,
    pub name: String,
    pub full_path: String,
    pub kind: MonitorNodeKind,
    pub state: MonitorNodeState,
    pub children: Vec<u32>,
}

/// Wire port direction enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MonitorPortDirection {
    Input,
    Output,
    InOut,
}

impl From<PortDirection> for MonitorPortDirection {
    fn from(direction: PortDirection) -> Self {
        match direction {
            PortDirection::Input => MonitorPortDirection::Input,
            PortDirection::Output => MonitorPortDirection::Output,
            PortDirection::InOut => MonitorPortDirection::InOut,
        }
    }
}

impl From<PortModelDirection> for MonitorPortDirection {
    fn from(direction: PortModelDirection) -> Self {
        match direction {
            PortModelDirection::Input => MonitorPortDirection::Input,
            PortModelDirection::Output => MonitorPortDirection::Output,
            PortModelDirection::InOut => MonitorPortDirection::InOut,
        }
    }
}

impl From<NodeModelKind> for MonitorNodeKind {
    fn from(kind: NodeModelKind) -> Self {
        match kind {
            NodeModelKind::Action => MonitorNodeKind::Action,
            NodeModelKind::Condition => MonitorNodeKind::Condition,
            NodeModelKind::Control => MonitorNodeKind::Control,
            NodeModelKind::Decorator | NodeModelKind::SubTree => MonitorNodeKind::Decorator,
        }
    }
}

/// Origin of a resolved port value on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MonitorPortSource {
    Blackboard,
    Default,
    Written,
}

impl From<PortValueSource> for MonitorPortSource {
    fn from(source: PortValueSource) -> Self {
        match source {
            PortValueSource::Blackboard => MonitorPortSource::Blackboard,
            PortValueSource::Default => MonitorPortSource::Default,
            PortValueSource::Written => MonitorPortSource::Written,
        }
    }
}

/// Wire representation of a resolved, strongly typed port value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MonitorResolvedPort {
    pub node: u32,
    pub port: String,
    pub key: String,
    pub direction: MonitorPortDirection,
    pub value: MonitorValue,
    pub source: MonitorPortSource,
    pub tick_seq: u64,
}

impl MonitorResolvedPort {
    pub(crate) fn from_resolved(
        resolved: &ResolvedPortValue,
        monitor_value: impl FnOnce(&ValueView) -> MonitorValue,
    ) -> Self {
        Self {
            node: resolved.node.raw(),
            port: resolved.port.clone(),
            key: resolved.key.clone(),
            direction: resolved.direction.into(),
            value: monitor_value(&resolved.value),
            source: resolved.source.into(),
            tick_seq: resolved.tick_seq,
        }
    }
}

/// Raw port binding from tree metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MonitorPortBinding {
    pub port: String,
    pub value: String,
}

/// Static metadata of a single node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MonitorNodeMetadata {
    pub id: u32,
    pub name: String,
    pub full_path: String,
    pub kind: MonitorNodeKind,
    pub registration_name: Option<String>,
    pub ports: Vec<MonitorPortBinding>,
}

/// Static tree structure metadata (tree ID, registration names, raw port bindings, hierarchy).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MonitorTreeMetadata {
    pub tree_id: Option<String>,
    pub root: u32,
    pub nodes: Vec<MonitorNodeMetadata>,
}

impl From<&TreeMetadataSnapshot> for MonitorTreeMetadata {
    fn from(metadata: &TreeMetadataSnapshot) -> Self {
        Self {
            tree_id: metadata.tree_id.clone(),
            root: metadata.root.raw(),
            nodes: metadata
                .nodes
                .iter()
                .map(|node| MonitorNodeMetadata {
                    id: node.id.raw(),
                    name: node.name.clone(),
                    full_path: node.full_path.clone(),
                    kind: node.kind.into(),
                    registration_name: node.registration_name.clone(),
                    ports: node
                        .ports
                        .iter()
                        .map(|port| MonitorPortBinding {
                            port: port.port.clone(),
                            value: port.value.clone(),
                        })
                        .collect(),
                })
                .collect(),
        }
    }
}

/// Wire port declaration from a node model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MonitorPortModel {
    pub name: String,
    pub direction: MonitorPortDirection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Wire node model (manifest) with declared ports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MonitorNodeModel {
    pub id: String,
    pub kind: MonitorNodeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub ports: Vec<MonitorPortModel>,
}

impl From<PortModel> for MonitorPortModel {
    fn from(port: PortModel) -> Self {
        Self {
            name: port.name,
            direction: port.direction.into(),
            type_name: port.type_name,
            default_value: port.default_value,
            description: port.description,
        }
    }
}

impl From<NodeModel> for MonitorNodeModel {
    fn from(model: NodeModel) -> Self {
        Self {
            id: model.id,
            kind: model.kind.into(),
            description: model.description,
            ports: model.ports.into_iter().map(Into::into).collect(),
        }
    }
}

/// Read-only blackboard value representation: always includes the type name; primitives and strings include a JSON value; other types have `value` as `None`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MonitorValue {
    pub type_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

impl MonitorValue {
    pub fn from_value_view(view: &ValueView) -> Self {
        Self {
            type_name: view.type_name().to_string(),
            value: primitive_json(view),
        }
    }
}

impl From<&ValueView> for MonitorValue {
    fn from(view: &ValueView) -> Self {
        Self::from_value_view(view)
    }
}

fn primitive_json(view: &ValueView) -> Option<Value> {
    macro_rules! check {
        ($($ty:ty),* $(,)?) => {
            $(
                if let Some(value) = view.downcast_ref::<$ty>() {
                    return serde_json::to_value(value).ok();
                }
            )*
        };
    }
    check!(bool, String, i8, i16, i32, i64, u8, u16, u32, u64, f32, f64);
    None
}

/// Wire format of a blackboard entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MonitorBlackboardEntry {
    pub key: String,
    pub value: MonitorValue,
}

/// Read-only blackboard snapshot (sorted by key).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct MonitorBlackboardSnapshot {
    pub entries: Vec<MonitorBlackboardEntry>,
}

impl From<BlackboardSnapshot> for MonitorBlackboardSnapshot {
    fn from(snapshot: BlackboardSnapshot) -> Self {
        Self {
            entries: snapshot
                .entries
                .into_iter()
                .map(|(key, view)| MonitorBlackboardEntry {
                    key,
                    value: MonitorValue::from_value_view(&view),
                })
                .collect(),
        }
    }
}

/// Wire format of a blackboard change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MonitorBlackboardChange {
    Written { value: MonitorValue },
    Removed,
}

/// Wire format of a real-time observer event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MonitorEvent {
    NodeStateChanged {
        node: u32,
        old: MonitorNodeState,
        new: MonitorNodeState,
        tick_seq: u64,
    },
    TreeTickStarted {
        sequence: u64,
    },
    TreeTickFinished {
        sequence: u64,
        root_state: MonitorNodeState,
    },
    BlackboardChanged {
        key: String,
        change: MonitorBlackboardChange,
    },
    NodeError {
        node: u32,
        message: String,
    },
}

impl MonitorEvent {
    pub(crate) fn from_observer_with(
        event: ObserverEvent,
        mut monitor_value: impl FnMut(&ValueView) -> MonitorValue,
    ) -> Self {
        match event {
            ObserverEvent::NodeStateChanged(change) => MonitorEvent::NodeStateChanged {
                node: change.node.raw(),
                old: change.old.into(),
                new: change.new.into(),
                tick_seq: change.tick_seq,
            },
            ObserverEvent::TreeTickStarted { sequence } => {
                MonitorEvent::TreeTickStarted { sequence }
            }
            ObserverEvent::TreeTickFinished {
                sequence,
                root_state,
            } => MonitorEvent::TreeTickFinished {
                sequence,
                root_state: root_state.into(),
            },
            ObserverEvent::BlackboardChanged(change) => MonitorEvent::BlackboardChanged {
                key: change.key,
                change: match change.kind {
                    BlackboardChangeKind::Written(view) => MonitorBlackboardChange::Written {
                        value: monitor_value(&view),
                    },
                    BlackboardChangeKind::Removed => MonitorBlackboardChange::Removed,
                },
            },
            ObserverEvent::NodeError(error) => MonitorEvent::NodeError {
                node: error.node.raw(),
                message: error.message,
            },
        }
    }
}

impl From<ObserverEvent> for MonitorEvent {
    fn from(event: ObserverEvent) -> Self {
        Self::from_observer_with(event, MonitorValue::from_value_view)
    }
}

/// Generates the protocol's JSON Schema contract (capability list + client + server).
pub fn protocol_schema() -> Value {
    let client = schemars::schema_for!(ClientEnvelope).to_value();
    let server = schemars::schema_for!(ServerEnvelope).to_value();
    let mut capabilities: Vec<&str> = CAPABILITIES.to_vec();
    capabilities.push(MULTI_TREE_CAPABILITY);
    serde_json::json!({
        "protocol_version": PROTOCOL_VERSION,
        "capabilities": capabilities,
        "client": client,
        "server": server,
    })
}
