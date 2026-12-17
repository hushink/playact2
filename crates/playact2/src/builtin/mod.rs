//! v1 核心内置节点与组合器辅助函数。

mod actions;
mod controls;
mod decorators;
mod manifests;

pub use actions::{AlwaysFailure, AlwaysSuccess, Sleep};
pub use controls::{
    Fallback, IfThenElse, Parallel, ParallelAll, ReactiveFallback, ReactiveSequence, Sequence,
    SequenceWithMemory, Switch2, Switch3, Switch4, Switch5, Switch6, TryCatch, WhileDoElse,
};
pub use decorators::{
    Delay, ForceFailure, ForceSuccess, Inverter, KeepRunningUntilFailure, Repeat,
    RetryUntilSuccessful, RunOnce, SubTree, Timeout,
};

use crate::api::{BuildError, NodeContext, NodeError};
use crate::runtime::{NodeBuilder, node};

/// 复位全部子节点（非运行中复位为 Idle；运行中则 halt 后复位）。
pub(crate) fn reset_children(ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
    for index in 0..ctx.child_count() {
        ctx.halt_child(index)?;
    }
    Ok(())
}

pub(crate) fn children_constraint(
    node_name: &str,
    child_count: usize,
    allowed: &[usize],
) -> Result<(), BuildError> {
    if allowed.contains(&child_count) {
        Ok(())
    } else {
        Err(BuildError::new(format!(
            "{node_name} node must have either 2 or 3 children, got {child_count}"
        )))
    }
}

// ----- 组合器辅助函数（类型安全 builder 的糖） -----

pub fn seq() -> NodeBuilder {
    node(Sequence::new()).named("Sequence")
}

pub fn fallback() -> NodeBuilder {
    node(Fallback::new()).named("Fallback")
}

pub fn reactive_seq() -> NodeBuilder {
    node(ReactiveSequence::new()).named("ReactiveSequence")
}

pub fn reactive_fallback() -> NodeBuilder {
    node(ReactiveFallback::new()).named("ReactiveFallback")
}

pub fn parallel(success_count: i32, failure_count: i32) -> NodeBuilder {
    node(Parallel::new(success_count, failure_count)).named("Parallel")
}

pub fn if_then_else() -> NodeBuilder {
    node(IfThenElse::new()).named("IfThenElse")
}

pub fn while_do_else() -> NodeBuilder {
    node(WhileDoElse::new()).named("WhileDoElse")
}

pub fn inverter() -> NodeBuilder {
    node(Inverter::new()).named("Inverter")
}

pub fn force_success() -> NodeBuilder {
    node(ForceSuccess::new()).named("ForceSuccess")
}

pub fn force_failure() -> NodeBuilder {
    node(ForceFailure::new()).named("ForceFailure")
}

pub fn repeat(num_cycles: i32) -> NodeBuilder {
    node(Repeat::new(num_cycles)).named("Repeat")
}

pub fn retry_until_successful(num_attempts: i32) -> NodeBuilder {
    node(RetryUntilSuccessful::new(num_attempts)).named("RetryUntilSuccessful")
}

pub fn subtree(id: impl Into<String>) -> NodeBuilder {
    let id = id.into();
    node(SubTree::new(id.clone())).named(id)
}

pub fn always_success() -> NodeBuilder {
    node(AlwaysSuccess::new()).named("AlwaysSuccess")
}

pub fn always_failure() -> NodeBuilder {
    node(AlwaysFailure::new()).named("AlwaysFailure")
}

pub fn sleep(msec: u64) -> NodeBuilder {
    node(Sleep::new(msec)).named("Sleep")
}

pub fn timeout(msec: u64) -> NodeBuilder {
    node(Timeout::new(msec)).named("Timeout")
}

pub fn delay(msec: u64) -> NodeBuilder {
    node(Delay::new(msec)).named("Delay")
}

pub fn run_once(then_skip: bool) -> NodeBuilder {
    node(RunOnce::new(then_skip)).named("RunOnce")
}

pub fn keep_running_until_failure() -> NodeBuilder {
    node(KeepRunningUntilFailure::new()).named("KeepRunningUntilFailure")
}

pub fn try_catch(catch_on_halt: bool) -> NodeBuilder {
    node(TryCatch::new(catch_on_halt)).named("TryCatch")
}

pub fn parallel_all(max_failures: i32) -> NodeBuilder {
    node(ParallelAll::new(max_failures)).named("ParallelAll")
}

pub fn sequence_with_memory() -> NodeBuilder {
    node(SequenceWithMemory::new()).named("SequenceWithMemory")
}
