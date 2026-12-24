//! Synchronous observer callbacks and event types.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::api::blackboard::BlackboardSnapshot;
use crate::api::loader::PortValueDef;
use crate::api::manifest::NodeKind;
use crate::api::node::NodeId;
use crate::api::port::PortDirection;
use crate::api::status::{NodeState, Status};
use crate::api::value::ValueView;

/// Node state transition event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeStateChange {
    pub node: NodeId,
    pub old: NodeState,
    pub new: NodeState,
    pub tick_seq: u64,
}

/// Kind of blackboard change.
#[derive(Debug, Clone)]
pub enum BlackboardChangeKind {
    Written(ValueView),
    Removed,
}

/// Blackboard change event.
///
/// Emitted automatically once per successful mutation through `BlackboardMut` (ports, built-ins, scripts,
/// monitor edits and `Tree` blackboard methods all go through it); do not emit it manually.
#[derive(Debug, Clone)]
pub struct BlackboardChange {
    pub key: String,
    pub kind: BlackboardChangeKind,
}

impl BlackboardChange {
    pub fn written(key: impl Into<String>, value: ValueView) -> Self {
        Self {
            key: key.into(),
            kind: BlackboardChangeKind::Written(value),
        }
    }

    pub fn removed(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            kind: BlackboardChangeKind::Removed,
        }
    }
}

/// Node execution error event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeErrorEvent {
    pub node: NodeId,
    pub message: String,
}

/// Observer events emitted by the engine.
#[derive(Debug, Clone)]
pub enum ObserverEvent {
    NodeStateChanged(NodeStateChange),
    TreeTickStarted {
        sequence: u64,
    },
    TreeTickFinished {
        sequence: u64,
        root_state: NodeState,
    },
    BlackboardChanged(BlackboardChange),
    NodeError(NodeErrorEvent),
}

/// Engine clock time metadata attached to an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventMeta {
    /// `Instant` of the injected clock when the event occurred.
    pub timestamp: Instant,
    /// Engine clock elapsed time since the `Tree` was built.
    pub elapsed: Duration,
    /// Only `TreeTickFinished` events carry this root tick's duration; `None` for other events.
    pub tick_duration: Option<Duration>,
}

/// Information received by a node tick monitor callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickMonitorInfo {
    pub node: NodeId,
    /// Raw status returned by the node's `tick()` (before post-tick hook overrides).
    pub status: Status,
    /// Engine clock duration of this node `tick()`.
    pub duration: Duration,
    /// Engine clock instant at the end of the tick.
    pub timestamp: Instant,
    /// Sequence number of the enclosing tree tick.
    pub tick_seq: u64,
}

/// Synchronous observer callback trait; invoked synchronously by the engine when events occur.
pub trait Observer {
    fn on_event(&mut self, event: &ObserverEvent);

    /// Callback with engine clock metadata; forwards to [`Observer::on_event`] by default.
    fn on_event_with_meta(&mut self, event: &ObserverEvent, _meta: &EventMeta) {
        self.on_event(event);
    }

    /// Receives the current tree snapshot when the tree is built, when an observer is added at runtime,
    /// or when `Tree::broadcast_tree_snapshot` is called (ignored by default).
    fn on_tree_snapshot(&mut self, _snapshot: &TreeSnapshot) {}

    /// Receives static structure metadata (tree ID, node registration names, raw port values, and hierarchy)
    /// when the tree is built, when an observer is added at runtime, or when `Tree::broadcast_tree_snapshot`
    /// is called (ignored by default).
    fn on_tree_structure(&mut self, _metadata: &TreeMetadataSnapshot) {}

    /// Whether this observer wants resolved port values captured for each tick (false by default).
    /// When no observer requests capture, port reads/writes do not allocate or record values.
    fn wants_port_values(&self) -> bool {
        false
    }

    /// Receives the resolved port values recorded during the latest tree tick (ignored by default).
    fn on_port_values(&mut self, _update: &TreePortValuesSnapshot) {}

    /// Receives the current blackboard snapshot when the tree is built, when an observer is added at
    /// runtime, or when `Tree::broadcast_tree_snapshot` is called (ignored by default).
    fn on_blackboard_snapshot(&mut self, _snapshot: &BlackboardSnapshot) {}

    /// Called for script execution checkpoints (line/column) reported by the active node; observers
    /// may block (e.g. breakpoints) or return an error to abort the script (ignored by default).
    fn on_script_breakpoint(
        &mut self,
        _node: NodeId,
        _line: usize,
        _column: Option<usize>,
    ) -> Result<(), crate::api::NodeError> {
        Ok(())
    }

    /// Flushes buffers (no-op by default).
    fn flush(&mut self) {}

    /// Whether the observer is still alive (used internally to clean up cancelled subscriptions; always true by default).
    fn is_alive(&self) -> bool {
        true
    }
}

type EventCallback = Box<dyn FnMut(&ObserverEvent)>;
type EventMetaCallback = Box<dyn FnMut(&ObserverEvent, &EventMeta)>;
type SnapshotCallback = Box<dyn FnMut(&TreeSnapshot)>;
type FlushCallback = Box<dyn FnMut()>;

/// Composable closure-based observer builder; use [`ObserverFn::new`] or the [`observer_fn`] helpers.
#[derive(Default)]
pub struct ObserverFn {
    on_event: Option<EventCallback>,
    on_event_with_meta: Option<EventMetaCallback>,
    on_tree_snapshot: Option<SnapshotCallback>,
    flush: Option<FlushCallback>,
}

impl ObserverFn {
    pub fn new() -> Self {
        Self::default()
    }

    /// Installs the event callback (runs for every event, before/without meta callback).
    pub fn on_event<F>(mut self, callback: F) -> Self
    where
        F: FnMut(&ObserverEvent) + 'static,
    {
        self.on_event = Some(Box::new(callback));
        self
    }

    /// Installs the metadata-aware event callback (engine-delivered events use this path).
    pub fn on_event_with_meta<F>(mut self, callback: F) -> Self
    where
        F: FnMut(&ObserverEvent, &EventMeta) + 'static,
    {
        self.on_event_with_meta = Some(Box::new(callback));
        self
    }

    /// Installs the tree snapshot callback (called when the tree is built or an observer is added).
    pub fn on_tree_snapshot<F>(mut self, callback: F) -> Self
    where
        F: FnMut(&TreeSnapshot) + 'static,
    {
        self.on_tree_snapshot = Some(Box::new(callback));
        self
    }

    /// Installs the flush callback (called at the end of each tick and by `Tree::flush_observers`).
    pub fn flush<F>(mut self, callback: F) -> Self
    where
        F: FnMut() + 'static,
    {
        self.flush = Some(Box::new(callback));
        self
    }
}

impl Observer for ObserverFn {
    fn on_event(&mut self, event: &ObserverEvent) {
        if let Some(callback) = &mut self.on_event {
            callback(event);
        }
    }

    fn on_event_with_meta(&mut self, event: &ObserverEvent, meta: &EventMeta) {
        if let Some(callback) = &mut self.on_event {
            callback(event);
        }
        if let Some(callback) = &mut self.on_event_with_meta {
            callback(event, meta);
        }
    }

    fn on_tree_snapshot(&mut self, snapshot: &TreeSnapshot) {
        if let Some(callback) = &mut self.on_tree_snapshot {
            callback(snapshot);
        }
    }

    fn flush(&mut self) {
        if let Some(callback) = &mut self.flush {
            callback();
        }
    }
}

/// Creates a boxed observer from an event closure.
pub fn observer_fn<F>(on_event: F) -> Box<dyn Observer>
where
    F: FnMut(&ObserverEvent) + 'static,
{
    Box::new(ObserverFn::new().on_event(on_event))
}

/// Creates a boxed observer from a metadata-aware event closure.
pub fn observer_fn_with_meta<F>(on_event: F) -> Box<dyn Observer>
where
    F: FnMut(&ObserverEvent, &EventMeta) + 'static,
{
    Box::new(ObserverFn::new().on_event_with_meta(on_event))
}

type ClearCallback = Rc<dyn Fn()>;

/// Per-node state subscription handle; no callbacks are received after `cancel()` or `Drop`.
pub struct StatusSubscription {
    id: u64,
    active: Arc<AtomicBool>,
    clear: ClearCallback,
}

impl fmt::Debug for StatusSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StatusSubscription")
            .field("id", &self.id)
            .finish()
    }
}

impl StatusSubscription {
    pub(crate) fn new(id: u64, active: Arc<AtomicBool>, clear: ClearCallback) -> Self {
        Self { id, active, clear }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.active.store(false, Ordering::SeqCst);
        (self.clear)();
    }
}

impl Drop for StatusSubscription {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Handle identifier for an observer added at runtime (returned by `Tree::add_observer`, used by `Tree::remove_observer`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ObserverId(pub u64);

impl ObserverId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Read-only snapshot of a single node.
#[derive(Debug, Clone)]
pub struct NodeSnapshot {
    pub id: NodeId,
    pub name: String,
    pub full_path: String,
    pub kind: NodeKind,
    pub state: NodeState,
    pub children: Vec<NodeId>,
}

/// Read-only snapshot of the whole tree.
#[derive(Debug, Clone)]
pub struct TreeSnapshot {
    pub root: NodeId,
    pub nodes: Vec<NodeSnapshot>,
}

/// Static structure/definition metadata for one runtime node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeMetadataSnapshot {
    pub id: NodeId,
    pub name: String,
    pub full_path: String,
    pub kind: NodeKind,
    pub registration_name: Option<String>,
    pub ports: Vec<PortValueDef>,
    pub children: Vec<NodeId>,
}

/// Static structure/definition metadata of the whole tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeMetadataSnapshot {
    pub tree_id: Option<String>,
    pub root: NodeId,
    pub nodes: Vec<NodeMetadataSnapshot>,
}

/// Origin of a resolved port value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PortValueSource {
    Blackboard,
    Default,
    Written,
}

/// A strongly typed port value resolved during a node's `tick` (last read/write per port in that tick).
#[derive(Debug, Clone)]
pub struct ResolvedPortValue {
    pub node: NodeId,
    /// Logical port name (unaffected by pointer remapping).
    pub port: String,
    /// Blackboard key currently bound to the port.
    pub key: String,
    pub direction: PortDirection,
    pub type_name: String,
    pub value: ValueView,
    pub source: PortValueSource,
    pub tick_seq: u64,
}

/// Resolved port values recorded during one tree tick.
#[derive(Debug, Clone)]
pub struct TreePortValuesSnapshot {
    pub tree_id: Option<String>,
    pub tick_seq: u64,
    /// One entry per port accessed during the tick, keyed by `(node, port)` in arena/name order.
    pub values: Vec<ResolvedPortValue>,
}
