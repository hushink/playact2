//! v1 core built-in nodes and combinator helper functions.

mod actions;
mod controls;
mod decorators;
mod manifests;
mod manual;
mod queue;

pub use actions::{
    AlwaysFailure, AlwaysSuccess, SetBlackboard, Sleep, UnsetBlackboard, WasEntryUpdated,
};
pub use controls::{
    Fallback, Finally, IfThenElse, Parallel, ParallelAll, ReactiveFallback, ReactiveSequence,
    Sequence, SequenceWithMemory, Switch2, Switch3, Switch4, Switch5, Switch6, TryCatch,
    WhileDoElse,
};
pub use decorators::{
    Delay, ForceFailure, ForceSuccess, Inverter, KeepRunningUntilFailure, LoopBool, LoopDouble,
    LoopInt, LoopString, Repeat, RetryUntilSuccessful, RunOnce, SkipUnlessUpdated, SubTree,
    Timeout, WaitValueUpdate,
};
pub use manual::ManualSelector;
pub use queue::{ConsumeQueue, PopFromQueue, QueueSize};

/// Thread-safe shared queue (blackboard value type for dynamic queues in `Loop*` nodes).
pub type SharedQueue<T> = std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<T>>>;

use crate::api::{
    BuildError, Error, Input, Key, NodeContext, NodeError, NodeManifestInfo, PortError,
    PortValueDef, parse_port_literal, port_value, resolve_port_pointer,
};
use crate::runtime::{NodeBuilder, node};

/// Binds a string input to a `{key}` pointer target or a literal default according to the port configuration.
pub(crate) fn configure_string_input(
    input: &mut Input<String>,
    manifest: NodeManifestInfo,
    ports: &[PortValueDef],
    port_name: &str,
) -> Result<(), Error> {
    let Some(raw) = port_value(ports, port_name) else {
        return Ok(());
    };
    if let Some(key_name) = resolve_port_pointer(raw, port_name) {
        input.set_key(Key::new(key_name.to_string()));
    } else {
        let port = manifest.port(port_name).ok_or_else(|| {
            Error::from(PortError::UnknownPort {
                port: port_name.to_string(),
            })
        })?;
        input.set_default(parse_port_literal::<String>(port, raw)?);
    }
    Ok(())
}

/// Resolves a raw port value to a blackboard entry name: strips the pointer wrapper from `{key}` / `=`, and treats everything else as a literal name.
pub(crate) fn required_key_port(ports: &[PortValueDef], port_name: &str) -> Result<String, Error> {
    let raw = port_value(ports, port_name).ok_or_else(|| {
        Error::from(PortError::MissingRequired {
            port: port_name.to_string(),
        })
    })?;
    Ok(resolve_port_pointer(raw, port_name)
        .unwrap_or(raw)
        .to_string())
}

/// Resets all children (non-running ones become Idle; running ones are halted, then reset).
/// A failure to halt one child does not prevent the remaining children from resetting; returns the first error.
pub(crate) fn reset_children(ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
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

// ----- Combinator helpers (sugar for the type-safe builder) -----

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

pub fn set_blackboard(output_key: impl Into<String>, value: impl Into<String>) -> NodeBuilder {
    node(SetBlackboard::new(output_key, value)).named("SetBlackboard")
}

pub fn unset_blackboard(key: impl Into<String>) -> NodeBuilder {
    node(UnsetBlackboard::new(key)).named("UnsetBlackboard")
}

pub fn was_entry_updated(entry: impl Into<String>) -> NodeBuilder {
    node(WasEntryUpdated::new(entry)).named("WasEntryUpdated")
}

pub fn skip_unless_updated(entry: impl Into<String>) -> NodeBuilder {
    node(SkipUnlessUpdated::new(entry)).named("SkipUnlessUpdated")
}

pub fn wait_value_update(entry: impl Into<String>) -> NodeBuilder {
    node(WaitValueUpdate::new(entry)).named("WaitValueUpdate")
}

pub fn finally() -> NodeBuilder {
    node(Finally::new()).named("Finally")
}

pub fn manual_selector(repeat_last_selection: bool, selection: impl Into<String>) -> NodeBuilder {
    node(ManualSelector::new(repeat_last_selection).with_selection(selection))
        .named("ManualSelector")
}

pub fn async_sequence() -> NodeBuilder {
    node(Sequence::new().with_async(true)).named("AsyncSequence")
}

pub fn async_fallback() -> NodeBuilder {
    node(Fallback::new().with_async(true)).named("AsyncFallback")
}

pub fn switch2() -> NodeBuilder {
    node(Switch2::default()).named("Switch2")
}

pub fn switch3() -> NodeBuilder {
    node(Switch3::default()).named("Switch3")
}

pub fn switch4() -> NodeBuilder {
    node(Switch4::default()).named("Switch4")
}

pub fn switch5() -> NodeBuilder {
    node(Switch5::default()).named("Switch5")
}

pub fn switch6() -> NodeBuilder {
    node(Switch6::default()).named("Switch6")
}
