//! Prometheus-style metrics observer for `playact2` trees.
//!
//! [`MetricsObserver`] is cheap to clone; clones share one metrics state so a metrics HTTP
//! endpoint can call [`MetricsObserver::render_prometheus`] or [`MetricsObserver::snapshot`]
//! while the boxed observer feeds the tree.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use playact2::{
    BlackboardChangeKind, EventMeta, NodeKind, NodeState, Observer, ObserverEvent,
    TreeMetadataSnapshot, TreeSnapshot,
};

const TICK_DURATION_BUCKETS: [f64; 10] =
    [0.0001, 0.0005, 0.001, 0.005, 0.01, 0.05, 0.1, 0.5, 1.0, 5.0];

/// Label set for one node state transition counter.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeTransitionKey {
    pub node: String,
    pub kind: String,
    pub from: String,
    pub to: String,
}

/// Label set for one node error counter.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeErrorKey {
    pub node: String,
    pub kind: String,
}

/// Tick duration summary and cumulative histogram buckets (seconds).
#[derive(Debug, Clone, PartialEq)]
pub struct TickDurationSnapshot {
    pub count: u64,
    pub sum: Duration,
    pub max: Duration,
    /// Upper bounds in seconds paired with cumulative observation counts.
    pub buckets: Vec<(f64, u64)>,
}

impl Default for TickDurationSnapshot {
    fn default() -> Self {
        Self {
            count: 0,
            sum: Duration::ZERO,
            max: Duration::ZERO,
            buckets: TICK_DURATION_BUCKETS
                .iter()
                .map(|&bound| (bound, 0))
                .collect(),
        }
    }
}

/// Point-in-time metrics snapshot.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MetricsSnapshot {
    pub ticks_started: u64,
    pub ticks_finished: u64,
    pub root_states: BTreeMap<String, u64>,
    pub node_transitions: BTreeMap<NodeTransitionKey, u64>,
    pub node_errors: BTreeMap<NodeErrorKey, u64>,
    pub blackboard_changes: BTreeMap<String, u64>,
    pub tick_duration: TickDurationSnapshot,
}

#[derive(Debug, Clone)]
struct NodeIdentity {
    path: String,
    kind: &'static str,
}

struct MetricsState {
    ticks_started: u64,
    ticks_finished: u64,
    root_states: BTreeMap<String, u64>,
    node_transitions: BTreeMap<NodeTransitionKey, u64>,
    node_errors: BTreeMap<NodeErrorKey, u64>,
    blackboard_changes: BTreeMap<String, u64>,
    tick_duration_count: u64,
    tick_duration_sum: Duration,
    tick_duration_max: Duration,
    tick_bucket_counts: Vec<u64>,
    nodes: BTreeMap<u32, NodeIdentity>,
}

impl Default for MetricsState {
    fn default() -> Self {
        Self {
            ticks_started: 0,
            ticks_finished: 0,
            root_states: BTreeMap::new(),
            node_transitions: BTreeMap::new(),
            node_errors: BTreeMap::new(),
            blackboard_changes: BTreeMap::new(),
            tick_duration_count: 0,
            tick_duration_sum: Duration::ZERO,
            tick_duration_max: Duration::ZERO,
            tick_bucket_counts: vec![0; TICK_DURATION_BUCKETS.len() + 1],
            nodes: BTreeMap::new(),
        }
    }
}

impl MetricsState {
    fn node_identity(&self, raw: u32) -> NodeIdentity {
        self.nodes
            .get(&raw)
            .cloned()
            .unwrap_or_else(|| NodeIdentity {
                path: format!("node-{raw}"),
                kind: "unknown",
            })
    }

    fn record_event(&mut self, event: &ObserverEvent, tick_duration: Option<Duration>) {
        match event {
            ObserverEvent::TreeTickStarted { .. } => self.ticks_started += 1,
            ObserverEvent::TreeTickFinished { root_state, .. } => {
                self.ticks_finished += 1;
                *self
                    .root_states
                    .entry(state_name(*root_state).to_string())
                    .or_insert(0) += 1;
                if let Some(duration) = tick_duration {
                    self.record_tick_duration(duration);
                }
            }
            ObserverEvent::NodeStateChanged(change) => {
                let identity = self.node_identity(change.node.raw());
                let key = NodeTransitionKey {
                    node: identity.path,
                    kind: identity.kind.to_string(),
                    from: state_name(change.old).to_string(),
                    to: state_name(change.new).to_string(),
                };
                *self.node_transitions.entry(key).or_insert(0) += 1;
            }
            ObserverEvent::NodeError(error) => {
                let identity = self.node_identity(error.node.raw());
                let key = NodeErrorKey {
                    node: identity.path,
                    kind: identity.kind.to_string(),
                };
                *self.node_errors.entry(key).or_insert(0) += 1;
            }
            ObserverEvent::BlackboardChanged(change) => {
                let change = match change.kind {
                    BlackboardChangeKind::Written(_) => "written",
                    BlackboardChangeKind::Removed => "removed",
                };
                *self
                    .blackboard_changes
                    .entry(change.to_string())
                    .or_insert(0) += 1;
            }
        }
    }

    fn record_tick_duration(&mut self, duration: Duration) {
        self.tick_duration_count += 1;
        self.tick_duration_sum = self.tick_duration_sum.saturating_add(duration);
        if duration > self.tick_duration_max {
            self.tick_duration_max = duration;
        }
        let seconds = duration.as_secs_f64();
        let index = TICK_DURATION_BUCKETS
            .iter()
            .position(|&bound| seconds <= bound)
            .unwrap_or(TICK_DURATION_BUCKETS.len());
        if let Some(count) = self.tick_bucket_counts.get_mut(index) {
            *count += 1;
        }
    }

    fn observe_structure(&mut self, metadata: &TreeMetadataSnapshot) {
        for node in &metadata.nodes {
            self.nodes.insert(
                node.id.raw(),
                NodeIdentity {
                    path: node.full_path.clone(),
                    kind: kind_name(node.kind),
                },
            );
        }
    }

    fn snapshot(&self) -> MetricsSnapshot {
        let mut cumulative = 0u64;
        let buckets = TICK_DURATION_BUCKETS
            .iter()
            .enumerate()
            .map(|(index, &bound)| {
                cumulative += self.tick_bucket_counts[index];
                (bound, cumulative)
            })
            .collect();
        MetricsSnapshot {
            ticks_started: self.ticks_started,
            ticks_finished: self.ticks_finished,
            root_states: self.root_states.clone(),
            node_transitions: self.node_transitions.clone(),
            node_errors: self.node_errors.clone(),
            blackboard_changes: self.blackboard_changes.clone(),
            tick_duration: TickDurationSnapshot {
                count: self.tick_duration_count,
                sum: self.tick_duration_sum,
                max: self.tick_duration_max,
                buckets,
            },
        }
    }
}

/// Observer that aggregates tick, node, error, blackboard, and duration metrics.
#[derive(Clone, Default)]
pub struct MetricsObserver {
    state: Arc<Mutex<MetricsState>>,
}

impl MetricsObserver {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MetricsState> {
        self.state.lock().unwrap_or_else(|err| err.into_inner())
    }

    /// Returns a point-in-time metrics snapshot.
    pub fn snapshot(&self) -> MetricsSnapshot {
        self.lock().snapshot()
    }

    /// Renders metrics in Prometheus text exposition format.
    pub fn render_prometheus(&self) -> String {
        render_prometheus(&self.snapshot())
    }

    /// Clears counters and duration history while keeping observed node metadata.
    pub fn reset(&self) {
        let mut state = self.lock();
        let nodes = std::mem::take(&mut state.nodes);
        *state = MetricsState::default();
        state.nodes = nodes;
    }
}

impl Observer for MetricsObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        self.lock().record_event(event, None);
    }

    fn on_event_with_meta(&mut self, event: &ObserverEvent, meta: &EventMeta) {
        self.lock().record_event(event, meta.tick_duration);
    }

    fn on_tree_structure(&mut self, metadata: &TreeMetadataSnapshot) {
        self.lock().observe_structure(metadata);
    }

    fn on_tree_snapshot(&mut self, snapshot: &TreeSnapshot) {
        let mut state = self.lock();
        for node in &snapshot.nodes {
            state
                .nodes
                .entry(node.id.raw())
                .or_insert_with(|| NodeIdentity {
                    path: node.full_path.clone(),
                    kind: kind_name(node.kind),
                });
        }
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

fn kind_name(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Action => "action",
        NodeKind::Condition => "condition",
        NodeKind::Decorator => "decorator",
        NodeKind::Control => "control",
    }
}

fn escape_label(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out
}

fn format_seconds(duration: Duration) -> String {
    let seconds = duration.as_secs_f64();
    let mut text = format!("{seconds:.9}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.push('0');
    }
    text
}

fn render_prometheus(snapshot: &MetricsSnapshot) -> String {
    let mut out = String::new();
    out.push_str("# HELP playact2_ticks_started_total Total number of tree ticks started.\n");
    out.push_str("# TYPE playact2_ticks_started_total counter\n");
    let _ = writeln!(
        out,
        "playact2_ticks_started_total {}",
        snapshot.ticks_started
    );
    out.push_str("# HELP playact2_ticks_finished_total Total number of tree ticks finished.\n");
    out.push_str("# TYPE playact2_ticks_finished_total counter\n");
    let _ = writeln!(
        out,
        "playact2_ticks_finished_total {}",
        snapshot.ticks_finished
    );

    out.push_str("# HELP playact2_root_state_total Finished ticks by root node state.\n");
    out.push_str("# TYPE playact2_root_state_total counter\n");
    for (state, count) in &snapshot.root_states {
        let _ = writeln!(
            out,
            "playact2_root_state_total{{state=\"{}\"}} {count}",
            escape_label(state)
        );
    }

    out.push_str("# HELP playact2_tick_duration_seconds Tick duration in seconds.\n");
    out.push_str("# TYPE playact2_tick_duration_seconds histogram\n");
    for (bound, count) in &snapshot.tick_duration.buckets {
        let _ = writeln!(
            out,
            "playact2_tick_duration_seconds_bucket{{le=\"{bound}\"}} {count}"
        );
    }
    let _ = writeln!(
        out,
        "playact2_tick_duration_seconds_bucket{{le=\"+Inf\"}} {}",
        snapshot.tick_duration.count
    );
    let _ = writeln!(
        out,
        "playact2_tick_duration_seconds_sum {}",
        format_seconds(snapshot.tick_duration.sum)
    );
    let _ = writeln!(
        out,
        "playact2_tick_duration_seconds_count {}",
        snapshot.tick_duration.count
    );

    out.push_str(
        "# HELP playact2_node_state_transitions_total Node state transitions by node and state.\n",
    );
    out.push_str("# TYPE playact2_node_state_transitions_total counter\n");
    for (key, count) in &snapshot.node_transitions {
        let _ = writeln!(
            out,
            "playact2_node_state_transitions_total{{node=\"{}\",kind=\"{}\",from=\"{}\",to=\"{}\"}} {count}",
            escape_label(&key.node),
            escape_label(&key.kind),
            escape_label(&key.from),
            escape_label(&key.to)
        );
    }

    out.push_str("# HELP playact2_node_errors_total Node execution errors by node.\n");
    out.push_str("# TYPE playact2_node_errors_total counter\n");
    for (key, count) in &snapshot.node_errors {
        let _ = writeln!(
            out,
            "playact2_node_errors_total{{node=\"{}\",kind=\"{}\"}} {count}",
            escape_label(&key.node),
            escape_label(&key.kind)
        );
    }

    out.push_str("# HELP playact2_blackboard_changes_total Blackboard writes and removals.\n");
    out.push_str("# TYPE playact2_blackboard_changes_total counter\n");
    for (change, count) in &snapshot.blackboard_changes {
        let _ = writeln!(
            out,
            "playact2_blackboard_changes_total{{change=\"{}\"}} {count}",
            escape_label(change)
        );
    }
    out
}
