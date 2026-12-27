# playact2

A type-safe behavior tree engine core crate that draws on the runtime semantics of BehaviorTree.CPP v4 and provides abstraction contracts, a runtime, built-in nodes, and a `BTNode` macro re-export.

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2.svg)](https://crates.io/crates/playact2)
[![docs.rs](https://docs.rs/playact2/badge.svg)](https://docs.rs/playact2)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

English | [简体中文](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md)

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) · [Core Abstraction Contracts](https://github.com/hushink/playact2/blob/main/docs/design/milestone-1-abstractions.md)

## Installation and quick start

Prerequisites: Rust 1.95 or newer (edition 2024).

Add the crate from crates.io:

```bash
cargo add playact2
```

Minimal runnable program:

```rust
use playact2::*;

#[derive(BTNode)]
#[node(name = "MoveTo", kind = "action")]
struct MoveTo {
    #[port(input)]
    target: Input<u32>,
    #[port(output)]
    done: Output<bool>,
}

impl Node for MoveTo {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let target = self.target.get(ctx)?;
        self.done.set(ctx, target > 0)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

fn main() -> Result<(), Error> {
    let mut tree = TreeBuilder::new().build(
        seq()
            .named("root")
            .child(node(MoveTo::default()).named("move"))
            .child(always_success().named("done")),
    )?;
    tree.blackboard_mut().set(&Key::<u32>::new("target"), 5)?;

    let state = tree.tick_once()?;
    println!("tick result: {state:?}");
    println!(
        "done = {:?}",
        tree.blackboard().get(&Key::<bool>::new("done"))?
    );
    Ok(())
}
```

Run `cargo run`. Expected output:

```text
tick result: Success
done = Some(true)
```

The same program ships as the `quick_start` example; from a repository checkout run `cargo run -p playact2 --example quick_start`.

## Capabilities overview

- **Core contracts `playact2::api`**: `Node`, `NodeContext`, `Observer`, `Guard`/`Hook`, `Clock`, `Executor`, `Blackboard` (mutations go through the `BlackboardMut` guard returned by `blackboard_mut()`: reads via `Deref`, no `DerefMut`, and every successful mutation emits exactly one `BlackboardChanged`), `Factory`, `TreeLoader`; typed blackboard keys `Key<T>` and strongly typed ports `Input<T>` / `Output<T>` / `InOut<T>`; `PortValue` (with `from_port_json`) and `parse_port_text` (upstream `json:` literal prefix); root/global `@key` equivalence in port pointers, `Blackboard` APIs and built-in blackboard nodes; entry-bound subscriptions (`subscribe_key`/`Input::subscribe` end when the entry is unset/removed); `Status` is separate from the engine-level `NodeState`; optional `serde` feature derives serialization for `Status`/`NodeState`/`TickOutcome`/`NodeKind`/`PortDirection`/`GuardOutcome`/`GuardScope` and ID types.
- **Runtime**: arena + `NodeId`; `TreeBuilder`/`Tree` support `tick_once`, `tick_until_complete`, `halt`, `halt_node`, `tick_seq`; injectable `Clock` (`ManualClock`), `Executor` (`ThreadExecutor`/`ManualExecutor`), and `Observer`; event metadata (timestamps, tick duration), adding and removing observers at runtime, runtime Guard/Hook injection, per-node status subscriptions, tick monitor, snapshots and accessors, `Tree::nodes_by_path`/`nodes_by_kind`/`nodes_where`, `BlackboardSnapshot::get_as`, blackboard backup and restore, interruptible `sleep`/`WakeUpSignal`; closure observers `observer_fn`/`observer_fn_with_meta`/`ObserverFn`.
- **Custom nodes and registration**: `#[derive(BTNode)]` (provided by `playact2-macros` and re-exported by this crate; port field names are validated at compile time); closure nodes `register_simple_action`/`register_simple_condition`/`register_simple_decorator` and the port-enabled `*_with_ports` + `SimplePorts`; `TreeBuilder` closure nodes `action_fn`/`condition_fn`/`decorator_fn` and `FnNode` (supporting `FnMut` per-node state and `.with_halt`); closure Guard/Hook adapters `guard_fn`/`hook_fn`/`before_tick_fn`/`after_tick_fn`/`after_tick_override_fn`/`after_halt_fn`; async closures `async_action_fn`/`AsyncNodeAdapter::from_fns`; `Future` adapters `future_action`/`AsyncNodeAdapter::from_future`/`FutureAction`; control helpers `RunningChild`/`ChildStatusCounts`/`halt_children`/`reset_children`; `register_ports`, `Factory::instantiate_tree_with`, node replacement and unregistration. `#[node(kind = ...)]`, `NodeManifestInfo.kind`, and `Node::kind()` must agree; see Section 4.1 of the Usage Guide for choosing `Action` / `Condition` / `Decorator` / `Control`.
- **Built-in nodes** (see the [Built-in Node Reference](https://github.com/hushink/playact2/blob/main/docs/builtin-nodes.md) for each node's meaning, ports, and usage examples):
  - Composites: `Sequence`, `Fallback`, `ReactiveSequence`, `ReactiveFallback`, `Parallel`, `ParallelAll`, `IfThenElse`, `WhileDoElse`, `Switch2`..`Switch6`, `SequenceWithMemory` (alias `SequenceStar`), `TryCatch`, `Finally`, `ManualSelector`, `AsyncSequence`/`AsyncFallback`, `SubTree`;
  - Decorators and loops: `Inverter`, `ForceSuccess`, `ForceFailure`, `Repeat`, `RetryUntilSuccessful`, `RunOnce`, `KeepRunningUntilFailure`, `Timeout`, `Delay`, `SkipUnlessUpdated`, `WaitValueUpdate`, `LoopInt`/`LoopBool`/`LoopDouble`/`LoopString`, and the generic `LoopNode<T>` for custom `PortValue` element types;
  - Actions, blackboard, and queues: `AlwaysSuccess`, `AlwaysFailure`, `Sleep`, `SetBlackboard`, `UnsetBlackboard`, `WasEntryUpdated`, `SharedQueue`, `PopFromQueue`, `QueueSize`, `ConsumeQueue`.
- **Async and decision/execution separation**: `AsyncNodeAdapter` adapts `AsyncActionNode` into an ordinary node; `CancelToken`, `Task`, `Executor`, `ThreadExecutor`, and `ManualExecutor` support background tasks and deterministic execution in tests.
- **Subtrees and runtime resolution**: `SubTree`, `Factory::register_tree_definition`, `NodeDefKind::SubTreeRef`, optional port remapping, and strict port validation.

## Examples

| Command | Description |
|---|---|
| `cargo run -p playact2 --example quick_start` | Deriving a custom node, blackboard input/output, `seq()` |
| `cargo run -p playact2 --example simple_nodes` | Closure nodes, `SimplePorts`, `{key}` pointers |
| `cargo run -p playact2 --example nested_subtree` | Pure-code three-level nested subtrees (`SubTreeRef`), model default ports, layer-by-layer remapping |
| `cargo run -p playact2 --example closure_nodes` | `action_fn`/`condition_fn`/`decorator_fn`, `FnNode`, closure Guard/Hook, async closure node |
| `cargo run -p playact2 --example composite_nodes` | Sequence/Fallback/ReactiveSequence/Parallel/ParallelAll/Switch2/IfThenElse/WhileDoElse |
| `cargo run -p playact2 --example decorator_nodes` | Inverter/ForceSuccess/ForceFailure/Repeat/RetryUntilSuccessful/RunOnce/Timeout/Delay/Finally/ManualSelector |
| `cargo run -p playact2 --example runtime_features` | Injected clock, observers, runtime Guard/Hook, snapshot/backup restore, interruptible sleep |
| `cargo run -p playact2 --example battle_commander` | Game battle command case: `ReactiveFallback` priority AI and turn-based combat |
| `cargo run -p playact2 --example decision_execution_split` | Decision/execution separation: long-running/delayed tasks, preemption, and cooperative cancellation |
| `cargo run -p playact2 --example simple_async_decision` | Minimal non-blocking tick loop: background `ThreadExecutor` task, `async_action_fn` polling, and blackboard-driven decision/execution separation |
| `cargo run -p playact2 --example tokio_decision_execution` | Safe tokio decision/execution separation: injected runtime `Handle`, generation-tagged channel results, cancellation, and paused-time deterministic test |

## Documentation

- [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md): custom nodes, runtime, composites/decorators/Loop/subtrees, XML/config, scripts, monitoring, logging, cases, and FAQ.
- [Built-in Node Reference](https://github.com/hushink/playact2/blob/main/docs/builtin-nodes.md): meaning/semantics, ports, combinators, and usage examples for every built-in node.
- Design documents: [Core Abstractions](https://github.com/hushink/playact2/blob/main/docs/design/milestone-1-abstractions.md), [Advanced Built-in Nodes](https://github.com/hushink/playact2/blob/main/docs/design/advanced-nodes.md), [Extra Control Nodes](https://github.com/hushink/playact2/blob/main/docs/design/extra-control-nodes.md), [Finally](https://github.com/hushink/playact2/blob/main/docs/design/finally.md), [Loop Nodes](https://github.com/hushink/playact2/blob/main/docs/design/loop-nodes.md), [Queue Nodes](https://github.com/hushink/playact2/blob/main/docs/design/queue-nodes.md), [Blackboard Actions](https://github.com/hushink/playact2/blob/main/docs/design/blackboard-actions.md), [Pre/Post Conditions](https://github.com/hushink/playact2/blob/main/docs/design/conditions.md), [Async Adapter](https://github.com/hushink/playact2/blob/main/docs/design/async-adapter.md), [Runtime Injection](https://github.com/hushink/playact2/blob/main/docs/design/runtime-injection.md), [SubTreeRef](https://github.com/hushink/playact2/blob/main/docs/design/subtree-runtime.md), [TestNode](https://github.com/hushink/playact2/blob/main/docs/design/test-node.md).

## Compatibility and license

Requires Rust 1.95 or newer (edition 2024). The core runtime has no third-party dependencies by default (apart from the `playact2-macros` proc-macro build dependency). Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
