//! Status types: node return value `Status`, engine state `NodeState`, child call result `TickOutcome`.

/// Return value of a node's `tick()`.
///
/// `Idle` (an engine state) cannot be returned; `Skipped` is included so composite nodes can propagate
/// the "all children were skipped" result upward like upstream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Status {
    Success,
    Failure,
    Running,
    Skipped,
}

/// Node state maintained by the engine, `Idle` by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum NodeState {
    #[default]
    Idle,
    Running,
    Success,
    Failure,
    /// Triggered by a guard short-circuit; a node's `tick()` itself can never produce this state.
    Skipped,
}

impl NodeState {
    /// Matches upstream `isStatusActive`: neither Idle nor Skipped.
    pub const fn is_active(self) -> bool {
        !matches!(self, NodeState::Idle | NodeState::Skipped)
    }

    /// Terminal states: Success or Failure.
    pub const fn is_completed(self) -> bool {
        matches!(self, NodeState::Success | NodeState::Failure)
    }
}

impl From<Status> for NodeState {
    fn from(status: Status) -> Self {
        match status {
            Status::Success => NodeState::Success,
            Status::Failure => NodeState::Failure,
            Status::Running => NodeState::Running,
            Status::Skipped => NodeState::Skipped,
        }
    }
}

/// Result of the engine calling a child node (`NodeContext::tick_child`).
///
/// Nodes themselves can only return [`Status`]; `Skipped` originates from an engine guard
/// short-circuit and propagates upward through composites. Built-in nodes may also return it
/// directly (e.g. `SkipUnlessUpdated`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TickOutcome {
    Running,
    Success,
    Failure,
    Skipped,
}

impl TickOutcome {
    /// Maps to the node state after execution.
    pub const fn state(self) -> NodeState {
        match self {
            TickOutcome::Running => NodeState::Running,
            TickOutcome::Success => NodeState::Success,
            TickOutcome::Failure => NodeState::Failure,
            TickOutcome::Skipped => NodeState::Skipped,
        }
    }
}

impl From<Status> for TickOutcome {
    fn from(status: Status) -> Self {
        match status {
            Status::Success => TickOutcome::Success,
            Status::Failure => TickOutcome::Failure,
            Status::Running => TickOutcome::Running,
            Status::Skipped => TickOutcome::Skipped,
        }
    }
}

impl From<TickOutcome> for Status {
    fn from(outcome: TickOutcome) -> Self {
        match outcome {
            TickOutcome::Success => Status::Success,
            TickOutcome::Failure => Status::Failure,
            TickOutcome::Running => Status::Running,
            TickOutcome::Skipped => Status::Skipped,
        }
    }
}
