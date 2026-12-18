//! Pre-guards and post-hooks: a Rust-native, type-safe precondition/postcondition mechanism.

use std::time::Duration;

use crate::api::error::{Error, NodeError};
use crate::api::loader::{PostconditionKind, PreconditionKind};
use crate::api::node::NodeContext;
use crate::api::status::Status;

/// Result of a pre-guard evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardOutcome {
    /// Continue executing the node tick.
    Continue,
    /// Skip this tick (the node state is recorded as `Skipped`).
    Skip,
    /// Short-circuit this tick with `Failure`.
    Failure,
    /// Short-circuit this tick with `Success`.
    Success,
}

/// When a guard is evaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardScope {
    /// Evaluated on every tick (including while the node is Running); corresponds to upstream `_while`.
    Always,
    /// Evaluated only when the node is not Running (once per activation); corresponds to `_failureIf` etc.
    ActivationOnly,
}

/// Pre-guard: evaluated before each tick and can short-circuit node execution.
pub trait Guard: Send + 'static {
    fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError>;

    /// Evaluation timing; defaults to evaluating on every tick.
    fn scope(&self) -> GuardScope {
        GuardScope::Always
    }
}

/// Handle identifier for a guard added at runtime (returned by `Tree::add_guard`, used by `Tree::remove_guard`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GuardId(pub u64);

impl GuardId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Handle identifier for a hook added at runtime (returned by `Tree::add_hook`, used by `Tree::remove_hook`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HookId(pub u64);

impl HookId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Script condition compiler: compiles reserved NodeDef attributes (`_failureIf` etc.) into Guard / Hook.
///
/// The core library does not depend on a script engine; callers inject an implementation via
/// `Factory::set_condition_compiler` (for example `playact2_script::ScriptConditionCompiler`).
pub trait ConditionCompiler: Send + Sync {
    fn compile_precondition(
        &self,
        kind: PreconditionKind,
        script: &str,
    ) -> Result<Box<dyn Guard>, Error>;

    fn compile_postcondition(
        &self,
        kind: PostconditionKind,
        script: &str,
    ) -> Result<Box<dyn Hook>, Error>;
}

/// Post-hook: called before/after a tick and after halt (empty implementation by default).
pub trait Hook: Send + 'static {
    /// Called before a tick (when no guard short-circuits).
    fn before_tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    /// Called after the node tick returns `Ok(status)`.
    fn after_tick(&mut self, _ctx: &mut dyn NodeContext, _status: Status) -> Result<(), NodeError> {
        Ok(())
    }

    /// Post-tick callback that may override the status (by default calls [`Hook::after_tick`] without overriding).
    fn after_tick_override(
        &mut self,
        ctx: &mut dyn NodeContext,
        status: Status,
    ) -> Result<Option<Status>, NodeError> {
        self.after_tick(ctx, status)?;
        Ok(None)
    }

    /// Post-tick callback with the node tick duration; forwards to [`Hook::after_tick_override`] by default.
    fn after_tick_with_duration(
        &mut self,
        ctx: &mut dyn NodeContext,
        status: Status,
        _duration: Duration,
    ) -> Result<Option<Status>, NodeError> {
        self.after_tick_override(ctx, status)
    }

    /// Called after a running node is successfully halted.
    fn after_halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }
}
