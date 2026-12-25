//! Observer integration point: synchronous `Observer` callbacks → mirrored state + broadcast channels;
//! also owns interactive control (pause/step gating, breakpoints, online blackboard edits, recording).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use playact2::{
    BlackboardChange, BlackboardChangeKind, BlackboardMut, BlackboardSnapshot, Clock, EventMeta,
    Hook, Key, NodeContext, NodeError, NodeId, NodeModel, NodeState, NodeStateChange, Observer,
    ObserverEvent, ResolvedPortValue, Status, SystemClock, Tree, TreeMetadataSnapshot,
    TreePortValuesSnapshot, TreeSnapshot, ValueView,
};
use tokio::sync::broadcast;

use crate::codec::{JsonValueCodec, MonitorValueCodec};
use crate::protocol::{
    BlackboardBreakpointHitInfo, BreakpointCondition, BreakpointHitInfo, BreakpointInfo,
    CommandResultInfo, ControlNotification, ControlStateInfo, MonitorBlackboardEntry,
    MonitorBlackboardSnapshot, MonitorEvent, MonitorNodeModel, MonitorNodeState,
    MonitorResolvedPort, MonitorTreeSnapshot, MonitorValue, PortValueBreakpointHitInfo,
    ScriptBreakpointHitInfo,
};
use crate::replay::{
    AuditRecording, AuditReplay, ControlAuditAction, ControlAuditRecord, PortValuesReplayState,
    RecordedMonitorEvent, RecordedPortValues,
};

const EVENT_BUFFER_CAPACITY: usize = 1024;
const CONTROL_BUFFER_CAPACITY: usize = 256;
const MAX_BREAKPOINTS: usize = 1024;
const MAX_PENDING_COMMANDS: usize = 1024;
const MAX_COMMAND_KEY_BYTES: usize = 1024;
const MAX_COMMAND_VALUE_BYTES: usize = 64 * 1024;
const MAX_TREE_REPLACEMENT_XML_BYTES: usize = 1024 * 1024;
const DEFAULT_RECORDING_LIMIT: usize = 100_000;
const DEFAULT_RECORDING_COMMAND_LIMIT: usize = 100_000;
const DEFAULT_RECORDING_BYTE_LIMIT: usize = 64 * 1024 * 1024;

type CodecMap = BTreeMap<String, Arc<dyn MonitorValueCodec>>;
type XmlProviderFn = Arc<dyn Fn() -> Result<String, String> + Send + Sync>;
pub type TreeRebuilder = Arc<dyn Fn(String) -> Result<Tree, String> + Send + Sync>;

#[derive(Default)]
struct MonitorState {
    tree: Option<MonitorTreeSnapshot>,
    blackboard: BTreeMap<String, ValueView>,
    metadata: Option<TreeMetadataSnapshot>,
    node_models: Vec<MonitorNodeModel>,
    port_values: BTreeMap<(u32, String), ResolvedPortValue>,
}

struct RecordingState {
    active: bool,
    records: Vec<RecordedMonitorEvent>,
    port_records: Vec<RecordedPortValues>,
    commands: Vec<ControlAuditRecord>,
    initial_tree: Option<MonitorTreeSnapshot>,
    initial_blackboard: Option<MonitorBlackboardSnapshot>,
    limit: Option<usize>,
    command_limit: Option<usize>,
    byte_limit: Option<usize>,
    bytes_used: usize,
    port_bytes_used: usize,
}

impl Default for RecordingState {
    fn default() -> Self {
        Self {
            active: false,
            records: Vec::new(),
            port_records: Vec::new(),
            commands: Vec::new(),
            initial_tree: None,
            initial_blackboard: None,
            limit: Some(DEFAULT_RECORDING_LIMIT),
            command_limit: Some(DEFAULT_RECORDING_COMMAND_LIMIT),
            byte_limit: Some(DEFAULT_RECORDING_BYTE_LIMIT),
            bytes_used: 0,
            port_bytes_used: 0,
        }
    }
}

impl RecordingState {
    fn push_port_values(
        &mut self,
        elapsed_us: u64,
        tick_seq: u64,
        values: Vec<MonitorResolvedPort>,
    ) {
        if !self.active || values.is_empty() {
            return;
        }
        if self
            .limit
            .is_some_and(|limit| self.port_records.len() >= limit)
        {
            return;
        }
        let record = RecordedPortValues {
            elapsed_us,
            tick_seq,
            values,
        };
        let record_len = if self.byte_limit.is_some() {
            serde_json::to_string(&record)
                .map(|encoded| encoded.len())
                .unwrap_or(usize::MAX)
        } else {
            0
        };
        if self
            .byte_limit
            .is_some_and(|limit| self.port_bytes_used.saturating_add(record_len) > limit)
        {
            return;
        }
        self.port_bytes_used = self.port_bytes_used.saturating_add(record_len);
        self.port_records.push(record);
    }

    fn push_command(&mut self, elapsed_us: u64, action: ControlAuditAction) {
        if !self.active {
            return;
        }
        if self
            .command_limit
            .is_some_and(|limit| self.commands.len() >= limit)
        {
            return;
        }
        let action_bytes = serde_json::to_string(&action)
            .map(|encoded| encoded.len())
            .unwrap_or(usize::MAX);
        if self
            .byte_limit
            .is_some_and(|limit| self.bytes_used.saturating_add(action_bytes) > limit)
        {
            return;
        }
        self.bytes_used = self.bytes_used.saturating_add(action_bytes);
        self.commands
            .push(ControlAuditRecord { elapsed_us, action });
    }
}

#[derive(Debug)]
struct BlackboardEditCommand {
    request_id: Option<String>,
    key: String,
    value: serde_json::Value,
    value_type: Option<String>,
}

#[derive(Debug)]
enum PendingCommand {
    Set(BlackboardEditCommand),
    Unset {
        request_id: Option<String>,
        key: String,
    },
    Clear {
        request_id: Option<String>,
    },
    Halt {
        request_id: Option<String>,
        node: Option<u32>,
    },
    ReplaceTree {
        request_id: Option<String>,
        xml: String,
        preserve_blackboard: bool,
    },
}

impl PendingCommand {
    fn audit_action(&self) -> ControlAuditAction {
        match self {
            PendingCommand::Set(command) => ControlAuditAction::SetBlackboard {
                request_id: command.request_id.clone(),
                key: command.key.clone(),
                value: command.value.clone(),
                value_type: command.value_type.clone(),
            },
            PendingCommand::Unset { request_id, key } => ControlAuditAction::UnsetBlackboard {
                request_id: request_id.clone(),
                key: key.clone(),
            },
            PendingCommand::Clear { request_id } => ControlAuditAction::ClearBlackboard {
                request_id: request_id.clone(),
            },
            PendingCommand::Halt { request_id, node } => ControlAuditAction::Halt {
                request_id: request_id.clone(),
                node: *node,
            },
            PendingCommand::ReplaceTree {
                request_id,
                xml,
                preserve_blackboard,
            } => ControlAuditAction::ReplaceTree {
                request_id: request_id.clone(),
                xml: xml.clone(),
                preserve_blackboard: *preserve_blackboard,
            },
        }
    }
}

fn payload_within_limits(
    key: Option<&str>,
    request_id: Option<&str>,
    value: Option<&serde_json::Value>,
) -> bool {
    if key.is_some_and(|key| key.len() > MAX_COMMAND_KEY_BYTES) {
        return false;
    }
    if request_id.is_some_and(|id| id.len() > MAX_COMMAND_KEY_BYTES) {
        return false;
    }
    if let Some(value) = value {
        match serde_json::to_string(value) {
            Ok(encoded) if encoded.len() <= MAX_COMMAND_VALUE_BYTES => {}
            _ => return false,
        }
    }
    true
}

fn condition_within_limits(condition: &BreakpointCondition) -> bool {
    match condition {
        BreakpointCondition::BlackboardChanged { key: Some(key) } => {
            key.len() <= MAX_COMMAND_KEY_BYTES
        }
        BreakpointCondition::PortValue {
            port,
            type_name,
            value,
            ..
        } => {
            port.len() <= MAX_COMMAND_KEY_BYTES
                && type_name
                    .as_ref()
                    .is_none_or(|name| name.len() <= MAX_COMMAND_KEY_BYTES)
                && value.as_ref().is_none_or(|value| {
                    serde_json::to_string(value)
                        .map(|encoded| encoded.len() <= MAX_COMMAND_VALUE_BYTES)
                        .unwrap_or(false)
                })
        }
        _ => true,
    }
}

#[derive(Default)]
struct ControlState {
    paused: bool,
    pending_steps: u32,
    breakpoints: Vec<BreakpointInfo>,
    pending_commands: VecDeque<PendingCommand>,
    shutdown: bool,
}

struct MonitorInner {
    state: Mutex<MonitorState>,
    events: broadcast::Sender<ObserverEvent>,
    event_records: broadcast::Sender<RecordedMonitorEvent>,
    control: Mutex<ControlState>,
    condvar: Condvar,
    control_events: broadcast::Sender<ControlNotification>,
    port_values: broadcast::Sender<TreePortValuesSnapshot>,
    recording: Mutex<RecordingState>,
    installed_node_hooks: Mutex<BTreeSet<u32>>,
    event_counter: AtomicU64,
    codecs: Mutex<CodecMap>,
    runtime_xml_provider: Mutex<Option<XmlProviderFn>>,
    tree_definition_provider: Mutex<Option<XmlProviderFn>>,
    tree_rebuilder: Mutex<Option<TreeRebuilder>>,
    clock: Arc<dyn Clock>,
    created_at: Instant,
    origin: Mutex<Option<Instant>>,
}

fn micros(duration: Duration) -> u64 {
    duration.as_micros().min(u64::MAX as u128) as u64
}

impl MonitorInner {
    fn audit(&self, action: ControlAuditAction) {
        let elapsed_us = self.elapsed_us_now();
        let mut recording = self.recording.lock().unwrap();
        recording.push_command(elapsed_us, action);
    }

    fn elapsed_us_now(&self) -> u64 {
        let base = self.origin.lock().unwrap().unwrap_or(self.created_at);
        micros(self.clock.now().saturating_duration_since(base))
    }

    fn meta_now(&self) -> EventMeta {
        let timestamp = self.clock.now();
        let base = self.origin.lock().unwrap().unwrap_or(self.created_at);
        EventMeta {
            timestamp,
            elapsed: timestamp.saturating_duration_since(base),
            tick_duration: None,
        }
    }

    fn set_tree_snapshot(&self, snapshot: TreeSnapshot) {
        self.state.lock().unwrap().tree = Some(snapshot.into());
        self.installed_node_hooks.lock().unwrap().clear();
    }

    fn set_tree_metadata(&self, metadata: TreeMetadataSnapshot) {
        self.state.lock().unwrap().metadata = Some(metadata);
    }

    fn set_blackboard_snapshot(&self, snapshot: BlackboardSnapshot) {
        let mut state = self.state.lock().unwrap();
        state.blackboard.clear();
        for (key, view) in snapshot.entries {
            state.blackboard.insert(key, view);
        }
    }

    fn clear_port_values(&self) {
        self.state.lock().unwrap().port_values.clear();
    }

    fn handle_port_values(&self, update: &TreePortValuesSnapshot) {
        if update.values.is_empty() {
            return;
        }
        {
            let mut state = self.state.lock().unwrap();
            for value in &update.values {
                state
                    .port_values
                    .insert((value.node.raw(), value.port.clone()), value.clone());
            }
        }
        let recording_active = self.recording.lock().unwrap().active;
        let has_port_breakpoints = self
            .control
            .lock()
            .unwrap()
            .breakpoints
            .iter()
            .any(|bp| matches!(bp.condition, BreakpointCondition::PortValue { .. }));
        let encoded = if recording_active || has_port_breakpoints {
            self.monitor_port_values(&update.values)
        } else {
            Vec::new()
        };
        if recording_active {
            let elapsed_us = self.elapsed_us_now();
            let mut recording = self.recording.lock().unwrap();
            if recording.active {
                recording.push_port_values(elapsed_us, update.tick_seq, encoded.clone());
            }
        }
        let hits: Vec<PortValueBreakpointHitInfo> = if has_port_breakpoints {
            let mut control = self.control.lock().unwrap();
            let mut hits = Vec::new();
            for breakpoint in &control.breakpoints {
                let BreakpointCondition::PortValue {
                    node,
                    port,
                    type_name,
                    value,
                } = &breakpoint.condition
                else {
                    continue;
                };
                let matched = encoded.iter().find(|resolved| {
                    node.is_none_or(|node| node == resolved.node)
                        && resolved.port == *port
                        && type_name
                            .as_ref()
                            .is_none_or(|name| name == &resolved.value.type_name)
                        && value
                            .as_ref()
                            .is_none_or(|expected| resolved.value.value.as_ref() == Some(expected))
                });
                if let Some(resolved) = matched {
                    hits.push(PortValueBreakpointHitInfo {
                        id: breakpoint.id.clone(),
                        node: resolved.node,
                        port: resolved.port.clone(),
                        tick_seq: resolved.tick_seq,
                        message: format!(
                            "port '{}' on node {} resolved in tick {}",
                            resolved.port, resolved.node, resolved.tick_seq
                        ),
                    });
                }
            }
            if !hits.is_empty() {
                control.paused = true;
            }
            hits
        } else {
            Vec::new()
        };
        let _ = self.port_values.send(update.clone());
        if !hits.is_empty() {
            for hit in hits {
                let _ = self
                    .control_events
                    .send(ControlNotification::PortValueBreakpointHit(hit));
            }
            let recording = self.recording.lock().unwrap().active;
            let control = self.control.lock().unwrap();
            let _ = self
                .control_events
                .send(ControlNotification::State(ControlStateInfo {
                    paused: control.paused,
                    pending_steps: control.pending_steps,
                    recording,
                    breakpoints: control.breakpoints.clone(),
                }));
        }
    }

    fn monitor_port_values(&self, values: &[ResolvedPortValue]) -> Vec<MonitorResolvedPort> {
        values
            .iter()
            .map(|value| MonitorResolvedPort::from_resolved(value, |view| self.monitor_value(view)))
            .collect()
    }

    fn handle_event(&self, event: ObserverEvent) {
        let meta = self.meta_now();
        self.handle_event_with_meta(event, meta);
    }

    fn handle_event_with_meta(&self, event: ObserverEvent, meta: EventMeta) {
        if let Some(origin) = meta.timestamp.checked_sub(meta.elapsed) {
            let mut guard = self.origin.lock().unwrap();
            if guard.is_none() {
                *guard = Some(origin);
            }
        }
        self.event_counter.fetch_add(1, Ordering::Relaxed);
        {
            let mut state = self.state.lock().unwrap();
            match &event {
                ObserverEvent::NodeStateChanged(change) => {
                    if let Some(tree) = &mut state.tree
                        && let Some(node) =
                            tree.nodes.iter_mut().find(|n| n.id == change.node.raw())
                    {
                        node.state = MonitorNodeState::from(change.new);
                    }
                }
                ObserverEvent::BlackboardChanged(change) => match &change.kind {
                    BlackboardChangeKind::Written(view) => {
                        state.blackboard.insert(change.key.clone(), view.clone());
                    }
                    BlackboardChangeKind::Removed => {
                        state.blackboard.remove(&change.key);
                    }
                },
                _ => {}
            }
        }
        {
            let converted = self.monitor_event(event.clone());
            let record = RecordedMonitorEvent {
                elapsed_us: micros(meta.elapsed),
                tick_duration_us: meta.tick_duration.map(micros),
                event: converted,
            };
            {
                let mut recording = self.recording.lock().unwrap();
                if recording.active
                    && recording
                        .limit
                        .is_none_or(|limit| recording.records.len() < limit)
                {
                    let record_len = if recording.byte_limit.is_some() {
                        serde_json::to_string(&record)
                            .map(|encoded| encoded.len())
                            .unwrap_or(usize::MAX)
                    } else {
                        0
                    };
                    if recording.byte_limit.is_none_or(|limit| {
                        recording.bytes_used.saturating_add(record_len) <= limit
                    }) {
                        recording.bytes_used = recording.bytes_used.saturating_add(record_len);
                        recording.records.push(record.clone());
                    }
                }
            }
            let _ = self.event_records.send(record);
        }

        enum PendingHit {
            Node(BreakpointHitInfo),
            Blackboard(BlackboardBreakpointHitInfo),
        }
        let hits: Vec<PendingHit> = {
            let mut control = self.control.lock().unwrap();
            let mut hits = Vec::new();
            for breakpoint in &control.breakpoints {
                enum Matched {
                    Node(u32, String),
                    Blackboard(String, String),
                }
                let matched = match (&breakpoint.condition, &event) {
                    (
                        BreakpointCondition::NodeState { node, state },
                        ObserverEvent::NodeStateChanged(change),
                    ) if change.node.raw() == *node
                        && MonitorNodeState::from(change.new) == *state =>
                    {
                        Some(Matched::Node(
                            change.node.raw(),
                            format!("node {node} entered state {state:?}"),
                        ))
                    }
                    (
                        BreakpointCondition::NodeError { node: None },
                        ObserverEvent::NodeError(err),
                    ) => Some(Matched::Node(
                        err.node.raw(),
                        format!("node error: {}", err.message),
                    )),
                    (
                        BreakpointCondition::NodeError { node: Some(target) },
                        ObserverEvent::NodeError(err),
                    ) if err.node.raw() == *target => Some(Matched::Node(
                        err.node.raw(),
                        format!("node error: {}", err.message),
                    )),
                    (
                        BreakpointCondition::BlackboardChanged { key: None },
                        ObserverEvent::BlackboardChanged(change),
                    ) => Some(Matched::Blackboard(
                        change.key.clone(),
                        format!("blackboard key '{}' changed", change.key),
                    )),
                    (
                        BreakpointCondition::BlackboardChanged { key: Some(target) },
                        ObserverEvent::BlackboardChanged(change),
                    ) if change.key == *target => Some(Matched::Blackboard(
                        change.key.clone(),
                        format!("blackboard key '{}' changed", change.key),
                    )),
                    _ => None,
                };
                match matched {
                    Some(Matched::Node(node, message)) => {
                        hits.push(PendingHit::Node(BreakpointHitInfo {
                            id: breakpoint.id.clone(),
                            node,
                            message,
                        }))
                    }
                    Some(Matched::Blackboard(key, message)) => {
                        hits.push(PendingHit::Blackboard(BlackboardBreakpointHitInfo {
                            id: breakpoint.id.clone(),
                            key,
                            message,
                        }));
                    }
                    None => {}
                }
            }
            if !hits.is_empty() {
                control.paused = true;
            }
            hits
        };

        let _ = self.events.send(event);

        if !hits.is_empty() {
            for hit in hits {
                let notification = match hit {
                    PendingHit::Node(hit) => ControlNotification::BreakpointHit(hit),
                    PendingHit::Blackboard(hit) => {
                        ControlNotification::BlackboardBreakpointHit(hit)
                    }
                };
                let _ = self.control_events.send(notification);
            }
            // Broadcast the control-state change caused by pausing (without nested lock guards).
            let recording = self.recording.lock().unwrap().active;
            let control = self.control.lock().unwrap();
            let _ = self
                .control_events
                .send(ControlNotification::State(ControlStateInfo {
                    paused: control.paused,
                    pending_steps: control.pending_steps,
                    recording,
                    breakpoints: control.breakpoints.clone(),
                }));
        }
    }

    fn control_state(&self) -> ControlStateInfo {
        let recording = self.recording.lock().unwrap().active;
        let control = self.control.lock().unwrap();
        ControlStateInfo {
            paused: control.paused,
            pending_steps: control.pending_steps,
            recording,
            breakpoints: control.breakpoints.clone(),
        }
    }

    fn sync_tree_states(&self, tree: &Tree) {
        let snapshot = tree.tree_snapshot();
        let states: HashMap<u32, MonitorNodeState> = snapshot
            .nodes
            .into_iter()
            .map(|node| (node.id.raw(), node.state.into()))
            .collect();
        let mut state = self.state.lock().unwrap();
        let Some(monitor_tree) = &mut state.tree else {
            return;
        };
        for monitor_node in &mut monitor_tree.nodes {
            if let Some(new_state) = states.get(&monitor_node.id) {
                monitor_node.state = *new_state;
            }
        }
    }

    fn codec_map(&self) -> CodecMap {
        self.codecs.lock().unwrap().clone()
    }

    fn encode_value(&self, view: &ValueView) -> Option<serde_json::Value> {
        let codecs = self.codec_map();
        if let Some(codec) = codecs.get(view.type_name())
            && let Some(value) = codec.encode(view)
        {
            return Some(value);
        }
        codecs.values().find_map(|codec| codec.encode(view))
    }

    fn monitor_value(&self, view: &ValueView) -> MonitorValue {
        if let Some(value) = self.encode_value(view) {
            return MonitorValue {
                type_name: view.type_name().to_string(),
                value: Some(value),
            };
        }
        MonitorValue::from_value_view(view)
    }

    fn monitor_event(&self, event: ObserverEvent) -> MonitorEvent {
        MonitorEvent::from_observer_with(event, |view| self.monitor_value(view))
    }

    fn broadcast_control_state(&self) {
        let state = self.control_state();
        let _ = self.control_events.send(ControlNotification::State(state));
    }

    fn handle_script_breakpoint(&self, node: u32, line: usize, column: Option<usize>) {
        let hits: Vec<ScriptBreakpointHitInfo> = {
            let mut control = self.control.lock().unwrap();
            if control.shutdown {
                return;
            }
            let hits: Vec<ScriptBreakpointHitInfo> = control
                .breakpoints
                .iter()
                .filter_map(|breakpoint| match &breakpoint.condition {
                    BreakpointCondition::ScriptLine {
                        node: target_node,
                        line: target_line,
                        column: target_column,
                    } if target_node.is_none_or(|target| target == node)
                        && *target_line as usize == line
                        && target_column
                            .is_none_or(|target| Some(target as usize) == column) =>
                    {
                        Some(ScriptBreakpointHitInfo {
                            id: breakpoint.id.clone(),
                            node,
                            line: line as u32,
                            column: column.map(|column| column as u32),
                            message: format!("script node {node} line {line}"),
                        })
                    }
                    _ => None,
                })
                .collect();
            if hits.is_empty() {
                return;
            }
            control.paused = true;
            hits
        };
        for hit in hits {
            let _ = self
                .control_events
                .send(ControlNotification::ScriptBreakpointHit(hit));
        }
        self.broadcast_control_state();
        self.wait_for_script_permit();
    }

    fn wait_for_script_permit(&self) {
        let mut stepped = false;
        {
            let mut control = self.control.lock().unwrap();
            loop {
                if control.shutdown {
                    return;
                }
                if control.pending_steps > 0 {
                    control.pending_steps -= 1;
                    stepped = true;
                    break;
                }
                if !control.paused {
                    break;
                }
                control = self.condvar.wait(control).unwrap();
            }
        }
        if stepped {
            self.broadcast_control_state();
        }
    }
}

/// Monitor integration point (cloneable); provides an `Observer` for `TreeBuilder::with_observer`.
#[derive(Clone)]
pub struct Monitor {
    inner: Arc<MonitorInner>,
}

impl Monitor {
    pub fn new() -> Self {
        Self::with_clock(Arc::new(SystemClock::new()))
    }

    /// Creates a monitor with the given clock (used for command audit timestamps and deterministic tests).
    pub fn with_clock(clock: Arc<dyn Clock>) -> Self {
        Self::with_clock_and_capacities(clock, EVENT_BUFFER_CAPACITY, CONTROL_BUFFER_CAPACITY)
    }

    /// Creates a monitor with custom broadcast buffer capacities (event stream and event/control notifications; capacities are at least 1, defaults 1024/256).
    /// Slow clients that exceed the capacity receive `Lagged`/`events_lagged`/`control_lagged`.
    pub fn with_buffer_capacities(event_capacity: usize, control_capacity: usize) -> Self {
        Self::with_clock_and_capacities(
            Arc::new(SystemClock::new()),
            event_capacity,
            control_capacity,
        )
    }

    fn with_clock_and_capacities(
        clock: Arc<dyn Clock>,
        event_capacity: usize,
        control_capacity: usize,
    ) -> Self {
        let (events, _) = broadcast::channel(event_capacity.max(1));
        let (event_records, _) = broadcast::channel(event_capacity.max(1));
        let (control_events, _) = broadcast::channel(control_capacity.max(1));
        let (port_values, _) = broadcast::channel(event_capacity.max(1));
        let created_at = clock.now();
        Self {
            inner: Arc::new(MonitorInner {
                state: Mutex::new(MonitorState::default()),
                events,
                event_records,
                control: Mutex::new(ControlState::default()),
                condvar: Condvar::new(),
                control_events,
                port_values,
                recording: Mutex::new(RecordingState::default()),
                installed_node_hooks: Mutex::new(BTreeSet::new()),
                event_counter: AtomicU64::new(0),
                codecs: Mutex::new(BTreeMap::new()),
                runtime_xml_provider: Mutex::new(None),
                tree_definition_provider: Mutex::new(None),
                tree_rebuilder: Mutex::new(None),
                clock,
                created_at,
                origin: Mutex::new(None),
            }),
        }
    }

    fn audit(&self, action: ControlAuditAction) {
        self.inner.audit(action);
    }

    /// Registers a monitor JSON codec for custom blackboard values; registering the same `type_name` again overwrites it.
    pub fn register_value_codec<C>(&self, codec: C)
    where
        C: MonitorValueCodec + 'static,
    {
        let mut codecs = self.inner.codecs.lock().unwrap();
        codecs.insert(codec.type_name().to_string(), Arc::new(codec));
    }

    /// Registers a serde JSON-based codec for type `T` (`value_type` is `std::any::type_name::<T>()`).
    pub fn register_json_value_codec<T>(&self)
    where
        T: Clone + Send + Sync + 'static + serde::Serialize + serde::de::DeserializeOwned,
    {
        self.register_value_codec(JsonValueCodec::<T>::new());
    }

    /// Encodes a blackboard value into its wire representation using registered codecs.
    pub fn monitor_value(&self, view: &ValueView) -> MonitorValue {
        self.inner.monitor_value(view)
    }

    /// Converts an observer event into a wire event using registered codecs.
    pub fn monitor_event(&self, event: ObserverEvent) -> MonitorEvent {
        self.inner.monitor_event(event)
    }

    /// Creates a synchronous observer (implements `Observer`) for `TreeBuilder::with_observer`.
    pub fn observer(&self) -> MonitorObserver {
        MonitorObserver {
            inner: Arc::clone(&self.inner),
        }
    }

    /// Subscribes to the raw observer event broadcast (the server subscribes via this method).
    pub fn subscribe(&self) -> broadcast::Receiver<ObserverEvent> {
        self.inner.events.subscribe()
    }

    /// Subscribes to the broadcast of recorded events with timestamps and tick durations.
    pub fn subscribe_records(&self) -> broadcast::Receiver<RecordedMonitorEvent> {
        self.inner.event_records.subscribe()
    }

    /// Subscribes to control-plane notifications (control state changes, breakpoint hits, blackboard edit results).
    pub fn subscribe_control(&self) -> broadcast::Receiver<ControlNotification> {
        self.inner.control_events.subscribe()
    }

    /// Subscribes to resolved port value updates. Port capture stays enabled while a
    /// [`MonitorObserver`] is attached (even with no subscribers), so a client that connects
    /// later can immediately read the latest values via [`Monitor::resolved_ports_snapshot`].
    pub fn subscribe_port_values(&self) -> broadcast::Receiver<TreePortValuesSnapshot> {
        self.inner.port_values.subscribe()
    }

    /// Publishes the initial tree structure snapshot (call after building the tree and before starting the server).
    /// The attached `MonitorObserver` also publishes snapshots automatically via `Observer::on_tree_snapshot`.
    pub fn set_tree_snapshot(&self, snapshot: TreeSnapshot) {
        self.inner.set_tree_snapshot(snapshot);
    }

    /// Publishes the initial blackboard snapshot.
    pub fn set_blackboard_snapshot(&self, snapshot: BlackboardSnapshot) {
        self.inner.set_blackboard_snapshot(snapshot);
    }

    /// Publishes static tree structure metadata (the attached `MonitorObserver` also publishes it
    /// automatically via `Observer::on_tree_structure`).
    pub fn set_tree_metadata(&self, metadata: TreeMetadataSnapshot) {
        self.inner.set_tree_metadata(metadata);
    }

    /// Current static tree structure metadata (if published).
    pub fn tree_metadata_snapshot(&self) -> Option<TreeMetadataSnapshot> {
        self.inner.state.lock().unwrap().metadata.clone()
    }

    /// Publishes node models (manifests/port declarations), typically from `Factory::node_models()`.
    pub fn set_node_models(&self, models: Vec<NodeModel>) {
        let mut wire: Vec<MonitorNodeModel> = models.into_iter().map(Into::into).collect();
        wire.sort_by(|a, b| a.id.cmp(&b.id));
        self.inner.state.lock().unwrap().node_models = wire;
    }

    /// Current wire node models sorted by model ID.
    pub fn node_models(&self) -> Vec<MonitorNodeModel> {
        self.inner.state.lock().unwrap().node_models.clone()
    }

    /// Registers a provider for the live runtime XML (for example a clone of
    /// `playact2_runtime_xml::RuntimeXmlObserver` whose `render_xml()` is wrapped in the closure).
    pub fn set_runtime_xml_provider<F>(&self, provider: F)
    where
        F: Fn() -> Result<String, String> + Send + Sync + 'static,
    {
        *self.inner.runtime_xml_provider.lock().unwrap() = Some(Arc::new(provider));
    }

    /// Registers a provider for the loadable tree definition XML.
    pub fn set_tree_definition_provider<F>(&self, provider: F)
    where
        F: Fn() -> Result<String, String> + Send + Sync + 'static,
    {
        *self.inner.tree_definition_provider.lock().unwrap() = Some(Arc::new(provider));
    }

    /// Renders the live runtime XML via the registered provider.
    /// Returns `Ok(None)` when no provider is configured, or `Err(message)` when the provider fails.
    pub fn runtime_xml(&self) -> Result<Option<String>, String> {
        let provider = self.inner.runtime_xml_provider.lock().unwrap().clone();
        match provider {
            Some(provider) => provider().map(Some),
            None => Ok(None),
        }
    }

    /// Renders the tree definition XML via the registered provider.
    /// Returns `Ok(None)` when no provider is configured, or `Err(message)` when the provider fails.
    pub fn tree_definition_xml(&self) -> Result<Option<String>, String> {
        let provider = self
            .inner
            .tree_definition_provider
            .lock()
            .unwrap()
            .clone();
        match provider {
            Some(provider) => provider().map(Some),
            None => Ok(None),
        }
    }

    /// Registers the callback used to rebuild a `Tree` from definition XML during online tree replacement.
    /// The monitor automatically attaches its observer to the returned tree.
    pub fn set_tree_rebuilder<F>(&self, rebuilder: F)
    where
        F: Fn(String) -> Result<Tree, String> + Send + Sync + 'static,
    {
        *self.inner.tree_rebuilder.lock().unwrap() = Some(Arc::new(rebuilder));
    }

    /// Queues an atomic whole-tree replacement from definition XML; applied at the host tick boundary
    /// (`before_tick` / `apply_pending_commands`). Returns `false` if the queue is full or XML exceeds limits.
    pub fn queue_replace_tree(
        &self,
        request_id: Option<String>,
        xml: impl Into<String>,
        preserve_blackboard: bool,
    ) -> bool {
        let xml = xml.into();
        if !payload_within_limits(Some("tree"), request_id.as_deref(), None)
            || xml.len() > MAX_TREE_REPLACEMENT_XML_BYTES
        {
            return false;
        }
        let mut control = self.inner.control.lock().unwrap();
        if control.pending_commands.len() >= MAX_PENDING_COMMANDS {
            return false;
        }
        control
            .pending_commands
            .push_back(PendingCommand::ReplaceTree {
                request_id,
                xml,
                preserve_blackboard,
            });
        drop(control);
        self.inner.condvar.notify_all();
        true
    }

    /// Encodes resolved port values into their wire representation using registered codecs.
    pub fn monitor_port_values(&self, values: &[ResolvedPortValue]) -> Vec<MonitorResolvedPort> {
        self.inner.monitor_port_values(values)
    }

    /// Current full resolved port value mirror encoded for the wire.
    pub fn resolved_ports_snapshot(&self) -> Vec<MonitorResolvedPort> {
        let values: Vec<ResolvedPortValue> = {
            let state = self.inner.state.lock().unwrap();
            state.port_values.values().cloned().collect()
        };
        self.inner.monitor_port_values(&values)
    }

    /// Current tree snapshot (maintained from the initial snapshot + `NodeStateChanged` events).
    pub fn tree_snapshot(&self) -> Option<MonitorTreeSnapshot> {
        self.inner.state.lock().unwrap().tree.clone()
    }

    /// Current read-only blackboard snapshot (maintained from the initial snapshot + `BlackboardChanged` events).
    pub fn blackboard_snapshot(&self) -> MonitorBlackboardSnapshot {
        let entries: Vec<(String, ValueView)> = {
            let state = self.inner.state.lock().unwrap();
            state
                .blackboard
                .iter()
                .map(|(key, view)| (key.clone(), view.clone()))
                .collect()
        };
        let entries = entries
            .into_iter()
            .map(|(key, view)| MonitorBlackboardEntry {
                key,
                value: self.inner.monitor_value(&view),
            })
            .collect();
        MonitorBlackboardSnapshot { entries }
    }

    // ----- Interactive control -----

    /// Requests pause: the next host call to `before_tick` blocks (does not interrupt an in-progress tick).
    pub fn pause(&self) {
        {
            let mut control = self.inner.control.lock().unwrap();
            control.paused = true;
        }
        self.inner.broadcast_control_state();
        self.audit(ControlAuditAction::Pause);
    }

    /// Resumes execution and clears unconsumed step permits.
    pub fn resume(&self) {
        {
            let mut control = self.inner.control.lock().unwrap();
            control.paused = false;
            control.pending_steps = 0;
        }
        self.inner.broadcast_control_state();
        self.inner.condvar.notify_all();
        self.audit(ControlAuditAction::Resume);
    }

    /// Step: allows the host to execute one more tick (pauses first if not already paused).
    pub fn step(&self) {
        {
            let mut control = self.inner.control.lock().unwrap();
            if control.paused {
                control.pending_steps = control.pending_steps.saturating_add(1);
            } else {
                control.paused = true;
                control.pending_steps = 1;
            }
        }
        self.inner.broadcast_control_state();
        self.inner.condvar.notify_all();
        self.audit(ControlAuditAction::Step);
    }

    /// Adds or updates a breakpoint (same id overwrites the condition); rejects and returns `false` when the limit is reached.
    pub fn add_breakpoint(&self, id: impl Into<String>, condition: BreakpointCondition) -> bool {
        let id = id.into();
        if id.len() > MAX_COMMAND_KEY_BYTES || !condition_within_limits(&condition) {
            return false;
        }
        let audit_id = id.clone();
        let audit_condition = condition.clone();
        {
            let mut control = self.inner.control.lock().unwrap();
            if let Some(existing) = control.breakpoints.iter_mut().find(|bp| bp.id == id) {
                existing.condition = condition;
            } else {
                if control.breakpoints.len() >= MAX_BREAKPOINTS {
                    return false;
                }
                control.breakpoints.push(BreakpointInfo { id, condition });
            }
        }
        self.inner.broadcast_control_state();
        self.audit(ControlAuditAction::AddBreakpoint {
            id: audit_id,
            condition: audit_condition,
        });
        true
    }

    /// Removes a breakpoint; returns whether it existed and was removed.
    pub fn remove_breakpoint(&self, id: &str) -> bool {
        let removed = {
            let mut control = self.inner.control.lock().unwrap();
            let before = control.breakpoints.len();
            control.breakpoints.retain(|bp| bp.id != id);
            before != control.breakpoints.len()
        };
        if removed {
            self.inner.broadcast_control_state();
        }
        self.audit(ControlAuditAction::RemoveBreakpoint {
            id: id.to_string(),
            removed,
        });
        removed
    }

    /// Current control-state snapshot.
    pub fn control_state(&self) -> ControlStateInfo {
        self.inner.control_state()
    }

    /// Queues an online blackboard edit (applied by the host's next `before_tick`/`apply_pending_commands`);
    /// rejects and returns `false` if the queue is full or the key/value exceeds limits.
    pub fn queue_blackboard_edit(
        &self,
        request_id: Option<String>,
        key: impl Into<String>,
        value: serde_json::Value,
        value_type: Option<String>,
    ) -> bool {
        let key = key.into();
        if !payload_within_limits(Some(&key), request_id.as_deref(), Some(&value))
            || value_type
                .as_deref()
                .is_some_and(|value_type| value_type.len() > MAX_COMMAND_KEY_BYTES)
        {
            return false;
        }
        let mut control = self.inner.control.lock().unwrap();
        if control.pending_commands.len() >= MAX_PENDING_COMMANDS {
            return false;
        }
        control
            .pending_commands
            .push_back(PendingCommand::Set(BlackboardEditCommand {
                request_id,
                key,
                value,
                value_type,
            }));
        drop(control);
        self.inner.condvar.notify_all();
        true
    }

    /// Queues an online blackboard removal (applied by the host's next `before_tick`/`apply_pending_commands` or a node hook wait loop);
    /// rejects and returns `false` if the queue is full or the key exceeds limits.
    pub fn queue_blackboard_unset(
        &self,
        request_id: Option<String>,
        key: impl Into<String>,
    ) -> bool {
        let key = key.into();
        if !payload_within_limits(Some(&key), request_id.as_deref(), None) {
            return false;
        }
        let mut control = self.inner.control.lock().unwrap();
        if control.pending_commands.len() >= MAX_PENDING_COMMANDS {
            return false;
        }
        control
            .pending_commands
            .push_back(PendingCommand::Unset { request_id, key });
        drop(control);
        self.inner.condvar.notify_all();
        true
    }

    /// Queues an online blackboard clear (same application timing; result key is fixed to `"*"`); returns `false` if the queue is full.
    pub fn queue_blackboard_clear(&self, request_id: Option<String>) -> bool {
        if !payload_within_limits(None, request_id.as_deref(), None) {
            return false;
        }
        let mut control = self.inner.control.lock().unwrap();
        if control.pending_commands.len() >= MAX_PENDING_COMMANDS {
            return false;
        }
        control
            .pending_commands
            .push_back(PendingCommand::Clear { request_id });
        drop(control);
        self.inner.condvar.notify_all();
        true
    }

    /// Queues an online halt (applied at the host tick boundary; when `node` is `None`, halts the whole tree with result key `"*"`,
    /// otherwise the result key is the node number); returns `false` if the queue is full.
    pub fn queue_halt(&self, request_id: Option<String>, node: Option<u32>) -> bool {
        if !payload_within_limits(None, request_id.as_deref(), None) {
            return false;
        }
        let mut control = self.inner.control.lock().unwrap();
        if control.pending_commands.len() >= MAX_PENDING_COMMANDS {
            return false;
        }
        control
            .pending_commands
            .push_back(PendingCommand::Halt { request_id, node });
        drop(control);
        self.inner.condvar.notify_all();
        true
    }

    /// Entry point for the host tick loop: applies pending blackboard edits and blocks while paused or waiting for a step.
    /// Returning `false` means shutdown was requested (`request_shutdown`), and the host should exit the loop.
    pub fn before_tick(&self, tree: &mut Tree) -> bool {
        loop {
            if self.inner.control.lock().unwrap().shutdown {
                return false;
            }
            self.apply_pending_commands(tree);
            let mut stepped = false;
            let permit = {
                let mut control = self.inner.control.lock().unwrap();
                loop {
                    if control.shutdown {
                        return false;
                    }
                    if !control.paused {
                        break true;
                    }
                    if control.pending_steps > 0 {
                        control.pending_steps -= 1;
                        stepped = true;
                        break true;
                    }
                    if !control.pending_commands.is_empty() {
                        break false;
                    }
                    control = self.inner.condvar.wait(control).unwrap();
                }
            };
            if permit {
                if stepped {
                    self.inner.broadcast_control_state();
                }
                self.sync_node_hooks(tree);
                return true;
            }
        }
    }

    /// Sets the shutdown flag: wakes any blocked host loop so it exits.
    pub fn request_shutdown(&self) {
        {
            let mut control = self.inner.control.lock().unwrap();
            control.shutdown = true;
        }
        self.inner.condvar.notify_all();
    }

    /// Applies queued online blackboard edits; the result of each edit is broadcast as a control-plane notification.
    pub fn apply_pending_commands(&self, tree: &mut Tree) {
        let commands: Vec<PendingCommand> = {
            let mut control = self.inner.control.lock().unwrap();
            control.pending_commands.drain(..).collect()
        };
        let codecs = self.inner.codec_map();
        for command in commands {
            let action = command.audit_action();
            let before = self.inner.event_counter.load(Ordering::Relaxed);
            let (request_id, key, result) = if let PendingCommand::Halt { .. } = &command {
                let before_states: Vec<(u32, NodeState)> = tree
                    .tree_snapshot()
                    .nodes
                    .into_iter()
                    .map(|node| (node.id.raw(), node.state))
                    .collect();
                let (request_id, key, result) = execute_halt_on_tree(tree, &command);
                if self.inner.event_counter.load(Ordering::Relaxed) == before {
                    self.inner.sync_tree_states(tree);
                    let after = tree.tree_snapshot();
                    let tick_seq = tree.tick_seq();
                    for (id, old) in before_states {
                        if let Some(node) = after.nodes.iter().find(|node| node.id.raw() == id)
                            && node.state != old
                        {
                            self.inner.handle_event(ObserverEvent::NodeStateChanged(
                                NodeStateChange {
                                    node: NodeId::new(id),
                                    old,
                                    new: node.state,
                                    tick_seq,
                                },
                            ));
                        }
                    }
                }
                (request_id, key, result)
            } else if let PendingCommand::ReplaceTree {
                request_id,
                xml,
                preserve_blackboard,
            } = &command
            {
                let key = "tree".to_string();
                let result = match self.inner.tree_rebuilder.lock().unwrap().clone() {
                    None => Err("no tree rebuilder is configured".to_string()),
                    Some(rebuilder) => match rebuilder(xml.clone()) {
                        Ok(mut new_tree) => {
                            if *preserve_blackboard {
                                let backup = tree.blackboard_backup();
                                new_tree.restore_blackboard(&backup);
                            }
                            new_tree.add_observer(Box::new(self.observer()));
                            *tree = new_tree;
                            self.inner.set_tree_snapshot(tree.tree_snapshot());
                            self.inner.set_tree_metadata(tree.tree_metadata_snapshot());
                            self.inner.set_blackboard_snapshot(tree.blackboard_snapshot());
                            self.inner.clear_port_values();
                            Ok(())
                        }
                        Err(message) => Err(message),
                    },
                };
                (request_id.clone(), key, result)
            } else {
                let (request_id, key, result) =
                    execute_pending_command_on_tree(tree, &command, &codecs);
                let result = result.map(|events| {
                    if self.inner.event_counter.load(Ordering::Relaxed) == before {
                        for event in events {
                            self.inner.handle_event(event);
                        }
                    }
                });
                (request_id, key, result)
            };
            match result {
                Ok(()) => {
                    self.inner.audit(action);
                    let _ = self
                        .inner
                        .control_events
                        .send(ControlNotification::CommandResult(CommandResultInfo {
                            request_id,
                            key,
                            ok: true,
                            error: None,
                        }));
                }
                Err(message) => {
                    let _ = self
                        .inner
                        .control_events
                        .send(ControlNotification::CommandResult(CommandResultInfo {
                            request_id,
                            key,
                            ok: false,
                            error: Some(message),
                        }));
                }
            }
        }
    }

    // ----- Recording -----

    /// Sets the recorded-event limit (`None` means unlimited); once reached, subsequent events are not appended until the next
    /// `start_recording` clears the buffer. Already recorded events are not truncated.
    pub fn set_recording_limit(&self, limit: Option<usize>) {
        self.inner.recording.lock().unwrap().limit = limit;
    }

    /// Sets the recorded command-audit entry limit (`None` means unlimited).
    pub fn set_recording_command_limit(&self, limit: Option<usize>) {
        self.inner.recording.lock().unwrap().command_limit = limit;
    }

    /// Sets the total byte budget for recorded events and command audits (`None` means unlimited; default 64 MiB).
    pub fn set_recording_byte_limit(&self, limit: Option<usize>) {
        self.inner.recording.lock().unwrap().byte_limit = limit;
    }

    /// Starts recording (clears old buffers and captures current tree/blackboard snapshots), recording subsequent observer events and control command audits.
    pub fn start_recording(&self) {
        let (initial_tree, entries) = {
            let state = self.inner.state.lock().unwrap();
            let entries: Vec<(String, ValueView)> = state
                .blackboard
                .iter()
                .map(|(key, view)| (key.clone(), view.clone()))
                .collect();
            (state.tree.clone(), entries)
        };
        let initial_blackboard = Some(MonitorBlackboardSnapshot {
            entries: entries
                .into_iter()
                .map(|(key, view)| MonitorBlackboardEntry {
                    key,
                    value: self.inner.monitor_value(&view),
                })
                .collect(),
        });
        let mut recording = self.inner.recording.lock().unwrap();
        recording.records.clear();
        recording.port_records.clear();
        recording.commands.clear();
        recording.bytes_used = 0;
        recording.port_bytes_used = 0;
        recording.initial_tree = initial_tree;
        recording.initial_blackboard = initial_blackboard;
        recording.active = true;
        drop(recording);
        self.inner.broadcast_control_state();
    }

    /// Stops recording (keeps recorded content).
    pub fn stop_recording(&self) {
        let elapsed_us = self.inner.elapsed_us_now();
        {
            let mut recording = self.inner.recording.lock().unwrap();
            if recording.active {
                recording.push_command(elapsed_us, ControlAuditAction::StopRecording);
                recording.active = false;
            }
        }
        self.inner.broadcast_control_state();
    }

    /// Currently recorded events (protocol wire format).
    pub fn recorded_events(&self) -> Vec<MonitorEvent> {
        self.inner
            .recording
            .lock()
            .unwrap()
            .records
            .iter()
            .map(|record| record.event.clone())
            .collect()
    }

    /// Currently recorded resolved port value updates (wire format).
    pub fn recorded_port_values(&self) -> Vec<RecordedPortValues> {
        self.inner.recording.lock().unwrap().port_records.clone()
    }

    /// Replays recorded port value updates into an accumulated state view.
    pub fn replay_port_values(&self) -> PortValuesReplayState {
        PortValuesReplayState::from_records(&self.recorded_port_values())
    }

    /// Recorded event records with timestamps and tick durations.
    pub fn recorded_records(&self) -> Vec<RecordedMonitorEvent> {
        self.inner.recording.lock().unwrap().records.clone()
    }

    /// Control command audit records captured during recording.
    pub fn recorded_commands(&self) -> Vec<ControlAuditRecord> {
        self.inner.recording.lock().unwrap().commands.clone()
    }

    /// Current full audit recording document (initial snapshots + timestamped events + control command audits).
    pub fn audit_recording(&self) -> AuditRecording {
        let recording = self.inner.recording.lock().unwrap();
        AuditRecording {
            initial_tree: recording.initial_tree.clone(),
            initial_blackboard: recording.initial_blackboard.clone(),
            events: recording.records.clone(),
            commands: recording.commands.clone(),
        }
    }

    /// Creates an offline replay session from the current audit recording document.
    pub fn replay_audit_recording(&self) -> AuditReplay {
        AuditReplay::new(self.audit_recording())
    }

    /// Creates an offline replay session from currently recorded events.
    pub fn replay_recording(&self) -> crate::replay::Replay {
        crate::replay::Replay::new(self.recorded_events())
    }

    /// Installs runtime hooks for node-hook breakpoint targets in the current breakpoint list (installed once per node).
    fn sync_node_hooks(&self, tree: &mut Tree) {
        let targets: BTreeSet<u32> = {
            let control = self.inner.control.lock().unwrap();
            let installed = self.inner.installed_node_hooks.lock().unwrap();
            control
                .breakpoints
                .iter()
                .filter_map(|bp| match bp.condition {
                    BreakpointCondition::NodeBeforeTick { node }
                    | BreakpointCondition::NodeAfterTick { node }
                        if !installed.contains(&node) =>
                    {
                        Some(node)
                    }
                    _ => None,
                })
                .collect()
        };
        for node in targets {
            let hook = Box::new(NodePauseHook {
                inner: Arc::clone(&self.inner),
                node,
            });
            if tree.add_hook(NodeId::new(node), hook).is_ok() {
                self.inner.installed_node_hooks.lock().unwrap().insert(node);
            }
        }
    }
}

/// Pause hook before/after a node tick: on a breakpoint hit, sets paused and blocks until resume or step.
struct NodePauseHook {
    inner: Arc<MonitorInner>,
    node: u32,
}

impl NodePauseHook {
    fn pause_if_matches(
        &self,
        ctx: &mut dyn NodeContext,
        matcher: impl Fn(&BreakpointCondition, u32) -> bool,
        label: &str,
    ) {
        let node = self.node;
        let hits: Vec<BreakpointHitInfo> = {
            let mut control = self.inner.control.lock().unwrap();
            if control.shutdown {
                return;
            }
            let hits: Vec<BreakpointHitInfo> = control
                .breakpoints
                .iter()
                .filter(|bp| matcher(&bp.condition, node))
                .map(|bp| BreakpointHitInfo {
                    id: bp.id.clone(),
                    node,
                    message: format!("node {node} {label}"),
                })
                .collect();
            if hits.is_empty() {
                return;
            }
            control.paused = true;
            hits
        };
        for hit in hits {
            let _ = self
                .inner
                .control_events
                .send(ControlNotification::BreakpointHit(hit));
        }
        self.inner.broadcast_control_state();
        self.inner.wait_for_node_permit(ctx);
    }
}

impl Hook for NodePauseHook {
    fn before_tick(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.pause_if_matches(
            ctx,
            |condition, node| {
                matches!(
                    condition,
                    BreakpointCondition::NodeBeforeTick { node: target } if *target == node
                )
            },
            "before tick",
        );
        Ok(())
    }

    fn after_tick(&mut self, ctx: &mut dyn NodeContext, _status: Status) -> Result<(), NodeError> {
        self.pause_if_matches(
            ctx,
            |condition, node| {
                matches!(
                    condition,
                    BreakpointCondition::NodeAfterTick { node: target } if *target == node
                )
            },
            "after tick",
        );
        Ok(())
    }
}

impl MonitorInner {
    fn apply_command_in_context(&self, ctx: &mut dyn NodeContext, command: PendingCommand) {
        let codecs = self.codec_map();
        let action = command.audit_action();
        let before = self.event_counter.load(Ordering::Relaxed);
        let (request_id, key, result) = {
            let mut guard = ctx.blackboard_mut();
            execute_pending_command(&mut guard, &command, &codecs)
        };
        match result {
            Ok(events) => {
                self.audit(action);
                if self.event_counter.load(Ordering::Relaxed) == before {
                    for event in events {
                        self.handle_event(event);
                    }
                }
                let _ = self.control_events.send(ControlNotification::CommandResult(
                    CommandResultInfo {
                        request_id,
                        key,
                        ok: true,
                        error: None,
                    },
                ));
            }
            Err(message) => {
                let _ = self.control_events.send(ControlNotification::CommandResult(
                    CommandResultInfo {
                        request_id,
                        key,
                        ok: false,
                        error: Some(message),
                    },
                ));
            }
        }
    }

    /// Waits inside a node hook for resume or to consume one step; applies queued online blackboard edits while waiting.
    fn wait_for_node_permit(&self, ctx: &mut dyn NodeContext) {
        let mut stepped = false;
        {
            let mut control = self.control.lock().unwrap();
            loop {
                if control.shutdown {
                    return;
                }
                // Halt must wait for the host boundary after the tick completes and cannot abort the current tick inside a node hook;
                // other commands queued ahead of Halt should still be applied immediately.
                if let Some(index) = control.pending_commands.iter().position(|command| {
                    !matches!(
                        command,
                        PendingCommand::Halt { .. } | PendingCommand::ReplaceTree { .. }
                    )
                })
                {
                    let command = control
                        .pending_commands
                        .remove(index)
                        .expect("pending command index must be valid");
                    drop(control);
                    self.apply_command_in_context(ctx, command);
                    control = self.control.lock().unwrap();
                    continue;
                }
                if !control.paused {
                    break;
                }
                if control.pending_steps > 0 {
                    control.pending_steps -= 1;
                    stepped = true;
                    break;
                }
                control = self.condvar.wait(control).unwrap();
            }
        }
        if stepped {
            self.broadcast_control_state();
        }
    }
}

impl Default for Monitor {
    fn default() -> Self {
        Self::new()
    }
}

/// Synchronous observer implementation: updates mirrored state and forwards events to broadcast channels on the tick thread.
pub struct MonitorObserver {
    inner: Arc<MonitorInner>,
}

impl Observer for MonitorObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        self.inner.handle_event(event.clone());
    }

    fn on_event_with_meta(&mut self, event: &ObserverEvent, meta: &EventMeta) {
        self.inner.handle_event_with_meta(event.clone(), *meta);
    }

    fn on_tree_snapshot(&mut self, snapshot: &TreeSnapshot) {
        self.inner.set_tree_snapshot(snapshot.clone());
    }

    fn on_tree_structure(&mut self, metadata: &TreeMetadataSnapshot) {
        self.inner.set_tree_metadata(metadata.clone());
    }

    fn on_blackboard_snapshot(&mut self, snapshot: &BlackboardSnapshot) {
        self.inner.set_blackboard_snapshot(snapshot.clone());
    }

    fn wants_port_values(&self) -> bool {
        true
    }

    fn on_port_values(&mut self, update: &TreePortValuesSnapshot) {
        self.inner.handle_port_values(update);
    }

    fn on_script_breakpoint(
        &mut self,
        node: NodeId,
        line: usize,
        column: Option<usize>,
    ) -> Result<(), NodeError> {
        self.inner
            .handle_script_breakpoint(node.raw(), line, column);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Online blackboard edits: type inference/specification + JSON deserialization
// ---------------------------------------------------------------------------

fn execute_pending_command(
    blackboard: &mut BlackboardMut<'_>,
    command: &PendingCommand,
    codecs: &CodecMap,
) -> (Option<String>, String, Result<Vec<ObserverEvent>, String>) {
    match command {
        PendingCommand::Set(command) => (
            command.request_id.clone(),
            command.key.clone(),
            apply_edit(blackboard, command, codecs).map(|event| vec![event]),
        ),
        PendingCommand::Unset { request_id, key } => (
            request_id.clone(),
            key.clone(),
            apply_unset(blackboard, key).map(|event| vec![event]),
        ),
        PendingCommand::Clear { request_id } => {
            (request_id.clone(), "*".to_string(), apply_clear(blackboard))
        }
        PendingCommand::Halt { request_id, .. } => (
            request_id.clone(),
            "*".to_string(),
            Err("halt cannot be applied inside a node hook".to_string()),
        ),
        PendingCommand::ReplaceTree { request_id, .. } => (
            request_id.clone(),
            "tree".to_string(),
            Err("tree replacement cannot be applied inside a node hook".to_string()),
        ),
    }
}

fn execute_halt_on_tree(
    tree: &mut Tree,
    command: &PendingCommand,
) -> (Option<String>, String, Result<(), String>) {
    let PendingCommand::Halt { request_id, node } = command else {
        unreachable!("execute_halt_on_tree called with non-halt command");
    };
    let key = node
        .map(|id| id.to_string())
        .unwrap_or_else(|| "*".to_string());
    let result = match node {
        Some(id) => tree
            .halt_node(NodeId::new(*id))
            .map_err(|err| err.to_string()),
        None => tree.halt().map_err(|err| err.to_string()),
    };
    (request_id.clone(), key, result)
}

fn apply_clear(blackboard: &mut BlackboardMut<'_>) -> Result<Vec<ObserverEvent>, String> {
    Ok(blackboard
        .clear()
        .into_iter()
        .map(|key| ObserverEvent::BlackboardChanged(BlackboardChange::removed(key)))
        .collect())
}

fn apply_unset(blackboard: &mut BlackboardMut<'_>, key: &str) -> Result<ObserverEvent, String> {
    if blackboard.unset(key) {
        Ok(ObserverEvent::BlackboardChanged(BlackboardChange::removed(
            key,
        )))
    } else {
        Err(format!("blackboard key '{key}' does not exist"))
    }
}

fn apply_edit(
    blackboard: &mut BlackboardMut<'_>,
    command: &BlackboardEditCommand,
    codecs: &CodecMap,
) -> Result<ObserverEvent, String> {
    let type_name = resolve_edit_type(
        command.value_type.as_deref(),
        blackboard.get_view(&command.key),
        &command.key,
        codecs,
    )?;

    macro_rules! dispatch {
        ($($name:literal => $ty:ty),* $(,)?) => {
            match type_name.as_str() {
                $(
                    $name => apply_typed::<$ty>(blackboard, &command.key, &command.value, $name),
                )*
                other => apply_codec_in_blackboard(other, blackboard, command, codecs),
            }
        };
    }
    dispatch!(
        "bool" => bool,
        "i8" => i8,
        "i16" => i16,
        "i32" => i32,
        "i64" => i64,
        "u8" => u8,
        "u16" => u16,
        "u32" => u32,
        "u64" => u64,
        "f32" => f32,
        "f64" => f64,
        "string" => String,
    )
}

fn resolve_edit_type(
    explicit: Option<&str>,
    view: Option<&ValueView>,
    key: &str,
    codecs: &CodecMap,
) -> Result<String, String> {
    match explicit {
        Some(name) => {
            if let Ok(primitive) = normalize_type(name) {
                Ok(primitive.to_string())
            } else if codecs.contains_key(name) {
                Ok(name.to_string())
            } else {
                Err(format!("unsupported value_type '{name}'"))
            }
        }
        None => {
            let view = view.ok_or_else(|| {
                "value_type is required when setting a new blackboard key".to_string()
            })?;
            if let Some(primitive) = infer_supported_type(view) {
                return Ok(primitive.to_string());
            }
            if let Some(codec) = codecs.get(view.type_name()) {
                return Ok(codec.type_name().to_string());
            }
            if let Some(codec) = codecs.values().find(|codec| codec.encode(view).is_some()) {
                return Ok(codec.type_name().to_string());
            }
            Err(format!(
                "cannot edit blackboard key '{key}' of unsupported type '{}'",
                view.type_name()
            ))
        }
    }
}

fn apply_codec_in_blackboard(
    type_name: &str,
    blackboard: &mut BlackboardMut<'_>,
    command: &BlackboardEditCommand,
    codecs: &CodecMap,
) -> Result<ObserverEvent, String> {
    let codec = codecs
        .get(type_name)
        .ok_or_else(|| format!("unsupported value_type '{type_name}'"))?;
    codec.set_in_blackboard(blackboard, &command.key, &command.value)
}

fn normalize_type(name: &str) -> Result<&'static str, String> {
    match name {
        "bool" => Ok("bool"),
        "i8" => Ok("i8"),
        "i16" => Ok("i16"),
        "i32" => Ok("i32"),
        "i64" => Ok("i64"),
        "u8" => Ok("u8"),
        "u16" => Ok("u16"),
        "u32" => Ok("u32"),
        "u64" => Ok("u64"),
        "f32" => Ok("f32"),
        "f64" => Ok("f64"),
        "string" | "String" => Ok("string"),
        other => Err(format!("unsupported value_type '{other}'")),
    }
}

fn infer_supported_type(view: &ValueView) -> Option<&'static str> {
    macro_rules! check {
        ($($name:literal => $ty:ty),* $(,)?) => {
            $(
                if view.is::<$ty>() {
                    return Some($name);
                }
            )*
        };
    }
    check!(
        "bool" => bool,
        "i8" => i8,
        "i16" => i16,
        "i32" => i32,
        "i64" => i64,
        "u8" => u8,
        "u16" => u16,
        "u32" => u32,
        "u64" => u64,
        "f32" => f32,
        "f64" => f64,
        "string" => String,
    );
    None
}

fn apply_typed<T>(
    blackboard: &mut BlackboardMut<'_>,
    key: &str,
    value: &serde_json::Value,
    type_name: &str,
) -> Result<ObserverEvent, String>
where
    T: Clone + Send + Sync + 'static + serde::de::DeserializeOwned,
{
    let parsed: T = serde_json::from_value(value.clone())
        .map_err(|err| format!("invalid value for {type_name}: {err}"))?;
    let typed_key = Key::<T>::new(key.to_string());
    blackboard
        .set(&typed_key, parsed.clone())
        .map_err(|err| err.to_string())?;
    Ok(ObserverEvent::BlackboardChanged(BlackboardChange::written(
        key,
        ValueView::new(parsed),
    )))
}

fn execute_pending_command_on_tree(
    tree: &mut Tree,
    command: &PendingCommand,
    codecs: &CodecMap,
) -> (Option<String>, String, Result<Vec<ObserverEvent>, String>) {
    match command {
        PendingCommand::Set(command) => (
            command.request_id.clone(),
            command.key.clone(),
            apply_edit_on_tree(tree, command, codecs).map(|()| {
                tree.blackboard()
                    .get_view(&command.key)
                    .cloned()
                    .map(|view| {
                        vec![ObserverEvent::BlackboardChanged(BlackboardChange::written(
                            command.key.clone(),
                            view,
                        ))]
                    })
                    .unwrap_or_default()
            }),
        ),
        PendingCommand::Unset { request_id, key } => (
            request_id.clone(),
            key.clone(),
            if tree.unset_blackboard(key) {
                Ok(vec![ObserverEvent::BlackboardChanged(
                    BlackboardChange::removed(key.clone()),
                )])
            } else {
                Err(format!("blackboard key '{key}' does not exist"))
            },
        ),
        PendingCommand::Clear { request_id } => {
            let keys = tree.clear_blackboard();
            (
                request_id.clone(),
                "*".to_string(),
                Ok(keys
                    .into_iter()
                    .map(|key| ObserverEvent::BlackboardChanged(BlackboardChange::removed(key)))
                    .collect()),
            )
        }
        PendingCommand::Halt { .. } => (
            command_request_id(command),
            "*".to_string(),
            execute_halt_on_tree(tree, command).2.map(|()| Vec::new()),
        ),
        PendingCommand::ReplaceTree { request_id, .. } => (
            request_id.clone(),
            "tree".to_string(),
            Err("tree replacement must be applied at the host tick boundary".to_string()),
        ),
    }
}

fn command_request_id(command: &PendingCommand) -> Option<String> {
    match command {
        PendingCommand::Set(command) => command.request_id.clone(),
        PendingCommand::Unset { request_id, .. }
        | PendingCommand::Clear { request_id }
        | PendingCommand::Halt { request_id, .. }
        | PendingCommand::ReplaceTree { request_id, .. } => request_id.clone(),
    }
}

fn apply_edit_on_tree(
    tree: &mut Tree,
    command: &BlackboardEditCommand,
    codecs: &CodecMap,
) -> Result<(), String> {
    let type_name = resolve_edit_type(
        command.value_type.as_deref(),
        tree.blackboard().get_view(&command.key),
        &command.key,
        codecs,
    )?;

    macro_rules! dispatch {
        ($($name:literal => $ty:ty),* $(,)?) => {
            match type_name.as_str() {
                $(
                    $name => apply_typed_on_tree::<$ty>(tree, &command.key, &command.value, $name),
                )*
                other => apply_codec_on_tree(other, tree, command, codecs),
            }
        };
    }
    dispatch!(
        "bool" => bool,
        "i8" => i8,
        "i16" => i16,
        "i32" => i32,
        "i64" => i64,
        "u8" => u8,
        "u16" => u16,
        "u32" => u32,
        "u64" => u64,
        "f32" => f32,
        "f64" => f64,
        "string" => String,
    )
}

fn apply_codec_on_tree(
    type_name: &str,
    tree: &mut Tree,
    command: &BlackboardEditCommand,
    codecs: &CodecMap,
) -> Result<(), String> {
    let codec = codecs
        .get(type_name)
        .ok_or_else(|| format!("unsupported value_type '{type_name}'"))?;
    codec.set_blackboard(tree, &command.key, &command.value)
}

fn apply_typed_on_tree<T>(
    tree: &mut Tree,
    key: &str,
    value: &serde_json::Value,
    type_name: &str,
) -> Result<(), String>
where
    T: Clone + Send + Sync + 'static + serde::de::DeserializeOwned,
{
    let parsed: T = serde_json::from_value(value.clone())
        .map_err(|err| format!("invalid value for {type_name}: {err}"))?;
    let typed_key = Key::<T>::new(key.to_string());
    tree.set_blackboard(&typed_key, parsed)
        .map_err(|err| err.to_string())
}

#[cfg(test)]
mod sync_tests {
    use super::*;
    use crate::protocol::{
        MonitorNodeKind, MonitorNodeSnapshot, MonitorNodeState, MonitorTreeSnapshot,
    };
    use playact2::{TreeBuilder, always_success, seq};

    #[test]
    fn sync_tree_states_matches_sparse_snapshot_ids() {
        let monitor = Monitor::new();
        let mut tree = TreeBuilder::new()
            .build(seq().named("root").child(always_success().named("leaf")))
            .unwrap();
        assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
        let expected = tree.tree_snapshot();

        let monitor_tree = MonitorTreeSnapshot {
            root: 0,
            nodes: vec![
                MonitorNodeSnapshot {
                    id: 0,
                    name: "root".into(),
                    full_path: "root".into(),
                    kind: MonitorNodeKind::Control,
                    state: MonitorNodeState::Running,
                    children: vec![1],
                },
                MonitorNodeSnapshot {
                    id: 1,
                    name: "leaf".into(),
                    full_path: "root/leaf".into(),
                    kind: MonitorNodeKind::Action,
                    state: MonitorNodeState::Running,
                    children: vec![],
                },
                MonitorNodeSnapshot {
                    id: 99,
                    name: "ghost".into(),
                    full_path: "root/ghost".into(),
                    kind: MonitorNodeKind::Action,
                    state: MonitorNodeState::Running,
                    children: vec![],
                },
            ],
        };
        monitor.inner.state.lock().unwrap().tree = Some(monitor_tree);
        monitor.inner.sync_tree_states(&tree);
        let snapshot = monitor.tree_snapshot().unwrap();
        let expected_state = |id: u32| {
            expected
                .nodes
                .iter()
                .find(|node| node.id.raw() == id)
                .map(|node| MonitorNodeState::from(node.state))
                .unwrap()
        };
        assert_eq!(snapshot.nodes[0].state, expected_state(0));
        assert_eq!(snapshot.nodes[1].state, expected_state(1));
        assert_eq!(snapshot.nodes[2].state, MonitorNodeState::Running);
    }
}
