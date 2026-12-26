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
    LoopInt, LoopNode, LoopString, Repeat, RetryUntilSuccessful, RunOnce, SkipUnlessUpdated,
    SubTree, Timeout, WaitValueUpdate,
};
pub use manual::ManualSelector;
pub use queue::{ConsumeQueue, PopFromQueue, QueueSize};

/// Thread-safe shared queue (blackboard value type for dynamic queues in `Loop*` nodes).
pub type SharedQueue<T> = std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<T>>>;

use crate::api::{
    BuildError, Error, Input, Key, Node, NodeManifestInfo, PortError, PortValue, PortValueDef,
    parse_port_literal, port_value, resolve_port_pointer,
};
use crate::runtime::{NodeBuilder, node};

/// Binds a string input to a `{key}` pointer target or a literal default according to the port configuration.
pub(crate) fn configure_string_input(
    input: &mut Input<String>,
    manifest: NodeManifestInfo,
    ports: &[PortValueDef],
    port_name: &str,
) -> Result<(), Error> {
    input.set_logical_name(port_name);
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

pub(crate) use crate::api::reset_children;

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
    node(Parallel::new(success_count, failure_count))
        .named("Parallel")
        .with_port("success_count", success_count.to_string())
        .with_port("failure_count", failure_count.to_string())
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
    node(Repeat::new(num_cycles))
        .named("Repeat")
        .with_port("num_cycles", num_cycles.to_string())
}

pub fn retry_until_successful(num_attempts: i32) -> NodeBuilder {
    node(RetryUntilSuccessful::new(num_attempts))
        .named("RetryUntilSuccessful")
        .with_port("num_attempts", num_attempts.to_string())
}

/// Legacy upstream-spelling alias for [`retry_until_successful`].
pub fn retry_until_succesful(num_attempts: i32) -> NodeBuilder {
    retry_until_successful(num_attempts)
}

pub fn subtree(id: impl Into<String>) -> NodeBuilder {
    let id = id.into();
    node(SubTree::new(id.clone()))
        .named(id.clone())
        .with_port("ID", id)
}

pub fn always_success() -> NodeBuilder {
    node(AlwaysSuccess::new()).named("AlwaysSuccess")
}

pub fn always_failure() -> NodeBuilder {
    node(AlwaysFailure::new()).named("AlwaysFailure")
}

pub fn sleep(msec: u64) -> NodeBuilder {
    node(Sleep::new(msec))
        .named("Sleep")
        .with_port("msec", msec.to_string())
}

pub fn timeout(msec: u64) -> NodeBuilder {
    node(Timeout::new(msec))
        .named("Timeout")
        .with_port("msec", msec.to_string())
}

pub fn delay(msec: u64) -> NodeBuilder {
    node(Delay::new(msec))
        .named("Delay")
        .with_port("delay_msec", msec.to_string())
}

pub fn run_once(then_skip: bool) -> NodeBuilder {
    node(RunOnce::new(then_skip))
        .named("RunOnce")
        .with_port("then_skip", then_skip.to_string())
}

pub fn keep_running_until_failure() -> NodeBuilder {
    node(KeepRunningUntilFailure::new()).named("KeepRunningUntilFailure")
}

pub fn try_catch(catch_on_halt: bool) -> NodeBuilder {
    node(TryCatch::new(catch_on_halt))
        .named("TryCatch")
        .with_port("catch_on_halt", catch_on_halt.to_string())
}

pub fn parallel_all(max_failures: i32) -> NodeBuilder {
    node(ParallelAll::new(max_failures))
        .named("ParallelAll")
        .with_port("max_failures", max_failures.to_string())
}

pub fn sequence_with_memory() -> NodeBuilder {
    node(SequenceWithMemory::new()).named("SequenceWithMemory")
}

pub fn set_blackboard(output_key: impl Into<String>, value: impl Into<String>) -> NodeBuilder {
    let output_key = output_key.into();
    let value = value.into();
    node(SetBlackboard::new(output_key.clone(), value.clone()))
        .named("SetBlackboard")
        .with_port("value", value)
        .with_port("output_key", output_key)
}

pub fn unset_blackboard(key: impl Into<String>) -> NodeBuilder {
    let key = key.into();
    node(UnsetBlackboard::new(key.clone()))
        .named("UnsetBlackboard")
        .with_port("key", key)
}

pub fn was_entry_updated(entry: impl Into<String>) -> NodeBuilder {
    let entry = entry.into();
    node(WasEntryUpdated::new(entry.clone()))
        .named("WasEntryUpdated")
        .with_port("entry", entry)
}

pub fn skip_unless_updated(entry: impl Into<String>) -> NodeBuilder {
    let entry = entry.into();
    node(SkipUnlessUpdated::new(entry.clone()))
        .named("SkipUnlessUpdated")
        .with_port("entry", entry)
}

pub fn wait_value_update(entry: impl Into<String>) -> NodeBuilder {
    let entry = entry.into();
    node(WaitValueUpdate::new(entry.clone()))
        .named("WaitValueUpdate")
        .with_port("entry", entry)
}

pub fn finally() -> NodeBuilder {
    node(Finally::new()).named("Finally")
}

/// `Finally` with a configured `halt_timeout_msec` value.
pub fn finally_with_timeout(halt_timeout_msec: u64) -> NodeBuilder {
    node(Finally::new().with_halt_timeout_msec(halt_timeout_msec))
        .named("Finally")
        .with_port("halt_timeout_msec", halt_timeout_msec.to_string())
}

pub fn manual_selector(repeat_last_selection: bool, selection: impl Into<String>) -> NodeBuilder {
    let selection = selection.into();
    node(ManualSelector::new(repeat_last_selection).with_selection(selection.clone()))
        .named("ManualSelector")
        .with_port("repeat_last_selection", repeat_last_selection.to_string())
        .with_port("selection", selection)
}

pub fn async_sequence() -> NodeBuilder {
    node(Sequence::new().with_async(true))
        .named("AsyncSequence")
        .with_definition_name("AsyncSequence")
}

pub fn async_fallback() -> NodeBuilder {
    node(Fallback::new().with_async(true))
        .named("AsyncFallback")
        .with_definition_name("AsyncFallback")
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

macro_rules! switch_with_helpers {
    ($(($fn_name:ident, $ty:ident, $cases:expr)),+ $(,)?) => {
        $(
            /// Creates a switch node with custom literal or `{key}` variable/case inputs.
            pub fn $fn_name(
                variable: impl Into<String>,
                cases: [impl Into<String>; $cases],
            ) -> NodeBuilder {
                let variable = variable.into();
                let cases: [String; $cases] = cases.map(|case| case.into());
                let mut builder =
                    node($ty::new(variable.clone(), cases.clone())).named(stringify!($ty));
                builder = builder.with_port("variable", variable);
                for (index, case) in cases.into_iter().enumerate() {
                    builder = builder.with_port(format!("case_{}", index + 1), case);
                }
                builder
            }
        )+
    };
}

switch_with_helpers!(
    (switch2_with, Switch2, 2),
    (switch3_with, Switch3, 3),
    (switch4_with, Switch4, 4),
    (switch5_with, Switch5, 5),
    (switch6_with, Switch6, 6),
);

fn loop_value_pointer(value_key: &str) -> String {
    if resolve_port_pointer(value_key, "value").is_some() {
        value_key.to_string()
    } else {
        format!("{{{value_key}}}")
    }
}

fn loop_builder<N: Node + 'static>(
    instance: N,
    name: &'static str,
    queue: String,
    value_key: String,
) -> NodeBuilder {
    node(instance)
        .named(name)
        .with_definition_name(name)
        .with_port("queue", queue)
        .with_port("value", loop_value_pointer(&value_key))
}

/// Creates a `LoopInt` node from a code-level queue string (`"1;2;3"` or `"{queue_key}"`) and output key name.
pub fn loop_int(
    queue: impl Into<String>,
    value_key: impl Into<String>,
) -> Result<NodeBuilder, Error> {
    let queue = queue.into();
    let value_key = value_key.into();
    let instance = LoopInt::new(queue.clone(), value_key.clone())?;
    Ok(loop_builder(instance, "LoopInt", queue, value_key))
}

/// Creates a `LoopBool` node from a code-level queue string (`"true;false"` or `"{queue_key}"`) and output key name.
pub fn loop_bool(
    queue: impl Into<String>,
    value_key: impl Into<String>,
) -> Result<NodeBuilder, Error> {
    let queue = queue.into();
    let value_key = value_key.into();
    let instance = LoopBool::new(queue.clone(), value_key.clone())?;
    Ok(loop_builder(instance, "LoopBool", queue, value_key))
}

/// Creates a `LoopDouble` node from a code-level queue string (`"1.5;2.5"` or `"{queue_key}"`) and output key name.
pub fn loop_double(
    queue: impl Into<String>,
    value_key: impl Into<String>,
) -> Result<NodeBuilder, Error> {
    let queue = queue.into();
    let value_key = value_key.into();
    let instance = LoopDouble::new(queue.clone(), value_key.clone())?;
    Ok(loop_builder(instance, "LoopDouble", queue, value_key))
}

/// Creates a `LoopString` node from a code-level queue string (`"a;b"` or `"{queue_key}"`) and output key name.
pub fn loop_string(
    queue: impl Into<String>,
    value_key: impl Into<String>,
) -> Result<NodeBuilder, Error> {
    let queue = queue.into();
    let value_key = value_key.into();
    let instance = LoopString::new(queue.clone(), value_key.clone())?;
    Ok(loop_builder(instance, "LoopString", queue, value_key))
}

/// Creates a generic `LoopNode<T>` builder; register it for XML/config with `Factory::register_ports_as::<LoopNode<T>>`.
pub fn loop_node<T>(
    queue: impl Into<String>,
    value_key: impl Into<String>,
) -> Result<NodeBuilder, Error>
where
    T: PortValue + Clone + Send + Sync + 'static,
{
    let queue = queue.into();
    let value_key = value_key.into();
    let instance = LoopNode::<T>::new(queue.clone(), value_key.clone())?;
    Ok(loop_builder(instance, "LoopNode", queue, value_key))
}
