//! Pre-guards and post-hooks: a Rust-native, type-safe precondition/postcondition mechanism.

use std::time::Duration;

use crate::api::error::{Error, NodeError};
use crate::api::loader::{PostconditionKind, PreconditionKind};
use crate::api::node::NodeContext;
use crate::api::status::Status;

/// Result of a pre-guard evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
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
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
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
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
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
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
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

type BeforeTickFn = Box<dyn FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send>;
type AfterTickFn = Box<dyn FnMut(&mut dyn NodeContext, Status) -> Result<(), NodeError> + Send>;
type AfterTickOverrideFn =
    Box<dyn FnMut(&mut dyn NodeContext, Status) -> Result<Option<Status>, NodeError> + Send>;
type AfterHaltFn = Box<dyn FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send>;

struct FnGuard<F> {
    scope: GuardScope,
    check: F,
}

impl<F> Guard for FnGuard<F>
where
    F: FnMut(&mut dyn NodeContext) -> Result<GuardOutcome, NodeError> + Send + 'static,
{
    fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        (self.check)(ctx)
    }

    fn scope(&self) -> GuardScope {
        self.scope
    }
}

/// Creates a guard from a closure (use `GuardScope::Always` for `_while` semantics or
/// `GuardScope::ActivationOnly` for `_failureIf`-style one-time checks).
pub fn guard_fn<F>(scope: GuardScope, check: F) -> Box<dyn Guard>
where
    F: FnMut(&mut dyn NodeContext) -> Result<GuardOutcome, NodeError> + Send + 'static,
{
    Box::new(FnGuard { scope, check })
}

/// Composable closure-based hook builder; use [`hook_fn`] to construct one.
#[derive(Default)]
pub struct HookFn {
    before_tick: Option<BeforeTickFn>,
    after_tick: Option<AfterTickFn>,
    after_tick_override: Option<AfterTickOverrideFn>,
    after_halt: Option<AfterHaltFn>,
}

impl HookFn {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn before_tick<F>(mut self, callback: F) -> Self
    where
        F: FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send + 'static,
    {
        self.before_tick = Some(Box::new(callback));
        self
    }

    pub fn after_tick<F>(mut self, callback: F) -> Self
    where
        F: FnMut(&mut dyn NodeContext, Status) -> Result<(), NodeError> + Send + 'static,
    {
        self.after_tick = Some(Box::new(callback));
        self
    }

    pub fn after_tick_override<F>(mut self, callback: F) -> Self
    where
        F: FnMut(&mut dyn NodeContext, Status) -> Result<Option<Status>, NodeError>
            + Send
            + 'static,
    {
        self.after_tick_override = Some(Box::new(callback));
        self
    }

    pub fn after_halt<F>(mut self, callback: F) -> Self
    where
        F: FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send + 'static,
    {
        self.after_halt = Some(Box::new(callback));
        self
    }
}

impl Hook for HookFn {
    fn before_tick(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        match &mut self.before_tick {
            Some(callback) => callback(ctx),
            None => Ok(()),
        }
    }

    fn after_tick(&mut self, ctx: &mut dyn NodeContext, status: Status) -> Result<(), NodeError> {
        match &mut self.after_tick {
            Some(callback) => callback(ctx, status),
            None => Ok(()),
        }
    }

    fn after_tick_override(
        &mut self,
        ctx: &mut dyn NodeContext,
        status: Status,
    ) -> Result<Option<Status>, NodeError> {
        if let Some(callback) = &mut self.after_tick {
            callback(ctx, status)?;
        }
        match &mut self.after_tick_override {
            Some(callback) => callback(ctx, status),
            None => Ok(None),
        }
    }

    fn after_halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        match &mut self.after_halt {
            Some(callback) => callback(ctx),
            None => Ok(()),
        }
    }
}

/// Creates an empty closure-based hook builder.
pub fn hook_fn() -> HookFn {
    HookFn::new()
}

/// Creates a hook that runs a closure before each tick.
pub fn before_tick_fn<F>(callback: F) -> Box<dyn Hook>
where
    F: FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send + 'static,
{
    Box::new(hook_fn().before_tick(callback))
}

/// Creates a hook that runs a closure after each tick.
pub fn after_tick_fn<F>(callback: F) -> Box<dyn Hook>
where
    F: FnMut(&mut dyn NodeContext, Status) -> Result<(), NodeError> + Send + 'static,
{
    Box::new(hook_fn().after_tick(callback))
}

/// Creates a hook that runs a closure after each tick and may override the returned status.
pub fn after_tick_override_fn<F>(callback: F) -> Box<dyn Hook>
where
    F: FnMut(&mut dyn NodeContext, Status) -> Result<Option<Status>, NodeError> + Send + 'static,
{
    Box::new(hook_fn().after_tick_override(callback))
}

/// Creates a hook that runs a closure after a running node is halted.
pub fn after_halt_fn<F>(callback: F) -> Box<dyn Hook>
where
    F: FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send + 'static,
{
    Box::new(hook_fn().after_halt(callback))
}
