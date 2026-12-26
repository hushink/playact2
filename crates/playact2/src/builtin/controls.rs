//! Control-flow nodes: Sequence, Fallback, ReactiveSequence, ReactiveFallback, Parallel,
//! IfThenElse, WhileDoElse (semantics aligned with BehaviorTree.CPP 4.11.2).

use std::array;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::api::{
    BuildError, EnumTable, Error, Input, Key, Node, NodeContext, NodeError, NodeKind,
    NodeManifestInfo, PortValueDef, Status, TickOutcome, resolve_port_pointer, validate_ports,
};
use crate::builtin::{children_constraint, configure_string_input, reset_children};

/// Executes children in order; fails on the first failure and succeeds when all succeed.
#[derive(Debug, Default)]
pub struct Sequence {
    current_child_idx: usize,
    skipped_count: usize,
    asynchronous: bool,
    child_running: bool,
}

impl Sequence {
    pub fn new() -> Self {
        Self::default()
    }

    /// Enables the upstream `AsyncSequence` per-tick yield semantics: after a child completes in one go from idle,
    /// if more children remain, returns `Running` first and continues on the next tick.
    pub fn with_async(mut self, asynchronous: bool) -> Self {
        self.asynchronous = asynchronous;
        self
    }
}

impl Node for Sequence {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        while self.current_child_idx < children_count {
            let prev_running = self.child_running;
            let outcome = match ctx.tick_child(self.current_child_idx) {
                Ok(outcome) => outcome,
                Err(err) => {
                    self.current_child_idx = 0;
                    self.skipped_count = 0;
                    self.child_running = false;
                    let _ = reset_children(ctx);
                    return Err(err);
                }
            };
            match outcome {
                TickOutcome::Running => {
                    self.child_running = true;
                    return Ok(Status::Running);
                }
                TickOutcome::Failure => {
                    self.child_running = false;
                    reset_children(ctx)?;
                    self.current_child_idx = 0;
                    self.skipped_count = 0;
                    return Ok(Status::Failure);
                }
                TickOutcome::Success => {
                    self.child_running = false;
                    self.current_child_idx += 1;
                    if self.asynchronous && !prev_running && self.current_child_idx < children_count
                    {
                        ctx.emit_wake_up_signal();
                        return Ok(Status::Running);
                    }
                }
                TickOutcome::Skipped => {
                    self.child_running = false;
                    self.current_child_idx += 1;
                    self.skipped_count += 1;
                }
            }
        }
        let all_skipped = self.skipped_count == children_count;
        if self.current_child_idx == children_count {
            self.child_running = false;
            reset_children(ctx)?;
            self.current_child_idx = 0;
            self.skipped_count = 0;
        }
        Ok(if all_skipped {
            Status::Skipped
        } else {
            Status::Success
        })
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.current_child_idx = 0;
        self.skipped_count = 0;
        self.child_running = false;
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }
}

/// Executes children in order; succeeds on the first success and fails when all fail.
#[derive(Debug, Default)]
pub struct Fallback {
    current_child_idx: usize,
    skipped_count: usize,
    asynchronous: bool,
    child_running: bool,
}

impl Fallback {
    pub fn new() -> Self {
        Self::default()
    }

    /// Enables the upstream `AsyncFallback` per-tick yield semantics: after a child fails in one go from idle,
    /// if more children remain, returns `Running` first and continues on the next tick.
    pub fn with_async(mut self, asynchronous: bool) -> Self {
        self.asynchronous = asynchronous;
        self
    }
}

impl Node for Fallback {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        while self.current_child_idx < children_count {
            let prev_running = self.child_running;
            let outcome = match ctx.tick_child(self.current_child_idx) {
                Ok(outcome) => outcome,
                Err(err) => {
                    self.current_child_idx = 0;
                    self.skipped_count = 0;
                    self.child_running = false;
                    let _ = reset_children(ctx);
                    return Err(err);
                }
            };
            match outcome {
                TickOutcome::Running => {
                    self.child_running = true;
                    return Ok(Status::Running);
                }
                TickOutcome::Success => {
                    self.child_running = false;
                    reset_children(ctx)?;
                    self.current_child_idx = 0;
                    self.skipped_count = 0;
                    return Ok(Status::Success);
                }
                TickOutcome::Failure => {
                    self.child_running = false;
                    self.current_child_idx += 1;
                    if self.asynchronous && !prev_running && self.current_child_idx < children_count
                    {
                        ctx.emit_wake_up_signal();
                        return Ok(Status::Running);
                    }
                }
                TickOutcome::Skipped => {
                    self.child_running = false;
                    self.current_child_idx += 1;
                    self.skipped_count += 1;
                }
            }
        }
        let all_skipped = self.skipped_count == children_count;
        if self.current_child_idx == children_count {
            self.child_running = false;
            reset_children(ctx)?;
            self.current_child_idx = 0;
            self.skipped_count = 0;
        }
        Ok(if all_skipped {
            Status::Skipped
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.current_child_idx = 0;
        self.skipped_count = 0;
        self.child_running = false;
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }
}

/// Re-evaluates every child from the start on each tick; like `Sequence` but reactive.
#[derive(Debug, Default)]
pub struct ReactiveSequence;

impl ReactiveSequence {
    pub fn new() -> Self {
        Self
    }
}

impl Node for ReactiveSequence {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        let mut all_skipped = true;
        for index in 0..children_count {
            let outcome = match ctx.tick_child(index) {
                Ok(outcome) => outcome,
                Err(err) => {
                    let _ = reset_children(ctx);
                    return Err(err);
                }
            };
            all_skipped &= outcome == TickOutcome::Skipped;
            match outcome {
                TickOutcome::Running => {
                    let mut first_error = None;
                    for other in 0..children_count {
                        if other != index
                            && let Err(err) = ctx.halt_child(other)
                        {
                            first_error.get_or_insert(err);
                        }
                    }
                    if let Some(err) = first_error {
                        let _ = reset_children(ctx);
                        return Err(err);
                    }
                    return Ok(Status::Running);
                }
                TickOutcome::Failure => {
                    reset_children(ctx)?;
                    return Ok(Status::Failure);
                }
                TickOutcome::Success => {}
                TickOutcome::Skipped => ctx.halt_child(index)?,
            }
        }
        reset_children(ctx)?;
        Ok(if all_skipped {
            Status::Skipped
        } else {
            Status::Success
        })
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }
}

/// Re-evaluates every child from the start on each tick; like `Fallback` but reactive.
#[derive(Debug, Default)]
pub struct ReactiveFallback;

impl ReactiveFallback {
    pub fn new() -> Self {
        Self
    }
}

impl Node for ReactiveFallback {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        let mut all_skipped = true;
        for index in 0..children_count {
            let outcome = match ctx.tick_child(index) {
                Ok(outcome) => outcome,
                Err(err) => {
                    let _ = reset_children(ctx);
                    return Err(err);
                }
            };
            all_skipped &= outcome == TickOutcome::Skipped;
            match outcome {
                TickOutcome::Running => {
                    let mut first_error = None;
                    for other in 0..children_count {
                        if other != index
                            && let Err(err) = ctx.halt_child(other)
                        {
                            first_error.get_or_insert(err);
                        }
                    }
                    if let Some(err) = first_error {
                        let _ = reset_children(ctx);
                        return Err(err);
                    }
                    return Ok(Status::Running);
                }
                TickOutcome::Success => {
                    reset_children(ctx)?;
                    return Ok(Status::Success);
                }
                TickOutcome::Failure => {}
                TickOutcome::Skipped => ctx.halt_child(index)?,
            }
        }
        reset_children(ctx)?;
        Ok(if all_skipped {
            Status::Skipped
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }
}

/// Ticks all children each tick until the success or failure threshold is reached.
#[derive(Debug)]
pub struct Parallel {
    pub(crate) success_threshold: Input<i32>,
    pub(crate) failure_threshold: Input<i32>,
    completed: HashSet<usize>,
    success_count: usize,
    failure_count: usize,
}

impl Default for Parallel {
    fn default() -> Self {
        Self::new(-1, 1)
    }
}

impl Parallel {
    /// `success_count` and `failure_count` use the upstream Python-style negative index semantics (-1 equals the number of children).
    pub fn new(success_count: i32, failure_count: i32) -> Self {
        Self {
            success_threshold: Input::new(Key::new("success_count")).with_default(success_count),
            failure_threshold: Input::new(Key::new("failure_count")).with_default(failure_count),
            completed: HashSet::new(),
            success_count: 0,
            failure_count: 0,
        }
    }

    /// Reads `success_count` from a blackboard key instead of the literal constructor value.
    pub fn with_success_count_key(mut self, key: impl Into<String>) -> Self {
        self.success_threshold.set_key(Key::new(key.into()));
        self.success_threshold.clear_default();
        self
    }

    /// Reads `failure_count` from a blackboard key instead of the literal constructor value.
    pub fn with_failure_count_key(mut self, key: impl Into<String>) -> Self {
        self.failure_threshold.set_key(Key::new(key.into()));
        self.failure_threshold.clear_default();
        self
    }

    fn threshold(value: i32, children_count: usize) -> usize {
        if value < 0 {
            (children_count as i64 + i64::from(value) + 1).max(0) as usize
        } else {
            value as usize
        }
    }

    fn clear(&mut self) {
        self.completed.clear();
        self.success_count = 0;
        self.failure_count = 0;
    }
}

impl Node for Parallel {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        let success_threshold = self.success_threshold.get(ctx)?;
        let failure_threshold = self.failure_threshold.get(ctx)?;
        let required_success = Self::threshold(success_threshold, children_count);
        let required_failure = Self::threshold(failure_threshold, children_count);
        if children_count < required_success {
            return Err(NodeError::new(
                "Number of children is less than threshold. Can never succeed.",
            ));
        }
        if children_count < required_failure {
            return Err(NodeError::new(
                "Number of children is less than threshold. Can never fail.",
            ));
        }

        let mut skipped_count = 0usize;
        for index in 0..children_count {
            if !self.completed.contains(&index) {
                let outcome = match ctx.tick_child(index) {
                    Ok(outcome) => outcome,
                    Err(err) => {
                        self.clear();
                        let _ = reset_children(ctx);
                        return Err(err);
                    }
                };
                match outcome {
                    TickOutcome::Skipped => skipped_count += 1,
                    TickOutcome::Success => {
                        self.completed.insert(index);
                        self.success_count += 1;
                    }
                    TickOutcome::Failure => {
                        self.completed.insert(index);
                        self.failure_count += 1;
                    }
                    TickOutcome::Running => {}
                }
            }

            if self.success_count >= required_success
                || (success_threshold < 0 && self.success_count + skipped_count >= required_success)
            {
                self.clear();
                reset_children(ctx)?;
                return Ok(Status::Success);
            }

            if (children_count - self.failure_count) < required_success
                || self.failure_count == required_failure
            {
                self.clear();
                reset_children(ctx)?;
                return Ok(Status::Failure);
            }
        }

        if self.completed.len() + skipped_count >= children_count {
            let status = if skipped_count == children_count {
                Status::Skipped
            } else {
                Status::Failure
            };
            self.clear();
            reset_children(ctx)?;
            return Ok(status);
        }
        Ok(Status::Running)
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.clear();
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }
}

/// Executes the condition child, then the `then` or optional `else` branch.
#[derive(Debug, Default)]
pub struct IfThenElse {
    child_idx: usize,
}

impl IfThenElse {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Node for IfThenElse {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();

        if self.child_idx == 0 {
            let outcome = match ctx.tick_child(0) {
                Ok(outcome) => outcome,
                Err(err) => {
                    let _ = reset_children(ctx);
                    return Err(err);
                }
            };
            match outcome {
                TickOutcome::Running => return Ok(Status::Running),
                TickOutcome::Skipped => {
                    reset_children(ctx)?;
                    return Ok(Status::Skipped);
                }
                TickOutcome::Success => self.child_idx = 1,
                TickOutcome::Failure => {
                    if children_count == 3 {
                        self.child_idx = 2;
                    } else {
                        reset_children(ctx)?;
                        return Ok(Status::Failure);
                    }
                }
            }
        }

        if self.child_idx > 0 {
            let outcome = match ctx.tick_child(self.child_idx) {
                Ok(outcome) => outcome,
                Err(err) => {
                    self.child_idx = 0;
                    let _ = reset_children(ctx);
                    return Err(err);
                }
            };
            if outcome == TickOutcome::Running {
                return Ok(Status::Running);
            }
            reset_children(ctx)?;
            self.child_idx = 0;
            return Ok(Status::from(outcome));
        }

        Err(NodeError::new(
            "IfThenElse: unexpected internal state (child_idx = 0 after dispatch)",
        ))
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.child_idx = 0;
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }

    fn validate_children(&self, child_count: usize) -> Result<(), BuildError> {
        children_constraint("IfThenElse", child_count, &[2, 3])
    }
}

/// Re-evaluates the condition each tick and executes the `do` or optional `else` branch.
#[derive(Debug, Default)]
pub struct WhileDoElse;

impl WhileDoElse {
    pub fn new() -> Self {
        Self
    }
}

impl Node for WhileDoElse {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        let condition = match ctx.tick_child(0) {
            Ok(outcome) => outcome,
            Err(err) => {
                let _ = reset_children(ctx);
                return Err(err);
            }
        };
        match condition {
            TickOutcome::Running => return Ok(Status::Running),
            TickOutcome::Skipped => {
                reset_children(ctx)?;
                return Ok(Status::Skipped);
            }
            _ => {}
        }

        let status = match condition {
            TickOutcome::Success => {
                if children_count == 3
                    && let Err(err) = ctx.halt_child(2)
                {
                    let _ = reset_children(ctx);
                    return Err(err);
                }
                match ctx.tick_child(1) {
                    Ok(outcome) => outcome,
                    Err(err) => {
                        let _ = reset_children(ctx);
                        return Err(err);
                    }
                }
            }
            TickOutcome::Failure => {
                if children_count == 3 {
                    if let Err(err) = ctx.halt_child(1) {
                        let _ = reset_children(ctx);
                        return Err(err);
                    }
                    match ctx.tick_child(2) {
                        Ok(outcome) => outcome,
                        Err(err) => {
                            let _ = reset_children(ctx);
                            return Err(err);
                        }
                    }
                } else {
                    TickOutcome::Failure
                }
            }
            TickOutcome::Running | TickOutcome::Skipped => unreachable!(),
        };

        if status == TickOutcome::Running {
            return Ok(Status::Running);
        }
        reset_children(ctx)?;
        Ok(Status::from(status))
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }

    fn validate_children(&self, child_count: usize) -> Result<(), BuildError> {
        children_constraint("WhileDoElse", child_count, &[2, 3])
    }
}

/// Executes the first N-1 children as a Sequence; on the first failure, stops and runs the final catch child;
/// regardless of the catch result, the overall result is Failure.
#[derive(Debug)]
pub struct TryCatch {
    pub(crate) catch_on_halt: Input<bool>,
    current_child_idx: usize,
    skipped_count: usize,
    in_catch: bool,
}

impl Default for TryCatch {
    fn default() -> Self {
        Self::new(false)
    }
}

impl TryCatch {
    pub fn new(catch_on_halt: bool) -> Self {
        Self {
            catch_on_halt: Input::new(Key::new("catch_on_halt")).with_default(catch_on_halt),
            current_child_idx: 0,
            skipped_count: 0,
            in_catch: false,
        }
    }

    /// Reads `catch_on_halt` from a blackboard key instead of the literal constructor value.
    pub fn with_catch_on_halt_key(mut self, key: impl Into<String>) -> Self {
        self.catch_on_halt.set_key(Key::new(key.into()));
        self.catch_on_halt.clear_default();
        self
    }
}

impl Node for TryCatch {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        let try_count = children_count - 1;

        if self.in_catch {
            let catch_child = match ctx.tick_child(children_count - 1) {
                Ok(outcome) => outcome,
                Err(err) => {
                    self.current_child_idx = 0;
                    self.skipped_count = 0;
                    self.in_catch = false;
                    let _ = reset_children(ctx);
                    return Err(err);
                }
            };
            if catch_child == TickOutcome::Running {
                return Ok(Status::Running);
            }
            let reset = reset_children(ctx);
            self.current_child_idx = 0;
            self.skipped_count = 0;
            self.in_catch = false;
            reset?;
            return Ok(Status::Failure);
        }

        while self.current_child_idx < try_count {
            let outcome = match ctx.tick_child(self.current_child_idx) {
                Ok(outcome) => outcome,
                Err(err) => {
                    self.current_child_idx = 0;
                    self.skipped_count = 0;
                    self.in_catch = false;
                    let _ = reset_children(ctx);
                    return Err(err);
                }
            };
            match outcome {
                TickOutcome::Running => return Ok(Status::Running),
                TickOutcome::Failure => {
                    let reset = reset_children(ctx);
                    self.current_child_idx = 0;
                    self.skipped_count = 0;
                    self.in_catch = true;
                    reset?;
                    let catch_child = match ctx.tick_child(children_count - 1) {
                        Ok(outcome) => outcome,
                        Err(err) => {
                            self.current_child_idx = 0;
                            self.skipped_count = 0;
                            self.in_catch = false;
                            let _ = reset_children(ctx);
                            return Err(err);
                        }
                    };
                    if catch_child == TickOutcome::Running {
                        return Ok(Status::Running);
                    }
                    let reset = reset_children(ctx);
                    self.current_child_idx = 0;
                    self.skipped_count = 0;
                    self.in_catch = false;
                    reset?;
                    return Ok(Status::Failure);
                }
                TickOutcome::Success => self.current_child_idx += 1,
                TickOutcome::Skipped => {
                    self.current_child_idx += 1;
                    self.skipped_count += 1;
                }
            }
        }

        let all_skipped = self.skipped_count == try_count;
        let reset = reset_children(ctx);
        self.current_child_idx = 0;
        self.skipped_count = 0;
        reset?;
        Ok(if all_skipped {
            Status::Skipped
        } else {
            Status::Success
        })
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        let children_count = ctx.child_count();
        let mut first_error: Option<NodeError> = None;
        let catch_on_halt = match self.catch_on_halt.get(ctx) {
            Ok(value) => value,
            Err(err) => {
                first_error = Some(NodeError::from(err));
                false
            }
        };
        if catch_on_halt && !self.in_catch && children_count >= 2 {
            let try_count = children_count - 1;
            for index in 0..try_count {
                if let Err(err) = ctx.halt_child(index)
                    && first_error.is_none()
                {
                    first_error = Some(err);
                }
            }
            match ctx.tick_child(children_count - 1) {
                Ok(TickOutcome::Running) => {
                    if let Err(err) = ctx.halt_child(children_count - 1)
                        && first_error.is_none()
                    {
                        first_error = Some(err);
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    if first_error.is_none() {
                        first_error = Some(err);
                    }
                }
            }
        }
        self.current_child_idx = 0;
        self.skipped_count = 0;
        self.in_catch = false;
        if let Err(err) = reset_children(ctx)
            && first_error.is_none()
        {
            first_error = Some(err);
        }
        match first_error {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }

    fn validate_children(&self, child_count: usize) -> Result<(), BuildError> {
        if child_count >= 2 {
            Ok(())
        } else {
            Err(BuildError::new(format!(
                "TryCatch node must have at least 2 children, got {child_count}"
            )))
        }
    }
}

/// Waits for all children to finish; returns `Failure` if the failure count reaches the threshold, otherwise `Success`.
#[derive(Debug)]
pub struct ParallelAll {
    pub(crate) max_failures: Input<i32>,
    completed: HashSet<usize>,
    failure_count: usize,
}

impl Default for ParallelAll {
    fn default() -> Self {
        Self::new(1)
    }
}

impl ParallelAll {
    /// `max_failures` uses the upstream Python-style negative index semantics (-1 means all children must fail).
    pub fn new(max_failures: i32) -> Self {
        Self {
            max_failures: Input::new(Key::new("max_failures")).with_default(max_failures),
            completed: HashSet::new(),
            failure_count: 0,
        }
    }

    /// Reads `max_failures` from a blackboard key instead of the literal constructor value.
    pub fn with_max_failures_key(mut self, key: impl Into<String>) -> Self {
        self.max_failures.set_key(Key::new(key.into()));
        self.max_failures.clear_default();
        self
    }

    fn threshold(value: i32, children_count: usize) -> usize {
        if value < 0 {
            (children_count as i64 + i64::from(value) + 1).max(0) as usize
        } else {
            value as usize
        }
    }

    fn clear(&mut self) {
        self.completed.clear();
        self.failure_count = 0;
    }
}

impl Node for ParallelAll {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        let max_failures = self.max_failures.get(ctx)?;
        let threshold = Self::threshold(max_failures, children_count);
        if children_count < threshold {
            return Err(NodeError::new(
                "Number of children is less than threshold. Can never fail.",
            ));
        }

        let mut skipped_count = 0usize;
        for index in 0..children_count {
            if self.completed.contains(&index) {
                continue;
            }
            let outcome = match ctx.tick_child(index) {
                Ok(outcome) => outcome,
                Err(err) => {
                    self.clear();
                    let _ = reset_children(ctx);
                    return Err(err);
                }
            };
            match outcome {
                TickOutcome::Success => {
                    self.completed.insert(index);
                }
                TickOutcome::Failure => {
                    self.completed.insert(index);
                    self.failure_count += 1;
                }
                TickOutcome::Skipped => skipped_count += 1,
                TickOutcome::Running => {}
            }
        }

        if skipped_count == children_count {
            self.clear();
            reset_children(ctx)?;
            return Ok(Status::Skipped);
        }
        if skipped_count + self.completed.len() >= children_count {
            let status = if self.failure_count >= threshold {
                Status::Failure
            } else {
                Status::Success
            };
            self.clear();
            reset_children(ctx)?;
            return Ok(status);
        }
        Ok(Status::Running)
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.clear();
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }
}

/// Sequence node with memory: retains the current child index after a failure and resumes from it on the next tick.
#[derive(Debug, Default)]
pub struct SequenceWithMemory {
    current_child_idx: usize,
    skipped_count: usize,
    active: bool,
}

impl SequenceWithMemory {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Node for SequenceWithMemory {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        if !self.active {
            self.skipped_count = 0;
        }

        while self.current_child_idx < children_count {
            let outcome = match ctx.tick_child(self.current_child_idx) {
                Ok(outcome) => outcome,
                Err(err) => {
                    self.current_child_idx = 0;
                    self.skipped_count = 0;
                    self.active = false;
                    let _ = reset_children(ctx);
                    return Err(err);
                }
            };
            match outcome {
                TickOutcome::Running => {
                    self.active = true;
                    return Ok(Status::Running);
                }
                TickOutcome::Failure => {
                    let mut first_error = None;
                    for index in self.current_child_idx..children_count {
                        if let Err(err) = ctx.halt_child(index)
                            && first_error.is_none()
                        {
                            first_error = Some(err);
                        }
                    }
                    self.active = false;
                    if let Some(err) = first_error {
                        return Err(err);
                    }
                    return Ok(Status::Failure);
                }
                TickOutcome::Success => self.current_child_idx += 1,
                TickOutcome::Skipped => {
                    self.current_child_idx += 1;
                    self.skipped_count += 1;
                }
            }
        }

        let all_skipped = self.skipped_count == children_count;
        reset_children(ctx)?;
        self.current_child_idx = 0;
        self.skipped_count = 0;
        self.active = false;
        Ok(if all_skipped {
            Status::Skipped
        } else {
            Status::Success
        })
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.active = false;
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }
}

struct SwitchBase<const N: usize> {
    variable: Input<String>,
    cases: [Input<String>; N],
    running_child: Option<usize>,
    enums: Option<Arc<dyn EnumTable>>,
}

impl<const N: usize> std::fmt::Debug for SwitchBase<N> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Switch")
            .field("variable", &self.variable)
            .field("cases", &self.cases)
            .field("running_child", &self.running_child)
            .field("has_enum_table", &self.enums.is_some())
            .finish()
    }
}

impl<const N: usize> Default for SwitchBase<N> {
    fn default() -> Self {
        Self {
            variable: Input::new(Key::new("variable")).optional(),
            cases: array::from_fn(|index| {
                Input::new(Key::new(format!("case_{}", index + 1))).optional()
            }),
            running_child: None,
            enums: None,
        }
    }
}

fn enum_value(enums: Option<&dyn EnumTable>, text: &str) -> Option<i64> {
    enums.and_then(|table| table.lookup(text))
}

/// Upstream string equality rule: exact match first, then integer comparison, then approximate real-number comparison (f32 epsilon).
/// Enum names are resolved through the enum table before numeric parsing on both sides.
fn strings_equal(left: &str, right: &str, enums: Option<&dyn EnumTable>) -> bool {
    if left == right {
        return true;
    }
    let to_int = |text: &str| enum_value(enums, text).or_else(|| text.parse::<i64>().ok());
    if let (Some(a), Some(b)) = (to_int(left), to_int(right)) {
        return a == b;
    }
    let to_real = |text: &str| {
        enum_value(enums, text)
            .map(|value| value as f64)
            .or_else(|| text.parse::<f64>().ok())
    };
    if let (Some(a), Some(b)) = (to_real(left), to_real(right)) {
        return (a - b).abs() <= f32::EPSILON as f64;
    }
    false
}

fn configure_switch_code_input(input: &mut Input<String>, port_name: &str, raw: &str) {
    if let Some(key) = resolve_port_pointer(raw, port_name) {
        input.set_key(Key::new(key.to_string()));
        input.clear_default();
    } else {
        input.set_key(Key::new(port_name.to_string()));
        input.set_default(raw.to_string());
    }
}

impl<const N: usize> SwitchBase<N> {
    fn set_variable_raw(&mut self, raw: &str) {
        configure_switch_code_input(&mut self.variable, "variable", raw);
    }

    fn set_cases_raw(&mut self, cases: [String; N]) {
        for (index, raw) in cases.into_iter().enumerate() {
            let port_name = format!("case_{}", index + 1);
            configure_switch_code_input(&mut self.cases[index], &port_name, &raw);
        }
    }

    fn from_ports(ports: &[PortValueDef], manifest: NodeManifestInfo) -> Result<Self, Error> {
        validate_ports(manifest, ports)?;
        let mut node = Self::default();
        configure_string_input(&mut node.variable, manifest, ports, "variable")?;
        for (index, case_input) in node.cases.iter_mut().enumerate() {
            let port_name = format!("case_{}", index + 1);
            configure_string_input(case_input, manifest, ports, &port_name)?;
        }
        Ok(node)
    }

    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let mut match_index = N;
        if let Some(variable) = self.variable.get_optional(ctx)? {
            for (index, case) in self.cases.iter().enumerate() {
                if let Some(case_value) = case.get_optional(ctx)?
                    && strings_equal(&variable, &case_value, self.enums.as_deref())
                {
                    match_index = index;
                    break;
                }
            }
        }

        if let Some(running) = self.running_child
            && running != match_index
            && let Err(err) = ctx.halt_child(running)
        {
            self.running_child = None;
            let _ = reset_children(ctx);
            return Err(err);
        }

        match ctx.tick_child(match_index) {
            Ok(TickOutcome::Running) => {
                self.running_child = Some(match_index);
                Ok(Status::Running)
            }
            Ok(outcome) => {
                self.running_child = None;
                reset_children(ctx)?;
                Ok(Status::from(outcome))
            }
            Err(err) => {
                self.running_child = None;
                let _ = reset_children(ctx);
                Err(err)
            }
        }
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.running_child = None;
        reset_children(ctx)
    }
}

macro_rules! switch_node {
    ($name:ident, $cases:expr) => {
        /// Selects one case branch by comparing `variable` with `case_1`..`case_N`; otherwise the last child.
        #[derive(Debug, Default)]
        pub struct $name(SwitchBase<$cases>);

        impl $name {
            /// Creates a switch with a literal/`{key}` variable and `N` literal/`{key}` case values.
            pub fn new(variable: impl Into<String>, cases: [impl Into<String>; $cases]) -> Self {
                let mut node = Self::default();
                node.0.set_variable_raw(&variable.into());
                let cases: [String; $cases] = cases.map(|case| case.into());
                node.0.set_cases_raw(cases);
                node
            }

            /// Sets the variable input from a literal value or `{key}` blackboard pointer.
            pub fn with_variable(mut self, variable: impl Into<String>) -> Self {
                self.0.set_variable_raw(&variable.into());
                self
            }

            /// Sets all case inputs from literal values or `{key}` blackboard pointers.
            pub fn with_cases(mut self, cases: [impl Into<String>; $cases]) -> Self {
                let cases: [String; $cases] = cases.map(|case| case.into());
                self.0.set_cases_raw(cases);
                self
            }

            pub(crate) fn from_ports(
                ports: &[PortValueDef],
                manifest: NodeManifestInfo,
            ) -> Result<Self, Error> {
                SwitchBase::<$cases>::from_ports(ports, manifest).map(Self)
            }

            /// Binds an enum constant table used when comparing `variable` with case values.
            pub fn with_enums(mut self, enums: Arc<dyn EnumTable>) -> Self {
                self.0.enums = Some(enums);
                self
            }
        }

        impl Node for $name {
            fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
                self.0.tick(ctx)
            }

            fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
                self.0.halt(ctx)
            }

            fn kind(&self) -> NodeKind {
                NodeKind::Control
            }

            fn validate_children(&self, child_count: usize) -> Result<(), BuildError> {
                let expected = $cases + 1;
                if child_count == expected {
                    Ok(())
                } else {
                    Err(BuildError::new(format!(
                        "{} node must have {} children ({} cases + default), got {child_count}",
                        stringify!($name),
                        expected,
                        $cases
                    )))
                }
            }
        }
    };
}

switch_node!(Switch2, 2);
switch_node!(Switch3, 3);
switch_node!(Switch4, 4);
switch_node!(Switch5, 5);
switch_node!(Switch6, 6);

/// `Finally`: child 0 is the main block and child 1 is the cleanup block; the cleanup block always runs after the main block finishes (including on error).
///
/// A `Failure` result or error from the cleanup block overrides the main block's result; a main-block error is re-thrown after cleanup completes.
/// On halt, the cleanup block gets one tick; with `halt_timeout_msec > 10` it is ticked again every 10ms (wall clock) until
/// it completes or the timeout expires, then an unfinished cleanup block is halted.
#[derive(Debug)]
pub struct Finally {
    in_cleanup: bool,
    main_started: bool,
    main_status: Status,
    pending_error: Option<NodeError>,
    pub(crate) halt_timeout_msec: Input<u64>,
}

impl Default for Finally {
    fn default() -> Self {
        Self {
            in_cleanup: false,
            main_started: false,
            main_status: Status::Failure,
            pending_error: None,
            halt_timeout_msec: Input::new(Key::new("halt_timeout_msec")).with_default(0),
        }
    }
}

impl Finally {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the halt cleanup timeout in milliseconds (values above 10 keep ticking cleanup every 10 ms).
    pub fn with_halt_timeout_msec(mut self, timeout_msec: u64) -> Self {
        self.halt_timeout_msec.set_key(Key::new("halt_timeout_msec"));
        self.halt_timeout_msec.set_default(timeout_msec);
        self
    }

    /// Reads `halt_timeout_msec` from a blackboard key instead of a literal value.
    pub fn with_halt_timeout_msec_key(mut self, key: impl Into<String>) -> Self {
        self.halt_timeout_msec.set_key(Key::new(key.into()));
        self.halt_timeout_msec.clear_default();
        self
    }

    fn reset_state(&mut self) {
        self.in_cleanup = false;
        self.main_started = false;
        self.main_status = Status::Failure;
        self.pending_error = None;
    }

    fn tick_cleanup(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        match ctx.tick_child(1) {
            Ok(TickOutcome::Running) => Ok(Status::Running),
            Ok(outcome) => {
                let cleanup_status = Status::from(outcome);
                reset_children(ctx)?;
                let pending = self.pending_error.take();
                let main_status = std::mem::replace(&mut self.main_status, Status::Failure);
                self.in_cleanup = false;
                self.main_started = false;
                if let Some(err) = pending {
                    return Err(err);
                }
                if cleanup_status == Status::Failure {
                    return Ok(Status::Failure);
                }
                Ok(main_status)
            }
            Err(err) => {
                let _ = reset_children(ctx);
                self.reset_state();
                Err(err)
            }
        }
    }
}

impl Node for Finally {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if self.in_cleanup {
            return self.tick_cleanup(ctx);
        }

        match ctx.tick_child(0) {
            Err(err) => {
                let _ = ctx.halt_child(0);
                self.pending_error = Some(err);
                self.main_status = Status::Failure;
                self.main_started = false;
                self.in_cleanup = true;
                self.tick_cleanup(ctx)
            }
            Ok(TickOutcome::Running) => {
                self.main_started = true;
                Ok(Status::Running)
            }
            Ok(outcome) => {
                let status = Status::from(outcome);
                if status == Status::Skipped && !self.main_started {
                    reset_children(ctx)?;
                    return Ok(Status::Skipped);
                }
                self.main_status = status;
                self.main_started = false;
                self.in_cleanup = true;
                self.tick_cleanup(ctx)
            }
        }
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        let mut first_error = None;
        if ctx.child_count() == 2 {
            if !self.in_cleanup
                && let Err(err) = ctx.halt_child(0)
            {
                first_error = Some(err);
            }
            let mut cleanup_running = matches!(ctx.tick_child(1), Ok(TickOutcome::Running));
            if cleanup_running {
                let timeout_msec = self.halt_timeout_msec.get(ctx).unwrap_or(0);
                if timeout_msec > 10 {
                    let deadline = Instant::now() + Duration::from_millis(timeout_msec);
                    loop {
                        // Check the scheduled tick time before sleeping, so a delayed wake-up still ticks once.
                        let next_tick = Instant::now() + Duration::from_millis(10);
                        if next_tick > deadline {
                            break;
                        }
                        std::thread::sleep(next_tick.saturating_duration_since(Instant::now()));
                        match ctx.tick_child(1) {
                            Ok(TickOutcome::Running) => {}
                            _ => {
                                cleanup_running = false;
                                break;
                            }
                        }
                    }
                }
            }
            if cleanup_running {
                let _ = ctx.halt_child(1);
            }
            let _ = ctx.halt_child(0);
            let _ = ctx.halt_child(1);
        }
        self.reset_state();
        match first_error {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }

    fn validate_children(&self, child_count: usize) -> Result<(), BuildError> {
        if child_count == 2 {
            Ok(())
        } else {
            Err(BuildError::new(format!(
                "Finally node must have exactly 2 children (main + cleanup), got {child_count}"
            )))
        }
    }
}
