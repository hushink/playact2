//! The single node contract `Node`, node category traits, `NodeContext` abstraction, and `NodeId`.

use crate::api::blackboard::Blackboard;
use crate::api::blackboard_mut::BlackboardMut;
use crate::api::clock::Clock;
use crate::api::error::{BuildError, NodeError};
use crate::api::executor::Executor;
use crate::api::manifest::NodeKind;
use crate::api::observer::{ObserverEvent, PortValueSource};
use crate::api::port::PortDirection;
use crate::api::status::{Status, TickOutcome};
use crate::api::value::ValueView;
use crate::api::wakeup::WakeUpSignal;

/// Index of a node in the engine arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct NodeId(pub u32);

impl NodeId {
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// The single contract for all nodes (object-safe).
///
/// The state machine (Idle/Running/...) and halt propagation are managed by the engine; nodes only
/// implement `tick` and `halt`.
pub trait Node: Send + 'static {
    /// Executes one tick: returns `Running` / `Success` / `Failure` / `Skipped`.
    /// `Skipped` normally comes from a guard short-circuit and is propagated upward by composites.
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError>;

    /// Aborts running work (called only when the engine determines the node is `Running`).
    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError>;

    /// Node category, which should match the manifest's `kind`.
    fn kind(&self) -> NodeKind;

    /// Build-time child count validation (defaults by category: leaf 0, decorator 1, control at least 1).
    /// Control nodes with stricter constraints should override this method.
    fn validate_children(&self, child_count: usize) -> Result<(), BuildError> {
        match self.kind() {
            NodeKind::Action | NodeKind::Condition => {
                if child_count != 0 {
                    return Err(BuildError::new(format!(
                        "leaf node must not have children, got {child_count}"
                    )));
                }
            }
            NodeKind::Decorator => {
                if child_count != 1 {
                    return Err(BuildError::new(format!(
                        "decorator node must have exactly 1 child, got {child_count}"
                    )));
                }
            }
            NodeKind::Control => {
                if child_count == 0 {
                    return Err(BuildError::new("control node must have at least 1 child"));
                }
            }
        }
        Ok(())
    }
}

/// Control node marker: the child count is determined by the specific control node.
pub trait ControlNode: Node {}

/// Decorator node marker: exactly one child.
pub trait DecoratorNode: Node {}

/// Leaf node marker: no children.
pub trait LeafNode: Node {}

/// Action node marker (a leaf node).
pub trait ActionNode: LeafNode {}

/// Condition node marker (a leaf node).
pub trait ConditionNode: LeafNode {}

/// Runtime context provided to nodes by the engine (object-safe).
///
/// The real implementation is provided by the runtime; tests may use a mock implementation.
pub trait NodeContext {
    /// Current node index.
    fn node_id(&self) -> NodeId;

    /// Node instance name.
    fn name(&self) -> &str;

    /// Full node path (including subtree levels).
    fn full_path(&self) -> &str;

    /// Number of children.
    fn child_count(&self) -> usize;

    /// Triggers the full tick flow of a child node; returns [`NodeError`] if out of bounds.
    fn tick_child(&mut self, index: usize) -> Result<TickOutcome, NodeError>;

    /// Halts and resets a child node; returns [`NodeError`] if out of bounds.
    fn halt_child(&mut self, index: usize) -> Result<(), NodeError>;

    /// Read-only access to the blackboard.
    fn blackboard(&self) -> &Blackboard;

    /// Mutable blackboard guard; every successful mutation emits one `BlackboardChanged` observer event.
    fn blackboard_mut(&mut self) -> BlackboardMut<'_>;

    /// Forwards an event to all observers (blackboard writes already emit `BlackboardChanged` automatically,
    /// so notifying it manually would duplicate the event).
    fn notify(&mut self, event: ObserverEvent);

    /// Emits this tree's wake-up signal (wakes a host blocked in `Tree::sleep`); mock/test contexts may ignore it.
    fn emit_wake_up_signal(&self) {}

    /// Returns a handle to this tree's wake-up signal when available (used by background/future adapters).
    fn wake_up_signal(&self) -> Option<WakeUpSignal> {
        None
    }

    /// Injected clock.
    fn clock(&self) -> &dyn Clock;

    /// Injected executor.
    fn executor(&self) -> &dyn Executor;

    /// Current tick sequence number (matches `tick_seq` in observer events; custom/test contexts return 0 by default).
    fn tick_seq(&self) -> u64 {
        0
    }

    /// Whether resolved port values should be captured during this tick (false by default; the engine
    /// enables capture only while an observer requests port values).
    fn port_capture_enabled(&self) -> bool {
        false
    }

    /// Records a resolved port value for observers (ignored by default).
    fn record_resolved_port(
        &self,
        _port: &str,
        _key: &str,
        _direction: PortDirection,
        _value: ValueView,
        _source: PortValueSource,
    ) {
    }

    /// Reports a script execution checkpoint (line/column) to observers; custom contexts ignore it by default.
    fn script_breakpoint(
        &mut self,
        _line: usize,
        _column: Option<usize>,
    ) -> Result<(), NodeError> {
        Ok(())
    }
}
