//! Helpers for custom control/decorator nodes (child halting, status counting, running-child tracking).

use crate::api::error::NodeError;
use crate::api::node::NodeContext;
use crate::api::status::{Status, TickOutcome};

/// Halts all children, continuing past individual errors and returning the first error.
/// The engine also resets non-running children to `Idle`.
pub fn halt_children(ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
    let mut first_error = None;
    for index in 0..ctx.child_count() {
        if let Err(err) = ctx.halt_child(index)
            && first_error.is_none()
        {
            first_error = Some(err);
        }
    }
    match first_error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/// Resets all children to `Idle` (running children are halted first).
pub fn reset_children(ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
    halt_children(ctx)
}

/// Accumulates child tick statuses for custom composite nodes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChildStatusCounts {
    pub success: usize,
    pub failure: usize,
    pub skipped: usize,
    pub running: usize,
}

impl ChildStatusCounts {
    pub const fn new() -> Self {
        Self {
            success: 0,
            failure: 0,
            skipped: 0,
            running: 0,
        }
    }

    /// Records a node status.
    pub fn record(&mut self, status: Status) {
        match status {
            Status::Success => self.success += 1,
            Status::Failure => self.failure += 1,
            Status::Skipped => self.skipped += 1,
            Status::Running => self.running += 1,
        }
    }

    /// Records a child tick outcome.
    pub fn observe(&mut self, outcome: TickOutcome) {
        self.record(Status::from(outcome));
    }

    /// Total recorded statuses.
    pub const fn total(&self) -> usize {
        self.success + self.failure + self.skipped + self.running
    }

    /// Number of completed children (`Success` + `Failure` + `Skipped`).
    pub const fn completed(&self) -> usize {
        self.success + self.failure + self.skipped
    }

    /// Clears all counters.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Tracks a child that returned `Running` so a custom decorator/control node can resume it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunningChild {
    active: Option<usize>,
}

impl RunningChild {
    pub const fn new() -> Self {
        Self { active: None }
    }

    /// Index of the child currently being resumed, if any.
    pub const fn current(&self) -> Option<usize> {
        self.active
    }

    /// Whether a child is currently tracked as running.
    pub const fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// Ticks the tracked child (or `index` when none is active); records `Running` and clears on
    /// any other status.
    pub fn tick(&mut self, ctx: &mut dyn NodeContext, index: usize) -> Result<Status, NodeError> {
        let target = self.active.unwrap_or(index);
        let status = Status::from(ctx.tick_child(target)?);
        if status == Status::Running {
            self.active = Some(target);
        } else {
            self.active = None;
        }
        Ok(status)
    }

    /// Ticks child `0` (convenience for decorator nodes).
    pub fn tick_single(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.tick(ctx, 0)
    }

    /// Clears the tracked child without halting it.
    pub fn reset(&mut self) {
        self.active = None;
    }

    /// Halts the tracked child (if any) and clears the tracked index.
    pub fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        match self.active.take() {
            Some(index) => ctx.halt_child(index),
            None => Ok(()),
        }
    }
}
