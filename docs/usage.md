# playact2 Usage Guide

English | [简体中文](usage.zh-CN.md)

This guide is for developers integrating `playact2` for the first time. It introduces the common APIs in the order “minimal runnable → custom nodes → composite/decorator/subtree → runtime capabilities →
formats/scripts/monitoring/logging → game battle case”. Every section includes runnable example code;
full source is located in each crate's `examples/` directory.

- For design and protocol details, see [`docs/design/`](design/)
- For every built-in node's meaning, ports, and usage examples, see the [Built-in Node Reference](builtin-nodes.md)
- For cross-validation against upstream v4.11.2 official examples, see [`docs/design/upstream-examples-cross-validation.md`](design/upstream-examples-cross-validation.md)
- For example run commands, see the [Example List](#17-example-list) at the end
- Project README: [`README.md`](../README.md)

## Table of Contents

1. [Installation and Crate Selection](#1-installation-and-crate-selection)
2. [Core Concepts](#2-core-concepts)
3. [Minimal Runnable Example](#3-minimal-runnable-example)
4. [Defining and Registering Nodes](#4-defining-and-registering-nodes)
5. [Runtime Capabilities](#5-runtime-capabilities)
6. [Composite Nodes (Control) Usage Examples](#6-composite-nodes-control-usage-examples)
7. [Decorator Nodes and Loop Usage Examples](#7-decorator-nodes-and-loop-usage-examples)
8. [Action, Condition, Blackboard, and Queue Nodes](#8-action-condition-blackboard-and-queue-nodes)
9. [XML Loading and Writing](#9-xml-loading-and-writing)
10. [Config Formats (JSON / YAML / TOML / RON)](#10-config-formats-json--yaml--toml--ron)
11. [SubTree Usage Examples](#11-subtree-usage-examples)
12. [Scripting Engine and Script Nodes](#12-scripting-engine-and-script-nodes)
13. [Monitor Protocol (WebSocket + JSON)](#13-monitor-protocol-websocket--json)
14. [Logging, Audit, Statistics, and Replay](#14-logging-audit-statistics-and-replay)
15. [Game Battle Command Use Case](#15-game-battle-command-use-case)
16. [Decision and Execution Separation (Long-Running and Delayed Tasks)](#16-decision-and-execution-separation-long-running-and-delayed-tasks)
17. [Example List](#17-example-list)
18. [FAQ and Current Boundaries](#18-faq-and-current-boundaries)

## 1. Installation and Crate Selection

Responsibilities of each crate in the workspace:

| crate | When to use |
|---|---|
| `playact2` | Core engine, built-in nodes, `#[derive(BTNode)]`, runtime, and blackboard; the core runtime has no third-party dependencies (except proc-macro dependencies) |
| `playact2-xml` | Read and write BT.CPP v4 compatible XML |
| `playact2-config` | Read and write JSON / YAML / TOML / RON tree definitions |
| `playact2-script` | Script expressions, script nodes, script pre/post-conditions, `TestNode` |
| `playact2-monitor` | Built-in monitoring protocol (WebSocket + JSON, `protocol_version = 1`), including multi-tree selection |
| `playact2-tokio` | Optional tokio bridge node (`tokio_task` / `tokio_action`): explicit runtime `Handle`, generation-guarded progress, cancellation |
| `playact2-runtime-xml` | Live runtime tree XML observer (`RuntimeXmlObserver`) and loadable definition export |
| `playact2-lint` | XML linter (`lint_xml` / `Linter` + CLI) with semantic, structural, and style diagnostics |
| `playact2-logger` | JSON Lines event logs, statistics observer, audit/replay, and optional SQLite logger |
| `playact2-visualizer-multi` | Multi-tree/multi-instance browser visualizer (`MultiTreeVisualizer`, single WebSocket server) |
| `playact2-testkit` | Deterministic test harness (`TestTree`, manual clock/executor, scripted nodes, assertions) |
| `playact2-metrics` | Prometheus-style metrics observer and exporter |
| `playact2-watch` | Polling file watcher and hot-reload helper for XML/config definitions |

Add them to your business crate's `Cargo.toml` as needed (local development example):

```toml
[dependencies]
playact2 = { path = "crates/playact2" }
# Add as needed:
# playact2-xml = { path = "crates/playact2-xml" }
# playact2-config = { path = "crates/playact2-config" }
# playact2-script = { path = "crates/playact2-script" }
# playact2-monitor = { path = "crates/playact2-monitor" }
# playact2-logger = { path = "crates/playact2-logger" }
# playact2-visualizer-multi = { path = "crates/playact2-visualizer-multi" }

# Optional: enable SqliteLogger (rusqlite is not included by default, keeping it lightweight)
# playact2-logger = { path = "crates/playact2-logger", features = ["sqlite"] }
```

## 2. Core Concepts

- **`Status` and `NodeState`**:
  - `Status { Success, Failure, Running, Skipped }` is the return value of a node's `tick()`;
  - `NodeState` additionally includes `Idle`, used for runtime state recording, snapshots, and observer events.
- **`Blackboard` + `Key<T>`**: typed key-value storage; `Key<T>` guarantees type consistency for reads and writes at both compile time and runtime,
  and every write maintains `sequence_id` and notifies subscribers.
- **Ports**: nodes declare `Input<T>` / `Output<T>` / `InOut<T>`; values come from literals, defaults, or `{key}` blackboard pointers.
- **`NodeContext`**: the context during a node tick; provides blackboard access, `tick_child`/`halt_child`,
  injected `Clock`/`Executor`, event notification (`notify`), and the current `tick_seq()`.
- **`NodeBuilder` / `TreeBuilder`**: `node(...)` and combinator helper functions (`seq()`, `fallback()`, `sleep(50)`, etc.)
  return a `NodeBuilder`, which is passed to `TreeBuilder` to validate the structure and build a `Tree`.
- **`TreeDefinition` / `TreeDocument` / `Factory`**: tree definitions and node registry decoupled from runtime instances,
  used by XML/config loading, multi-tree documents, and runtime subtree resolution.
- **`Tree`**: a runtime instance stored as an arena + `NodeId`; provides tick/halt, observers, runtime Guards/Hooks,
  snapshots, backup and restore, interruptible sleep, and audit metadata.

Core APIs uniformly return `Result<_, Error>` / `NodeError` and do not panic.

## 3. Minimal Runnable Example

Full source: [`crates/playact2/examples/quick_start.rs`](../crates/playact2/examples/quick_start.rs)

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
    assert_eq!(tree.tick_once()?, NodeState::Success);
    assert_eq!(tree.blackboard().get(&Key::<bool>::new("done"))?, Some(true));
    Ok(())
}
```

Key points:

- `#[derive(BTNode)]` generates `Default`, `NodeManifest`, and `FromPortValues`; port names default to field names.
- A port's blackboard key defaults to the port name (`Input<u32>` corresponds to `Key::<u32>::new("target")`).
- The input port of `MoveTo::default()` is required; the example writes `target` first and then ticks.

## 4. Defining and Registering Nodes

### 4.1 Choosing `NodeKind` for Custom Nodes

Every custom node declares `NodeKind` in two places that must agree:

- **Runtime**: `Node::kind(&self)` (or `FnNode::new(kind, ...)` / `action_fn` / `condition_fn` / `decorator_fn`);
- **Manifest / registration**: `#[node(kind = "action|condition|control|decorator")]` with `#[derive(BTNode)]`, or `NodeManifestInfo::new(name, kind, ports)` when registering manually / via closure helpers.

`Node::kind()` drives the engine's default `validate_children` check, node-kind metadata in `TreeSnapshot` / `TreeMetadataSnapshot`, `Tree::nodes_by_kind`, observer/monitor/runtime-XML data, and graph/visualizer rendering. The manifest `kind` is what `Factory::node_models()` and XML `<TreeNodesModel>` export report. Keeping them consistent avoids model/UI mismatches and surprising child-count errors.

| Kind | Default children | Intended role | Typical examples |
|---|---|---|---|
| `NodeKind::Action` | 0 | Leaf that performs work, changes blackboard/state, or runs a task. May return `Running` while in progress and must implement `halt` if it can stay `Running`. | `Sleep`, `SetBlackboard`, custom `MoveTo`, `OpenDoor` |
| `NodeKind::Condition` | 0 | Leaf that checks a predicate / blackboard / state. Prefer read-only (no side effects) and `Success` / `Failure` within a tick. For reusable pre-tick checks that can short-circuit, prefer `Guard` or script `_failureIf` / `_skipIf` / `_while`. | custom `IsBatteryOK`, `CheckDoorOpen`, script conditions (`ScriptCondition`) |
| `NodeKind::Decorator` | exactly 1 | Wraps one child and controls whether / when / how many times it ticks. Must forward `halt` to the child and reset/halt it as needed. | `Inverter`, `ForceSuccess`, `Repeat`, `RetryUntilSuccessful`, `Timeout`, `Delay`, `RunOnce`, `Loop*`, `SubTree` |
| `NodeKind::Control` | at least 1 (override `validate_children` for stricter arity) | Coordinates multiple children: chooses which child ticks, combines results, and manages child halt/reset. | `Sequence`, `Fallback`, `ReactiveSequence`, `Parallel`, `IfThenElse`, `Switch2..6`, `TryCatch`, `Finally` |

Decision guide:

1. **No children, performs an effect / changes blackboard / returns a task result** → `Action`.
2. **No children, answers a boolean/check question without side effects** → `Condition`.
3. **Exactly one child and transforms, delays, repeats, or conditionally gates it** → `Decorator`.
4. **Multiple children and selects/coordinates their order or concurrency** → `Control`.

Additional rules:

- `#[derive(BTNode)]` generates `NodeManifest`, `Default`, and `FromPortValues`; it does **not** implement `Node`, so you still write `fn kind(&self) -> NodeKind` yourself. Use the same value as `#[node(kind = "...")]` (`"action"` ↔ `NodeKind::Action`, `"condition"` ↔ `Condition`, `"decorator"` ↔ `Decorator`, `"control"` ↔ `Control`).
- Simple registration helpers choose the kind for you: `register_simple_action` / `action_fn` → `Action`; `register_simple_condition` / `condition_fn` → `Condition`; `register_simple_decorator` / `decorator_fn` → `Decorator`. `FnNode::new(kind, ...)` accepts any kind; for `Decorator` / `Control` the tick closure must call `ctx.tick_child(...)` itself, and the default `halt` halts one child for `Decorator` and all children for `Control`.
- `Action` and `Condition` are leaf kinds (0 children); `Decorator` requires exactly 1 child; `Control` defaults to at least 1 child. Override `validate_children` for stricter `Control` arity (for example `IfThenElse` 2 or 3, `Finally` exactly 2, `SwitchN` N+1).
- The category marker traits (`ControlNode`, `DecoratorNode`, `LeafNode`, `ActionNode`, `ConditionNode`) are optional conventions; they must agree with `Node::kind()` and the manifest `kind`. They do not replace `Node::kind()`.
- `WasEntryUpdated` is registered as `NodeKind::Action` in this crate even though it returns `Success` / `Failure`; `ScriptConditionNode` uses `Condition` and `PreconditionNode` uses `Decorator`.
- Avoid returning `Running` from `NodeKind::Condition` unless deliberately modeling an asynchronous predicate; if you do, document it and implement `halt` like an action.

### 4.2 Derive-Macro Nodes (Recommended)

```rust
#[derive(BTNode)]
#[node(name = "ReadBattery", kind = "condition", description = "读取电量并判断阈值")]
struct ReadBattery {
    #[port(input)]
    threshold: Input<i64>,
    #[port(input, required = false, default = "100")]
    max_level: Input<i64>,
    #[port(output)]
    ok: Output<bool>,
}
```

- `kind` can be `action`, `condition`, `decorator`, or `control`.
- `Input<T>`: `get(ctx)` (required; errors if missing), `get_optional(ctx)`; can be configured with `.optional()` / `.with_default(...)`.
- `Output<T>` / `InOut<T>`: `set(ctx, value)` writes to the blackboard and emits a `BlackboardChanged` observer event; `InOut<T>::modify(ctx, |value| ...)` reads (or uses the default) → mutates via closure → writes back and emits the event.
- Scalar ports (`i32`/`i64`/`u64`/`usize`/`f64`/`bool`/`String`) support literals
  and `{key}` blackboard pointers during XML/config/port resolution; in subtree port mappings, `=`/`{=}` means mapping to a port with the same name.
- `#[port(input|inout, default = "...")]` defaults may also be blackboard pointers: `default = "{point}"` reads blackboard key `point` when the port is omitted, and `default = "{=}"` reads the port's own key; explicit port literals/pointers override the default pointer. Hand-written nodes get the same rules via manifest `PortManifest::default_value("{key}")` + `configure_input`.
- Custom types can derive or implement `PortValue` (`from_port_str` / `to_port_str`) and work with
  `PortManifest::convertible::<T>`.
- Register via `Factory::register_ports::<T>()` or `Factory::register::<T>()` to instantiate from XML/config by node name.

### 4.3 Hand-Written Node Implementation (No Macro)

```rust
struct AlwaysLog;

impl Node for AlwaysLog {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        println!("tick #{} at {}", ctx.tick_seq(), ctx.full_path());
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}
```

Control/decorator nodes can override `validate_children(&self, count) -> Result<(), BuildError>` for structural validation.

### 4.4 Closure/Simple Nodes

```rust
let mut factory = Factory::new();
factory.register_builtins()?;

factory.register_simple_action("IncCounter", |ctx| {
    let current = ctx.blackboard().get(&Key::<i64>::new("counter"))?.unwrap_or(0);
    ctx.blackboard_mut().set(&Key::<i64>::new("counter"), current + 1)?;
    Ok(Status::Success)
})?;

factory.register_simple_condition("IsReady", |ctx| {
    let ready = ctx.blackboard().get(&Key::<bool>::new("ready"))?.unwrap_or(false);
    Ok(if ready { Status::Success } else { Status::Failure })
})?;

factory.register_simple_decorator("InvertStatus", |status, _ctx| {
    Ok(match status {
        Status::Success => Status::Failure,
        Status::Failure => Status::Success,
        other => other,
    })
})?;
```

When ports (including `{key}` pointers) are needed, use `*_with_ports` + `SimplePorts`:

```rust
const ACTION_PORTS: &[PortManifest] = &[
    PortManifest::convertible::<i32>("delta", PortDirection::Input),
    PortManifest::convertible::<i32>("out", PortDirection::Output),
];

factory.register_simple_action_with_ports(
    NodeManifestInfo::new("Adder", NodeKind::Action, ACTION_PORTS),
    |ctx, ports| {
        let delta: i32 = ports.get(ctx, "delta")?;
        let current = ctx.blackboard().get(&Key::<i32>::new("result"))?.unwrap_or(0);
        ports.set(ctx, "out", current + delta)?;
        Ok(Status::Success)
    },
)?;
```

Full source: [`crates/playact2/examples/simple_nodes.rs`](../crates/playact2/examples/simple_nodes.rs)

Closure nodes can also be used directly in `TreeBuilder` (`FnMut` closures can capture per-node mutable state without `Arc<Mutex>`):

```rust
let mut tree = TreeBuilder::new().build(
    seq()
        .named("root")
        .child(action_fn("increment", |ctx| {
            let count = ctx.blackboard().get(&Key::<u64>::new("count"))?.unwrap_or(0) + 1;
            ctx.blackboard_mut().set(&Key::<u64>::new("count"), count)?;
            Ok(Status::Success)
        }))
        .child(condition_fn("done", |ctx| {
            let count = ctx.blackboard().get(&Key::<u64>::new("count"))?.unwrap_or(0);
            Ok(if count >= 2 { Status::Success } else { Status::Failure })
        })),
)?;
```

- `action_fn(name, closure)` / `condition_fn(name, closure)` / `decorator_fn(name, closure)`: the `decorator_fn` closure receives the child `Status`, ticks the child automatically, and its default halt halts the child;
- `FnNode::action` / `FnNode::condition` / `FnNode::new(kind, closure)` are the underlying wrappers; add a custom halt with `.with_halt(closure)`;
- For Factory/XML instantiation with per-instance state, construct a fresh `FnNode` inside the `register_builder` closure:
  ```rust
  factory.register_builder(
      NodeManifestInfo::new("Counter", NodeKind::Action, &[]),
      || {
          let mut count = 0u64;
          Ok(Box::new(FnNode::action(move |ctx| {
              count += 1;
              ctx.blackboard_mut().set(&Key::<u64>::new("count"), count)?;
              Ok(Status::Success)
          })) as Box<dyn Node>)
      },
  )?;
  ```
- Runtime Guard/Hook closures: `guard_fn(GuardScope, |ctx| ...)`, `before_tick_fn` / `after_tick_fn` / `after_tick_override_fn` / `after_halt_fn` (returning `Box<dyn Hook>`), or compose with `hook_fn().before_tick(...).after_tick(...).after_halt(...)`;
- Async closure nodes: `async_action_fn(start, poll, cancel)` or `AsyncNodeAdapter::from_fns(start, poll, cancel)`, with the same polling/cancellation semantics as `AsyncActionNode`.

Full example: [`crates/playact2/examples/closure_nodes.rs`](../crates/playact2/examples/closure_nodes.rs) (`cargo run -p playact2 --example closure_nodes`).

### 4.5 Instantiating from Definitions

```rust
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Sequence")
        .with_child(NodeDef::new("Adder").with_port("delta", "5")),
);
let mut tree = factory.instantiate_tree(&def)?;

// Inject clock/executor/observer/blackboard:
let mut tree = factory.instantiate_tree_with(&def, |builder| {
    builder
        .with_clock(Box::new(clock.clone()))
        .with_observer(Box::new(my_observer))
        .with_blackboard(bb)
})?;
```

`Factory` also provides:

- `register_ports_as::<T>("CustomName")`: custom registration name;
- `register_builder(manifest, || Ok(Box::new(node)))`: fully custom instantiation;
- `registered_names()` / `manifest(name)` / `unregister(name)`: registry queries and unregistration;
- `add_node_substitution` / `add_node_type_substitution` / `clear_node_substitutions`: node substitution rules;
- `register_tree_definition` / `tree_definition` / `tree_definition_ids` / `unregister_tree_definition`:
  runtime subtree definition registration; `set_runtime_subtree_remapping(true)` enables port remapping, and `set_strict_subtree_ports(true)`
  validates required model ports.

## 5. Runtime Capabilities

Full source: [`crates/playact2/examples/runtime_features.rs`](../crates/playact2/examples/runtime_features.rs)

### 5.1 tick / halt and Blackboard Operations

```rust
let state = tree.tick_once()?;          // Single tick, returns the root node's NodeState
tree.halt()?;                           // Halt the entire tree
tree.halt_node(node_id)?;               // Halt the specified node and its subtree
let seq = tree.tick_seq();              // Sequence number of executed ticks
tree.set_blackboard(&Key::<i32>::new("x"), 1)?; // Write and emit a blackboard event
tree.unset_blackboard("x");             // Remove the entry and emit a Removed event
```

`Tree` also provides `tick_until_complete`, `remove_blackboard`, `copy_blackboard_entry`,
`clear_blackboard`, and `last_tick_duration`.

Blackboard entry subscription (covers all write paths, including `blackboard_mut()`):

```rust
let _sub = tree.blackboard().subscribe_key(&Key::<i32>::new("hp"), |value| {
    println!("hp updated: {value:?}");
});
```

Guarded blackboard writes: `Tree::blackboard_mut()` and `NodeContext::blackboard_mut()` return a `BlackboardMut<'_>` guard:

```rust
let mut bb: BlackboardMut<'_> = tree.blackboard_mut();
let current = bb.get(&Key::<i32>::new("hp"))?; // reads via Deref<Target = Blackboard>
bb.set(&Key::<i32>::new("hp"), 4)?;            // emits one BlackboardChanged(Written) event
bb.unset("hp");                                 // emits one BlackboardChanged(Removed) event when present
```

- Successful mutations through `BlackboardMut` (`set`, `set_view`, `remove`, `unset`, `clear`, `copy_entry`) emit exactly one `ObserverEvent::BlackboardChanged` synchronously (canonical key; type mismatches and no-op removals emit nothing). `BlackboardMut` intentionally has no `DerefMut`, so tree/node code has no silent write path.
- Ports (`Output`/`InOut::set`), `SetBlackboard`/`UnsetBlackboard`, script writes, monitor online edits, and `Tree::set_blackboard` / `remove_blackboard` / `unset_blackboard` / `copy_blackboard_entry` / `clear_blackboard` / `restore_blackboard` all delegate to this guard.
- Standalone blackboards and custom `NodeContext` implementations can use `BlackboardMut::untracked(&mut blackboard)` (no observer events) or `BlackboardMut::tracked(&mut blackboard, &mut observers, clock.as_ref(), started_at)`.
- Do not emit `BlackboardChanged` manually via `NodeContext::notify`: the guarded write already emitted it and a manual notification duplicates the event. `Blackboard::subscribe_entry` / `subscribe_key` listeners keep firing for all guarded writes.

### 5.2 Observers and Engine Clock Metadata

```rust
struct AuditObserver {
    events: Vec<String>,
}

impl Observer for AuditObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        self.events.push(format!("{event:?}"));
    }

    fn on_event_with_meta(&mut self, event: &ObserverEvent, meta: &EventMeta) {
        if let ObserverEvent::NodeStateChanged(change) = event {
            self.events.push(format!(
                "node {} {:?} -> {:?} at {:?}",
                change.node.raw(),
                change.old,
                change.new,
                meta.elapsed
            ));
        }
        if let ObserverEvent::TreeTickFinished { sequence, root_state } = event {
            println!(
                "tick {sequence} finished: {root_state:?}, duration={:?}",
                meta.tick_duration.unwrap_or_default()
            );
        }
    }

    fn on_tree_snapshot(&mut self, snapshot: &TreeSnapshot) {
        println!("tree has {} nodes", snapshot.nodes.len());
    }
}
```

- `EventMeta { timestamp, elapsed, tick_duration }` is generated from the injected clock; `TreeTickFinished` carries the root tick duration.
- `TreeBuilder::with_observer` can be called multiple times; `Tree::add_observer` / `remove_observer` support adding and removing observers at runtime.
- `on_event` remains compatible with older implementations; `on_event_with_meta` forwards to `on_event` by default.
- `ObserverEvent::BlackboardChanged(BlackboardChange { key, kind })` is emitted automatically by guarded blackboard writes (see 5.1): `kind` is `Written(ValueView)` or `Removed`; keys are canonicalized (`@key` → `key`); failed or no-op writes emit nothing; all write paths share this single emission point.
- `Observer::on_tree_structure(&TreeMetadataSnapshot)` receives static structure metadata (tree ID, per-node `registration_name`, raw `ports`, `children`) at build, runtime `add_observer`, and `broadcast_tree_snapshot`; `Tree::tree_metadata_snapshot()` exposes the same data. Use it together with `TreeSnapshot` / events for live XML or tooling. The `playact2-runtime-xml` crate provides `RuntimeXmlObserver` (`render_xml()` for live BT-shaped XML with `_state`/`_id` attributes, `tree_definition()` / `render_definition_xml()` for loadable XML).
- `Observer::wants_port_values()` / `on_port_values(&TreePortValuesSnapshot)` opt in to capturing resolved, strongly typed port values (`ResolvedPortValue { node, port, key, direction, type_name, value, source, tick_seq }`) read or written through `Input`/`Output`/`InOut` during each tick. Capture is off by default (no clone/allocation unless an observer returns `true`). `port` is the logical port declaration name (preserved across `{key}` pointer remapping), `key` is the bound blackboard key, and `source` is `Blackboard` / `Default` / `Written`; each tick reports the last access per `(node, port)` (including error-tick paths).
- `Observer::on_blackboard_snapshot(&BlackboardSnapshot)` receives the current blackboard snapshot at build, runtime `add_observer`, and `broadcast_tree_snapshot`; `Observer::on_script_breakpoint(node, line, column)` receives script checkpoints (default no-op, returning `Err` aborts the script; `MonitorObserver` uses it to pause on `script_line` breakpoints). `NodeContext::script_breakpoint(line, column)` is the default-no-op hook script adapters call.

### 5.3 Runtime Guard / Hook

```rust
struct SkipWhenPaused;
impl Guard for SkipWhenPaused {
    fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        let paused = ctx
            .blackboard()
            .get(&Key::<bool>::new("paused"))?
            .unwrap_or(false);
        Ok(if paused { GuardOutcome::Skip } else { GuardOutcome::Continue })
    }
}

struct SuccessOverride;
impl Hook for SuccessOverride {
    fn after_tick_with_duration(
        &mut self,
        _ctx: &mut dyn NodeContext,
        status: Status,
        duration: std::time::Duration,
    ) -> Result<Option<Status>, NodeError> {
        println!("node took {duration:?}");
        Ok(Some(if status == Status::Failure { Status::Success } else { status }))
    }
}

let guard_id = tree.add_guard_with_id(root, Box::new(SkipWhenPaused))?;
let hook_id = tree.add_hook_with_id(root, Box::new(SuccessOverride))?;
tree.remove_guard(root, guard_id)?;
tree.remove_hook(root, hook_id)?;
```

- `GuardOutcome::{Continue, Skip, Failure, Success}`; `GuardScope::{Always, ActivationOnly}`.
- `Hook` callbacks: `before_tick`, `after_tick`, `after_tick_override`, `after_tick_with_duration`, `after_halt`.
- Build-time APIs `NodeBuilder::with_guard(...)` / `with_hook(...)` are also available; `clear_guards` / `clear_hooks` clear them in batches.

#### Lifecycle Hook Recipes (`onStart` / `onRunning` / `onSuccess` / `onFailure` / `onHalted`)

`playact2` intentionally does not add separate `on_*` methods to `Node` or `HookFn`; the orthogonal `Guard` / `Hook` primitives already cover these lifecycle points (and the script layer provides matching attributes):

| Upstream concept | Code-level recipe | Notes |
|---|---|---|
| `onStart` | `guard_fn(GuardScope::ActivationOnly, \|_ctx\| { /* side effect */ Ok(GuardOutcome::Continue) })` | Runs once per activation when the node was not already `Running`, after earlier guards pass and before `before_tick` / `tick`; skipped if an earlier guard short-circuits. Script equivalent: `_onStart`. |
| `onRunning` (every tick returning `Running`) | `.after_tick(\|_ctx, status\| if status == Status::Running { /* ... */ Ok(()) } else { Ok(()) })` | Runs after `node.tick()` returns `Running` on every running tick. |
| `onRunning` (check every tick, including pre-tick) | `guard_fn(GuardScope::Always, ...)` | Script equivalent: `_while`; returning `Skip` while running halts the node and triggers `after_halt` / `_onHalted`. |
| Entered `Running` state | `Tree::subscribe_status_change` or `ObserverEvent::NodeStateChanged` | Fires on state transitions (for example `Idle -> Running`), not on every running tick. |
| `onSuccess` / `onFailure` | `.after_tick(\|_ctx, status\| match status { Status::Success => ..., Status::Failure => ..., _ => ... })` | Also runs for guard short-circuits that produce `Success` / `Failure`; script equivalents: `_onSuccess` / `_onFailure` / `_post`. |
| `onHalted` | `.after_halt(\|_ctx\| ...)` | Runs after a running node is successfully halted; script equivalent: `_onHalted`. |
| Post-tick override / duration | `after_tick_override` / `after_tick_with_duration` | Status overriding and tick-duration reporting. |

```rust
use playact2::*;

let guard = guard_fn(GuardScope::ActivationOnly, |_ctx| {
    // onStart: once per activation, after other guards pass
    Ok(GuardOutcome::Continue)
});
let hook = hook_fn()
    .after_tick(|_ctx, status| {
        match status {
            Status::Running => { /* onRunning: each tick returning Running */ }
            Status::Success => { /* onSuccess */ }
            Status::Failure => { /* onFailure */ }
            Status::Skipped => {}
        }
        Ok(())
    })
    .after_halt(|_ctx| {
        // onHalted
        Ok(())
    });

let tree = TreeBuilder::new().build(
    node(MyNode::new())
        .with_guard(guard)
        .with_hook(Box::new(hook)),
)?;
```

`Guard` runs before `Hook::before_tick`; `Hook::after_tick` runs after `node.tick()` (or after a guard short-circuits with `Success` / `Failure`); `after_halt` runs on successful halt. A `Skip` guard short-circuit does not run `after_tick` hooks. Upstream 4.11 has no separate `_onRunning` XML attribute: use `_while` for per-tick conditions or a Rust hook for running callbacks.

### 5.4 Per-Node Subscription and Tick Monitoring

```rust
let subscription = tree.subscribe_status_change(child_id, |change, meta| {
    println!(
        "node {}: {:?} -> {:?} (+{:?})",
        change.node.raw(),
        change.old,
        change.new,
        meta.elapsed
    );
})?;
// No further callbacks after subscription.cancel() or drop(subscription)

tree.set_tick_monitor_callback(child_id, |info: &TickMonitorInfo| {
    println!(
        "node {} ticked {:?} in {:?}",
        info.node.raw(),
        info.status,
        info.duration
    );
})?;
```

### 5.5 Snapshots, Visitors, and Backup/Restore

```rust
let tree_snapshot = tree.tree_snapshot();
let bb_snapshot = tree.blackboard_snapshot();
tree.apply_visitor(|node| {
    println!("{} {:?} -> {:?}", node.full_path, node.kind, node.state);
});

let backup = tree.blackboard_backup();
tree.set_blackboard(&Key::<i32>::new("x"), 99)?;
tree.restore_blackboard(&backup); // Notifies observers in key order
```

### 5.6 Interruptible Sleep / Wake-up Signal / Injected Clock

```rust
let signal = tree.wake_up_signal();
std::thread::spawn(move || {
    std::thread::sleep(std::time::Duration::from_millis(10));
    signal.emit();
});
let woken = tree.sleep(std::time::Duration::from_secs(1)); // true = signal received, false = timeout
assert!(woken);
```

```rust
let clock = ManualClock::new();
let mut tree = TreeBuilder::new()
    .with_clock(Box::new(clock.clone()))
    .build(sleep(50))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
clock.advance(std::time::Duration::from_millis(50));
assert_eq!(tree.tick_once()?, NodeState::Success);
```

- You can also inject `ManualExecutor`/a custom `Executor`; `AsyncNodeAdapter` wraps an `AsyncActionNode`
  as a regular `Node` (see [async-adapter.md](design/async-adapter.md)).
- `Tree::emit_wake_up_signal()` wakes the tree directly; a pre-emitted signal is consumed immediately by the next `sleep`.

## 6. Composite Nodes (Control) Usage Examples

Full runnable source: [`crates/playact2/examples/composite_nodes.rs`](../crates/playact2/examples/composite_nodes.rs)

### 6.1 Sequence / Fallback

```rust
// Succeeds only if all children succeed; stops immediately and returns Failure on the first failure
let tree = seq()
    .named("root")
    .child(node(LoadConfig))
    .child(node(Connect))
    .child(node(StartService));

// Tries children in order until one succeeds; returns Failure only if all fail
let tree = fallback()
    .named("connect")
    .child(node(TryPrimaryServer))
    .child(node(TryBackupServer))
    .child(node(UseOfflineMode));
```

### 6.2 ReactiveSequence / ReactiveFallback

```rust
// Re-evaluates conditions from the start on every tick; a failing condition halts subsequent children that were Running
let tree = reactive_seq()
    .named("safe_move")
    .child(node(BatteryOK))
    .child(node(MoveBase));

// Re-selects the first succeeding/running branch on every tick (useful for emergency interruption priorities)
let tree = reactive_fallback()
    .named("behavior")
    .child(node(EmergencyStop))
    .child(node(AvoidObstacle))
    .child(node(FollowPath));
```

Difference from a regular `Sequence`: in `Sequence`, a condition that has already succeeded is not re-executed on subsequent ticks;
`ReactiveSequence` re-checks it on every tick.

### 6.3 Parallel / ParallelAll

```rust
// success_count/failure_count support negative indices: -1 means the total number of children
// Succeeds when any 2 children succeed; failure threshold is 2
let tree = parallel(2, 2)
    .named("parallel")
    .child(node(CheckSensorA))
    .child(node(CheckSensorB))
    .child(node(CheckSensorC));

// Waits for all children to finish, then decides based on the maximum failure count
let tree = parallel_all(1)
    .named("load_all")
    .child(node(LoadA))
    .child(node(LoadB));
```

### 6.4 Switch2..Switch6 / IfThenElse / WhileDoElse

```rust
// Switch2 requires 3 children in order: case_1 branch, case_2 branch, default branch.
// The switch2() builder reads the default blackboard keys `variable`, `case_1`, `case_2` (all String).
let mut bb = Blackboard::new();
bb.set(&Key::<String>::new("case_1"), "manual".into())?;
bb.set(&Key::<String>::new("case_2"), "auto".into())?;
bb.set(&Key::<String>::new("variable"), "auto".into())?;
let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(
        switch2()
            .named("mode_switch")
            .child(node(RunManualMode))
            .child(node(RunAutoMode))
            .child(node(RunDefaultMode)),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// Custom ports: use TreeDefinition/NodeDef or XML; children are case_1..case_N, default.
let mut factory = Factory::new();
factory.register_builtins()?;
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Switch3")
        .with_port("variable", "{mode}")
        .with_port("case_1", "alpha")
        .with_port("case_2", "beta")
        .with_port("case_3", "gamma")
        .with_child(NodeDef::new("AlwaysFailure")) // case_1
        .with_child(NodeDef::new("AlwaysSuccess")) // case_2
        .with_child(NodeDef::new("AlwaysFailure")) // case_3
        .with_child(NodeDef::new("AlwaysFailure")), // default
);
let mut bb = Blackboard::new();
bb.set(&Key::<String>::new("mode"), "beta".into())?;
let mut tree = factory.instantiate_tree_with(&def, |b| b.with_blackboard(bb))?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// Enum names compare through the factory EnumTable; ScriptEnums implements it.
// (`factory.register_script_nodes(Some(enums))` also sets this table automatically.)
use std::sync::Arc;
use playact2_script::ScriptEnums;
let enums = Arc::new(
    ScriptEnums::new()
        .with_enum("MANUAL", 1)
        .with_enum("AUTO", 2),
);
factory.set_enum_table(Arc::clone(&enums));
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Switch2")
        .with_port("variable", "AUTO") // enum name -> 2
        .with_port("case_1", "MANUAL")
        .with_port("case_2", "2") // numeric string -> 2
        .with_child(NodeDef::new("AlwaysFailure"))
        .with_child(NodeDef::new("AlwaysSuccess"))
        .with_child(NodeDef::new("AlwaysFailure")),
);
let mut tree = factory.instantiate_tree(&def)?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// XML equivalent:
// <Switch2 variable="AUTO" case_1="MANUAL" case_2="2">
//   <AlwaysFailure/><AlwaysSuccess/><AlwaysFailure/>
// </Switch2>
// Direct construction with a per-node enum table:
// let switch = Switch2::from_port_values(&[
//     PortValueDef { port: "variable".into(), value: "AUTO".into() },
//     PortValueDef { port: "case_1".into(), value: "2".into() },
// ])?.with_enums(Arc::clone(&enums));

// IfThenElse: 2 or 3 children (condition, then, [else])
let tree = if_then_else()
    .named("choose")
    .child(node(IsAuthenticated))
    .child(node(ShowDashboard))
    .child(node(ShowLogin));

// WhileDoElse: re-evaluates condition first on every tick, then executes the do or else branch
let tree = while_do_else()
    .named("loop_guard")
    .child(node(HasWork))
    .child(node(ProcessOne))
    .child(node(GoIdle));
```

`Switch3`..`Switch6` correspond to `case_1`..`case_N`; all support the `switch3()`..`switch6()` builders, `NodeDef`/XML instantiation by name, and `.with_enums(...)` on `SwitchN::from_port_values(...)`.
`SwitchN` comparisons can also resolve registered enum names through the factory enum table (`Factory::set_enum_table`, or automatically when `playact2-script`'s `ScriptFactoryExt` is given `ScriptEnums`).
See [`docs/design/extra-control-nodes.md`](design/extra-control-nodes.md#switch2--switch6) for complete Rust and XML examples, including `switch4()`..`switch6()`.

### 6.5 TryCatch / Finally / SequenceWithMemory / Async Nodes

```rust
// TryCatch: executes the first N-1 children as a Sequence; if any fails, runs the last catch child, and the whole node returns Failure
let tree = try_catch(false)
    .named("guarded")
    .child(node(ChargeCard))
    .child(node(ShipOrder))
    .child(node(RefundAndNotify));

// Finally: runs the main node (1st child), then always runs the cleanup node (2nd child) regardless of success/failure
let tree = finally()
    .named("resource_guard")
    .child(node(DoWork))
    .child(node(ReleaseResource));

// Sequence with memory: retains the current child index after failure and resumes from the failed child on the next tick
let tree = sequence_with_memory()
    .named("retryable_pipeline")
    .child(node(Step1))
    .child(node(Step2));

// AsyncSequence / AsyncFallback: yields one tick at a time after a synchronously completed child finishes
let tree = async_sequence()
    .named("cooperative_sequence")
    .child(node(LongTask))
    .child(node(NextTask));

let tree = async_fallback()
    .named("cooperative_fallback")
    .child(node(CheckPrimary))
    .child(node(CheckBackup));

// Ports can also be set via NodeDef/XML, e.g. max_failures / catch_on_halt / halt_timeout_msec:
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("TryCatch")
        .with_port("catch_on_halt", "true")
        .with_child(NodeDef::new("AlwaysSuccess"))
        .with_child(NodeDef::new("AlwaysFailure"))
        .with_child(NodeDef::new("AlwaysSuccess")),
);
```

```xml
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence>
      <ParallelAll max_failures="1">
        <AlwaysSuccess/>
        <AlwaysFailure/>
      </ParallelAll>
      <TryCatch catch_on_halt="true">
        <AlwaysSuccess/>
        <AlwaysFailure/>
        <AlwaysSuccess/>
      </TryCatch>
      <Finally halt_timeout_msec="50">
        <AlwaysSuccess/>
        <AlwaysSuccess/>
      </Finally>
      <SequenceWithMemory>
        <AlwaysSuccess/>
        <AlwaysFailure/>
      </SequenceWithMemory>
      <AsyncSequence>
        <AlwaysSuccess/>
        <AlwaysSuccess/>
      </AsyncSequence>
    </Sequence>
  </BehaviorTree>
</root>
```

- `ParallelAll`: `max_failures` supports literals or `{key}` pointers; when the child count is less than the threshold, tick returns `NodeError`.
- `TryCatch`: at least 2 children; the first N-1 are the try sequence and the last is catch; with `catch_on_halt = true`, the catch child runs once when halted during the try phase.
- `Finally`: `halt_timeout_msec` supports literals or `{key}` pointers. When `halt()` is called, cleanup gets one tick; with `halt_timeout_msec > 10`, it is ticked again every 10ms until complete or timeout, then halted unfinished.
- `SequenceWithMemory`: `SequenceStar` is the upstream-compatible alias (Rust builder `sequence_with_memory()`, XML/NodeDef `SequenceWithMemory` or `SequenceStar`; `halt()` keeps the remembered child index).
- `AsyncSequence`/`AsyncFallback`: Rust builders `async_sequence()`/`async_fallback()` or `Sequence::new().with_async(true)`/`Fallback::new().with_async(true)`; they emit a tree wake-up signal when they yield, waking a host blocked in `tree.sleep(...)`.

### 6.6 ManualSelector (Headless Selection Node)

```rust
// Literal selection: 0-based child index or SUCCESS/FAILURE/RUNNING/SKIPPED.
let mut tree = TreeBuilder::new()
    .build(
        manual_selector(false, "1")
            .named("pick")
            .child(node(AlwaysFailure::new()))
            .child(node(AlwaysSuccess::new())),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// Blackboard pointer via NodeDef/Factory (or equivalent XML below).
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("ManualSelector")
        .with_port("selection", "{choice}") // or a literal "0"/"SUCCESS"
        .with_port("repeat_last_selection", "false")
        .with_child(NodeDef::new("AlwaysFailure"))
        .with_child(NodeDef::new("AlwaysSuccess")),
);
let mut bb = Blackboard::new();
bb.set(&Key::<i64>::new("choice"), 1)?;
let mut tree = factory.instantiate_tree_with(&def, |b| b.with_blackboard(bb))?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// Direct Rust construction: bind the blackboard key directly.
let pick = ManualSelector::new(false).with_selection_key("choice");
```

```xml
<ManualSelector selection="{choice}" repeat_last_selection="false">
  <AlwaysFailure/>
  <AlwaysSuccess/>
</ManualSelector>
```

`selection` supports a child index, `SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED`, or a `{key}` blackboard pointer;
switching the selection halts the previously running child; `repeat_last_selection = true` reuses the previous selection.

## 7. Decorator Nodes and Loop Usage Examples

Full runnable source: [`crates/playact2/examples/decorator_nodes.rs`](../crates/playact2/examples/decorator_nodes.rs)

### 7.1 Result Decorators and Repetition

```rust
// Inverter: Success <-> Failure; Running/Skipped are passed through unchanged
let mut tree = TreeBuilder::new().build(inverter().child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Failure);

// ForceSuccess / ForceFailure: force conversion of terminal states
let mut tree = TreeBuilder::new().build(force_success().child(always_failure()))?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// Repeat: repeats the child within the same tick until num_cycles successes
let tree = repeat(3).child(node(Work));

// RetryUntilSuccessful: retries on failure until success or attempts are exhausted
let tree = retry_until_successful(5).child(node(AccessNetwork));

// RunOnce: remembers the result after first completion; then_skip=true yields Skipped afterwards, false replays the original result
let tree = run_once(true).child(node(Initialize));
```

### 7.2 Timeout / Delay (Based on Injected Clock)

```rust
let clock = ManualClock::new();
let mut tree = TreeBuilder::new()
    .with_clock(Box::new(clock.clone()))
    .build(timeout(50).child(node(ForeverRunning)))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
clock.advance(Duration::from_millis(50));
assert_eq!(tree.tick_once()?, NodeState::Failure); // Timed out and halts the child

let clock = ManualClock::new();
let mut tree = TreeBuilder::new()
    .with_clock(Box::new(clock.clone()))
    .build(delay(30).child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
clock.advance(Duration::from_millis(30));
assert_eq!(tree.tick_once()?, NodeState::Success);
```

### 7.3 SkipUnlessUpdated / WaitValueUpdate

```rust
// Executes the child only if the blackboard entry has been written since the last tick; otherwise returns Skipped
let mut tree = TreeBuilder::new()
    .build(skip_unless_updated("config").child(node(ReloadConfig)))?;
tree.tick_once()?; // Not updated initially -> Skipped
tree.set_blackboard(&Key::<i32>::new("config"), 2)?;
tree.tick_once()?; // After update -> executes the child
```

```rust
// Waits for the entry to update (returns Running), then executes the child
let mut tree = TreeBuilder::new()
    .build(wait_value_update("job_ready").child(node(SubmitResult)))?;
```

### 7.4 Loop Node Family

```rust
let mut factory = Factory::new();
factory.register_builtins()?;
factory.register_simple_action("OnValue", |ctx| {
    let value = ctx.blackboard().get(&Key::<i32>::new("val"))?.unwrap_or(0);
    println!("loop value: {value}");
    Ok(Status::Success)
})?;
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("LoopInt")
        .with_port("queue", "1;2;3")
        .with_port("value", "{val}")
        .with_child(NodeDef::new("OnValue")),
);
let mut tree = factory.instantiate_tree(&def)?;
assert_eq!(tree.tick_once()?, NodeState::Running); // First tick outputs the first element
assert_eq!(tree.tick_until_complete()?, NodeState::Success);
```

- The `queue` of `LoopInt` / `LoopDouble` / `LoopString` / `LoopBool` can be a static semicolon-separated queue,
  a blackboard `Vec<T>`, or a `SharedQueue<T>`; `value` writes the current element to a blackboard key.
- Supports the `if_empty` port (default `SUCCESS`), which accepts a `{key}` pointer.
- Custom element types: `LoopNode<T>` works for any `T: PortValue` with the same ports/behavior; register it under a custom name
  (for example `factory.register_ports_as::<LoopNode<Pose>>("LoopPose")?`) and use it from `NodeDef`/XML.

### 7.5 Blackboard/Scalar Parameter Pointers

Scalar parameters of built-in nodes (such as `Sleep.msec`, `Delay.delay_msec`, `Repeat.num_cycles`,
`Timeout.msec`, `Parallel.success_count`/`failure_count`, `RunOnce.then_skip`,
`Finally.halt_timeout_msec`, etc.) all support `{key}` blackboard pointers:

```rust
let mut bb = Blackboard::new();
bb.set(&Key::<u64>::new("nap"), 50)?;
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Sleep").with_port("msec", "{nap}"),
);
```

## 8. Action, Condition, Blackboard, and Queue Nodes

### 8.1 Blackboard Actions and Update Detection

```rust
let mut tree = TreeBuilder::new()
    .build(
        seq()
            .child(set_blackboard("status", "running"))
            .child(was_entry_updated("status"))
            .child(unset_blackboard("status")),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

- `SetBlackboard` / `UnsetBlackboard` write/copy or remove entries (a literal write creates a `String` entry unless the target already exists with a type); their guarded writes emit observer events automatically.
- `WasEntryUpdated` is a leaf action (no children): it returns `Success` when the entry was updated since its previous tick, otherwise `Failure`.
- See the [Built-in Node Reference](builtin-nodes.md#setblackboard--unsetblackboard--wasentryupdated) for full port and semantics details.
- Every successful blackboard mutation — including `blackboard_mut()` guard methods, ports, `SetBlackboard`/`UnsetBlackboard`, script writes, monitor online edits, and `Tree::set_blackboard` / `remove_blackboard` / `unset_blackboard` / `copy_blackboard_entry` / `clear_blackboard` / `restore_blackboard` — emits `BlackboardChanged`.

### 8.2 Shared Queue Nodes

```rust
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use playact2::*;

let mut bb = Blackboard::new();
bb.set(
    &Key::<SharedQueue<i32>>::new("q"),
    Arc::new(Mutex::new(VecDeque::from(vec![10, 20, 30]))),
)?;
let pop = PopFromQueue::<i32>::from_port_values(&[
    PortValueDef { port: "queue".into(), value: "{q}".into() },
    PortValueDef { port: "popped_item".into(), value: "{item}".into() },
])?;
let mut tree = TreeBuilder::new().with_blackboard(bb).build(node(pop))?;
assert_eq!(tree.tick_once()?, NodeState::Success);
assert_eq!(tree.blackboard().get(&Key::<i32>::new("item"))?, Some(10));
```

- `PopFromQueue<T>`: pops the front and writes it to the output port; returns `Failure` if the queue is empty/missing.
- `QueueSize<T>`: reads the queue length and writes it to `size` (`i32`).
- `ConsumeQueue<T>`: repeatedly pops and ticks its child until the queue is exhausted (pauses while the child is Running).
- Custom registration names can be used in `Factory` via `register_ports_as::<PopFromQueue<Pose2D>>("PopPose")`;
  see [queue-nodes.md](design/queue-nodes.md) and [loop-nodes.md](design/loop-nodes.md) for details.

## 9. XML Loading and Writing

Full source: [`crates/playact2-xml/examples/load_tree.rs`](../crates/playact2-xml/examples/load_tree.rs);
for rule details, see [`docs/design/xml-loader.md`](design/xml-loader.md).

```xml
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <SubTree ID="Init" target="{mission_target}"/>
      <MoveTo name="move" target="{mission_target}" done="{arrived}"/>
    </Sequence>
  </BehaviorTree>

  <BehaviorTree ID="Init">
    <SetBlackboard value="north gate" output_key="mission_target"/>
  </BehaviorTree>
</root>
```

```rust
use playact2::TreeLoader;
use playact2_xml::{XmlLoader, XmlWriter};

let loader = XmlLoader::new();
let def = loader.load(xml_text)?;                       // Single tree
let document = loader.load_document(xml_text)?;         // Multi-tree document (main + subtrees)
let document = XmlLoader::with_base_dir("trees").load_document_file("main.xml")?;

let mut factory = playact2::Factory::new();
factory.register_builtins()?;
document.register_subtrees(&mut factory)?;
let mut tree = factory.instantiate_tree(&document.main)?;

let xml = XmlWriter::new()
    .with_default_namespace("urn:playact2:example")
    .write(&document.main)?;
```

Supported points:

- `PLAYACT_format="1"` validation, XML default/prefixed namespaces, and ignoring metadata attributes such as `_description`/`_fullpath`/`_uid`.
- `<include path="..."/>` is resolved relative to the containing file's directory by default; a pluggable `IncludeResolver` supports remote/custom sources.
- `<SubTree ID="Sub" port="{x}">` port remapping is expanded at load time.
- `<TreeNodesModel>` model parsing: `loader.load_models(xml)` / `load_models_file(path)`;
  writing via `XmlWriter::write_node_models` or `write_nodes_model_xml`.
- Pluggable validation: `XmlLoader::with_validator(...)`; strict required ports: `with_strict_subtree_ports()`;
  script condition attributes: `with_script_conditions()`.
- Opt-in options compatible with upstream official examples (strict errors remain the default):
  - `with_anonymous_trees()`: automatically names trees `BehaviorTree_0`… when `<BehaviorTree ID>` is omitted;
  - `with_main_tree(id)`: specifies the main tree when the XML does not declare `main_tree_to_execute`;
  - `with_runtime_subtrees()`: keeps undefined `<SubTree>` as `SubTreeRef`, resolved at instantiation time by `Factory::register_tree_definition`.
- Runtime tree export (`write_tree_xml(&tree, &factory, ..)`): besides `Factory::instantiate_tree` trees, `TreeBuilder`-built trees
  are exportable after `TreeBuilder::named(id)`. `NodeBuilder` records a registration name (default: Rust short type name; override
  with `with_definition_name`) and ports (`with_port`); built-in combinator helpers record their ports automatically. Closure
  nodes (`action_fn`/`condition_fn`/`decorator_fn`) have no registration metadata unless you provide it explicitly.
- XML linting: `playact2-lint` adds style/semantic diagnostics beyond hard validation (e.g. duplicate sibling names, unreachable siblings,
  impossible `Parallel` thresholds, deprecated nodes, undefined/duplicate trees and subtrees, unnamed composites, redundant single-child
  composites / double inverters). Use it as a library (`playact2_lint::lint_xml(xml)` / `Linter`) or CLI
  (`playact2-lint [--format json] [--deny-warnings] [--disable <rule>] <file.xml>`); see `crates/playact2-lint/README.md` for the rule list.

## 10. Config Formats (JSON / YAML / TOML / RON)

Full source: [`crates/playact2-config/examples/load_config.rs`](../crates/playact2-config/examples/load_config.rs);
for rules, see [`docs/design/config-loaders.md`](design/config-loaders.md).

```json
{
  "id": "Main",
  "root": {
    "type": "Sequence",
    "children": [
      { "subtree": "Init", "name": "init" },
      { "type": "AlwaysSuccess" }
    ]
  },
  "subtrees": [
    {
      "id": "Init",
      "root": {
        "type": "SetBlackboard",
        "ports": { "value": "7", "output_key": "count" }
      }
    }
  ]
}
```

```rust
use playact2_config::{ConfigFormat, ConfigLoader, ConfigWriter};

let loader = ConfigLoader::new(ConfigFormat::Json);
let def = loader.load_text(json_text)?;             // Single tree (must not contain subtrees)
let document = loader.load_document(json_text)?;    // Multi-tree document
let def = loader.load_file("tree.yaml")?;           // Load by extension/format

let yaml = ConfigWriter::new(ConfigFormat::Yaml).write_document(&document)?;
```

- `ConfigFormat::{Json, Yaml, Toml, Ron}`; `load_tree_file` / `load_tree_document_file` infer the format from the extension.
- Supports port order preservation, `subtree` reference nodes, `models`/`metadata`, and pluggable `ConfigValidator`.
- `SetBlackboard` writes a string value; read it with `Key<String>` (or choose a node/script that performs type conversion).

## 11. SubTree Usage Examples

Full source: [`crates/playact2-xml/examples/subtree_usage.rs`](../crates/playact2-xml/examples/subtree_usage.rs)

### 11.1 XML Subtrees + Port Remapping

```xml
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence>
      <SetBlackboard value="北门" output_key="mission_target"/>
      <SubTree ID="Recon" target="{mission_target}" report="{recon_report}"/>
      <SubTree ID="Assault" target="{mission_target}" report="{assault_report}"/>
    </Sequence>
  </BehaviorTree>

  <BehaviorTree ID="Recon">
    <Scout target="{target}" report="{report}"/>
  </BehaviorTree>

  <BehaviorTree ID="Assault">
    <Sequence>
      <Scout target="{target}" report="{scout_report}"/>
      <Strike target="{target}" report="{report}"/>
    </Sequence>
  </BehaviorTree>
</root>
```

```rust
let document = XmlLoader::new().load_document(xml)?;
let mut factory = Factory::new();
factory.register_builtins()?;
document.register_subtrees(&mut factory)?;
let mut tree = factory.instantiate_tree(&document.main)?;
tree.tick_once()?;
// Subtree port result is remapped to recon_report / assault_report in the parent tree
```

- The expanded result preserves the `SubTree` wrapper node boundary (paths such as `Sequence/Recon/Scout`), making subtrees easy to identify in monitoring/statistics.
- Port remapping is expanded at load time: `port="{name}"` substitutes `{port}` pointers inside the subtree; nested subtree remappings compose layer by layer.
- `_autoremap` is treated as identity mapping under playact2's shared blackboard model.
- For differences between the shared blackboard model and upstream's per-subtree independent blackboards, see [xml-loader.md](design/xml-loader.md) Section 5.

### 11.2 Nested Subtrees and Layer-by-Layer Port Remapping

Full source: [`crates/playact2-xml/examples/nested_subtree_usage.rs`](../crates/playact2-xml/examples/nested_subtree_usage.rs)
(`cargo run -p playact2-xml --example nested_subtree_usage`)

```xml
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <TreeNodesModel>
    <SubTree ID="Mission">
      <input_port name="target" default="{mission_target}"/>
      <output_port name="report" default="{mission_report}"/>
    </SubTree>
  </TreeNodesModel>

  <BehaviorTree ID="Main">
    <Sequence>
      <SetBlackboard value="North Gate" output_key="mission_target"/>
      <SubTree ID="Mission"/>
    </Sequence>
  </BehaviorTree>

  <BehaviorTree ID="Mission">
    <Sequence>
      <SubTree ID="Recon" target="{target}" report="{recon_report}"/>
      <SubTree ID="Assault" target="{target}" report="{report}"/>
    </Sequence>
  </BehaviorTree>

  <BehaviorTree ID="Recon">
    <Scout target="{target}" report="{report}"/>
  </BehaviorTree>

  <BehaviorTree ID="Assault">
    <Sequence>
      <Scout target="{target}" report="{scout_report}"/>
      <Strike target="{target}" report="{report}"/>
    </Sequence>
  </BehaviorTree>
</root>
```

```rust
let document = XmlLoader::new().load_document(xml)?;
let mut factory = Factory::new();
factory.register_builtins()?;
document.register_subtrees(&mut factory)?;
let mut tree = factory.instantiate_tree(&document.main)?;
tree.tick_once()?;
```

- `Main` omits `Mission`'s ports, so the `<TreeNodesModel>` defaults remap `target`/`report` to `{mission_target}`/`{mission_report}`.
- `Recon`/`Assault` inside `Mission` remap `{target}`/`{report}` again; expansion composes them layer by layer:
  `Assault`'s `report="{report}"` becomes `{mission_report}` through `Mission`, while `{recon_report}` and `{scout_report}` stay local to their branches.
- The expanded tree keeps a `SubTree` wrapper boundary at every level, e.g. `Sequence/Mission/Sequence/Recon/Scout` and
  `Sequence/Mission/Sequence/Assault/Sequence/Strike`; the example prints `recon_report = "Recon complete: North Gate"`,
  `scout_report = "Recon complete: North Gate"`, `mission_report = "Assault complete: North Gate"`.

### 11.3 Runtime `SubTreeRef` Resolution (Separate Files/Dynamic Registration)

A complete runnable pure-Rust example defining three-level nested subtrees, layer-by-layer port remapping, and model default ports:
[`crates/playact2/examples/nested_subtree.rs`](../crates/playact2/examples/nested_subtree.rs)
(`cargo run -p playact2 --example nested_subtree`).

```rust
let mut factory = Factory::new();
factory.register_builtins()?;
factory.register_tree_definition(sub_tree_def)?;
factory.set_runtime_subtree_remapping(true); // Allow port remapping
let def = TreeDefinition::new(
    "Main",
    NodeDef::subtree_ref("Sub").with_instance_name("call"),
);
let mut tree = factory.instantiate_tree(&def)?;
```

`XmlLoader::with_runtime_subtrees()` can retain undefined `<SubTree>` in XML as `SubTreeRef`,
which is then resolved at instantiation time in combination with `register_tree_definition`; see [subtree-runtime.md](design/subtree-runtime.md).

## 12. Scripting Engine and Script Nodes

Full source: [`crates/playact2-script/examples/script_nodes.rs`](../crates/playact2-script/examples/script_nodes.rs);
for syntax and compatibility details, see [`docs/design/scripting.md`](design/scripting.md).

### 12.1 Script Nodes

```rust
use std::sync::Arc;
use playact2_script::{ScriptConditionNode, ScriptEnums, ScriptNode};

let enums = Arc::new(
    ScriptEnums::new()
        .with_enum("BATT", 1)
        .with_enum("CONTROLLER", 2),
);

let script = ScriptNode::new("count += 1; let label = \"count=\" + count")?
    .with_enums(Arc::clone(&enums));
let condition = ScriptConditionNode::new("device == BATT")?.with_enums(enums);

let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(seq().child(node(script)).child(node(condition)))?;
tree.tick_once()?;
```

### 12.2 Precondition and Custom Functions

```rust
use playact2_script::{PreconditionNode, ScriptError, ScriptFunctions, ScriptValue};

let functions = Arc::new(ScriptFunctions::new().with_function("double_it", |args| {
    match args {
        [ScriptValue::Int(value)] => value
            .checked_mul(2)
            .map(ScriptValue::Int)
            .ok_or_else(|| ScriptError::Eval("integer overflow".into())),
        _ => Err(ScriptError::Eval("double_it expects one integer".into())),
    }
}));

let precondition = PreconditionNode::new("double_it(2) == 4")?
    .with_functions(Arc::clone(&functions));
let mut tree = TreeBuilder::new()
    .build(node(precondition).child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

### 12.3 Factory Integration, XML Pre/Post-Conditions, and TestNode Substitution

```rust
use playact2_script::{ScriptEnums, ScriptFactoryExt};

let enums = Arc::new(ScriptEnums::new().with_enum("RED", 1).with_enum("BLUE", 2));
factory.register_script_nodes(Some(Arc::clone(&enums)))?; // Script/ScriptCondition/Precondition/TestNode
factory.set_script_condition_compiler_with_functions(Some(enums), Some(functions));

// Enable _failureIf/_successIf/_skipIf/_while/_onlyIf/_onStart/_onSuccess/_onFailure/_onHalted/_post in XML:
let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="M">
  <BehaviorTree ID="M">
    <Sequence>
      <AlwaysSuccess _failureIf="x == 0" _onSuccess="let ok = 1"/>
    </Sequence>
  </BehaviorTree>
</root>"#;
let def = playact2_xml::XmlLoader::new().with_script_conditions().load(xml)?;
let mut tree = factory.instantiate_tree(&def)?;
```

TestNode JSON substitution rules (BT.CPP-style `TestNodeConfigs` + `SubstitutionRules`):

```rust
let json = r#"{
  "TestNodeConfigs": {
    "AsyncMock": {
      "async_delay": 2000,
      "return_status": "SUCCESS",
      "post_script": "let msg = \"message SUBSTITUTED\""
    }
  },
  "SubstitutionRules": {
    "set_message": "AsyncMock",
    "mysub/action_*": "DummyAction"
  }
}"#;
factory.load_test_node_substitutions(json)?;
```

- Scripts use native Rhai syntax: `let` declares variables, `=`/compound assignments update existing variables, strings use double quotes, `if` expressions replace ternaries, `//` and `/* ... */` comments are supported, and built-in helpers `abs`/`min`/`max`/`int`/`double`/`string` are retained.
- Script-referenced variables are preloaded from the blackboard/environment (including enum constants) and changed or new variables are written back; existing blackboard entry types never change.
- Rhai booleans map to `Int(1)`/`Int(0)` at the `ScriptValue` boundary; existing blackboard `bool` entries are read as `0`/`1` and accept writes of `0`/`1`.
- Script writes go through the tracked `BlackboardMut` guard and emit `BlackboardChanged` immediately per successful assignment (in assignment order); standalone `BlackboardEnv::new(&mut Blackboard)` still records changes for `take_changes()`, while script nodes use `BlackboardEnv::from_guard` / `with_enums_from_guard`.
- The `Precondition` decorator's `if`/`else` ports support both literals and `{key}` blackboard pointers:
  the script or status string pointed to is read on every tick (re-parsed when the script changes); after the child completes it is reset as upstream does.
  In Rust, use `with_condition_key("cond_script")` / `with_else_key("fallback_status")`.

### 12.4 Pre/Post-Conditions: XML Configuration vs. Rust Code

Full semantics and implementation notes are in [`docs/design/conditions.md`](design/conditions.md). The following examples use the same
“battery check and interrupted-status recording” behavior tree, showing XML configuration and equivalent Rust code respectively.

**1) Prepare the condition compiler and blackboard**

```rust
use std::sync::Arc;

use playact2::*;
use playact2_script::ScriptConditionCompiler;
use playact2_xml::XmlLoader;

let mut factory = Factory::new();
factory.register_builtins()?;
factory.set_condition_compiler(Arc::new(ScriptConditionCompiler));
```

**2) XML configuration (must explicitly enable `with_script_conditions()`)**

```xml
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence>
      <!-- Skip before activation; _onStart runs only if not short-circuited -->
      <AlwaysSuccess _skipIf="already_done" _onStart="let attempts = 0"/>

      <!-- _while is re-checked every tick while running; when false, halt and run _onHalted -->
      <WaitForBattery _while="battery &gt; 20"
                      _onSuccess="let status = &quot;done&quot;"
                      _onFailure="let status = &quot;failed&quot;"
                      _onHalted="let status = &quot;interrupted&quot;"
                      _post="let completed = true"/>

      <!-- Precondition decorator: does not re-evaluate while the child is running; resets after the child completes -->
      <Precondition if="battery &gt; 20" else="SKIPPED">
        <AlwaysSuccess/>
      </Precondition>
    </Sequence>
  </BehaviorTree>
</root>
```

```rust
let xml = r#"<!-- XML content above -->"#;
let def = XmlLoader::new()
    .with_script_conditions() // Disabled by default for backward compatibility
    .load(xml)?;
let mut tree = factory.instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))?;
```

**3) Rust equivalent A: directly construct `TreeDefinition` / ports (one-to-one with XML attributes)**

```rust
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Sequence")
        .with_child(
            NodeDef::new("AlwaysSuccess")
                .with_port("_skipIf", "already_done")
                .with_port("_onStart", "let attempts = 0"),
        )
        .with_child(
            NodeDef::new("WaitForBattery")
                .with_port("_while", "battery > 20")
                .with_port("_onSuccess", "let status = \"done\"")
                .with_port("_onFailure", "let status = \"failed\"")
                .with_port("_onHalted", "let status = \"interrupted\"")
                .with_port("_post", "let completed = true"),
        )
        .with_child(
            NodeDef::new("Precondition")
                .with_port("if", "battery > 20")
                .with_port("else", "SKIPPED")
                .with_child(NodeDef::new("AlwaysSuccess")),
        ),
);
let mut tree = factory.instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))?;
```

`playact2-config`'s JSON / YAML / TOML / RON also use the same reserved port names, for example JSON:

```json
{
  "id": "Main",
  "root": {
    "type": "AlwaysSuccess",
    "ports": {
      "_failureIf": "x == 1",
      "_onFailure": "let res = \"failed\"",
      "_post": "count += 1"
    }
  }
}
```

Instantiate with `ConfigLoader::new(ConfigFormat::Json).load_document(json)` and the same
`ScriptConditionCompiler`.

**4) Rust equivalent B: native `Guard` / `Hook` (no script engine dependency)**

```rust
use playact2::{Guard, GuardOutcome, GuardScope, NodeError};

struct BatteryGuard {
    threshold: i64,
}

impl Guard for BatteryGuard {
    fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        let battery = ctx
            .blackboard()
            .get(&Key::<i64>::new("battery"))
            .map_err(|err| NodeError::new(err.to_string()))?
            .unwrap_or(0);
        Ok(if battery > self.threshold {
            GuardOutcome::Continue
        } else {
            GuardOutcome::Skip
        })
    }

    // Always = evaluate every tick (corresponds to _while); ActivationOnly = evaluate only on activation
    fn scope(&self) -> GuardScope {
        GuardScope::Always
    }
}

let builder = node(WaitForBattery::new())
    .named("WaitForBattery")
    .with_guard(Box::new(BatteryGuard { threshold: 20 }));
```

**5) `Precondition` decorator: XML vs. Rust**

```rust
use playact2_script::PreconditionNode;

// Literal condition and returned status (equivalent to XML if="battery > 20" else="SKIPPED")
let prep = PreconditionNode::from_port_values(&[
    PortValueDef { port: "if".into(), value: "battery > 20".into() },
    PortValueDef { port: "else".into(), value: "SKIPPED".into() },
])?;
let builder = node(prep).named("Precondition").child(always_success());

// Condition script and else status come from blackboard pointers (equivalent to if="{cond_script}" else="{fallback_status}")
let prep = PreconditionNode::new("true")?
    .with_condition_key("cond_script")
    .with_else_key("fallback_status");
```

| XML attribute | Evaluation timing | Native Rust equivalent |
|---|---|---|
| `_failureIf="expr"` | Once on activation; true → `Failure` | `Guard` returns `GuardOutcome::Failure` (`GuardScope::ActivationOnly`) |
| `_successIf="expr"` | Once on activation; true → `Success` | `Guard` returns `GuardOutcome::Success` (`ActivationOnly`) |
| `_skipIf="expr"` | Once on activation; true → `Skipped` | `Guard` returns `GuardOutcome::Skip` (`ActivationOnly`) |
| `_while="expr"` | Every tick (including while running); false → halt + `Skipped` | `Guard` returns `Skip` (`GuardScope::Always`) |
| `_onlyIf="expr"` | Once on activation; false → `Skipped` | `Guard` returns `Skip` (`ActivationOnly`) |
| `_onStart="script"` | Runs a side effect once when other preconditions do not short-circuit | `Guard` performs the side effect then returns `Continue` (`ActivationOnly`) |
| `_onSuccess="script"` | After the node completes with `Success` | `Hook::after_tick` with `status == Status::Success` |
| `_onFailure="script"` | After the node completes with `Failure` | `Hook::after_tick` with `status == Status::Failure` |
| `_onHalted="script"` | After the node is halted (including triggered by `_while`) | `Hook::after_halt` |
| `_post="script"` | After `Success`/`Failure` completion, after `_onSuccess`/`_onFailure`; not executed on halt | `Hook::after_tick` with `status` being `Success` or `Failure` |

> Note: Consistent with upstream BehaviorTree.CPP v4, `_post` runs only after `Success`/`Failure` completion;
> the halt path runs only `_onHalted` (the upstream design document table says “HALTED”, but the source `checkPostConditions` only executes
> `ALWAYS` for completed states). `Skipped`, produced by `_skipIf`/`_onlyIf` short-circuiting, does not trigger post scripts.

## 13. Monitor Protocol (WebSocket + JSON)

Full source: [`crates/playact2-monitor/examples/monitor_server.rs`](../crates/playact2-monitor/examples/monitor_server.rs);
for protocol fields, message tables, and JSON Schema, see [`docs/design/monitoring-protocol.md`](design/monitoring-protocol.md).

`playact2-monitor` exposes a single protocol, currently `protocol_version = 1`, providing both observation and interactive control:

```rust
use playact2_monitor::{Monitor, MonitorServer, MonitorServerConfig};

let monitor = Monitor::new();
let mut tree = TreeBuilder::new()
    .with_observer(Box::new(monitor.observer()))
    .build(root)?;
monitor.set_tree_snapshot(tree.tree_snapshot());
monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

// Interactive host loop: before_tick handles pause/step/breakpoints/online editing
while running {
    if monitor.before_tick(&mut tree) {
        tree.tick_once()?;
    }
}

let config = MonitorServerConfig::loopback(1667)
    .with_heartbeat_interval(std::time::Duration::from_secs(5))
    .with_handshake_timeout(std::time::Duration::from_secs(10));
let server = MonitorServer::bind(config, monitor.clone()).await?;
tokio::spawn(server.run_with_shutdown(shutdown_future));
```

Wire format example:

```json
{ "protocol_version": 1, "message": { "type": "hello", "token": null } }
{ "protocol_version": 1, "message": { "type": "get_tree" } }
{ "protocol_version": 1, "message": { "type": "set_blackboard",
    "request_id": "r1", "key": "speed", "value": 3, "value_type": "u32" } }
{ "protocol_version": 1, "message": { "type": "add_breakpoint", "id": "bp1",
    "condition": { "kind": "node_state", "node": 2, "state": "success" } } }
```

All successful blackboard writes — including `blackboard_mut()` guards, ports, built-ins, script writes, monitor online edits, and `Tree` blackboard methods — emit `BlackboardChanged`, so the monitor mirror follows every write after the observer is attached. `MonitorObserver` also publishes the initial/refreshed tree snapshot automatically via `Observer::on_tree_snapshot`, static structure metadata via `Observer::on_tree_structure`, and the initial/runtime blackboard snapshot via `Observer::on_blackboard_snapshot`, so `set_tree_snapshot` / `set_blackboard_snapshot` are optional for trees observed from build time (existing `set_*` calls remain compatible).

**Resolved port values (client-subscribed)**: the server also advertises `tree_metadata` and `resolved_ports`. A GUI client subscribes explicitly instead of the host pushing unsolicited data:

```json
{ "protocol_version": 1, "message": { "type": "get_tree_metadata" } }
{ "protocol_version": 1, "message": { "type": "subscribe_port_values", "enabled": true } }
```

- `get_tree_metadata` → `tree_metadata { tree_id?, root, nodes: [{id, name, full_path, kind, registration_name?, ports: [{port, value}]}] }` (`metadata_unavailable` if none published; `MonitorObserver::on_tree_structure` publishes it automatically).
- `subscribe_port_values { enabled: true }` → `port_values_subscription { enabled: true }` + `port_values_snapshot { values }` (current full mirror), then per-tick `port_values { values }` deltas. `enabled: false` stops updates; closing the connection releases the subscription automatically.
- Each value is `{ node, port, key, direction: "input"|"output"|"in_out", value: { type_name, value? }, source: "blackboard"|"default"|"written", tick_seq }`. `port` is the logical port name, `key` is the bound blackboard key; custom types are encoded with registered `MonitorValueCodec`s (unregistered codecs report `type_name` with no `value`).
- Capture stays enabled while a `MonitorObserver` is attached, even when no client is subscribed: a GUI may connect and subscribe at any time and immediately receives the latest values in `port_values_snapshot`. Subscribing only controls per-tick `port_values` pushes, never capture itself; other observers opt in via `Observer::wants_port_values()`.
- Values reflect the latest actual port read/write per tick (unread ports are absent; last values stay in the mirror with their `tick_seq` for stale detection). A slow subscriber gets `port_values_lagged` followed by a fresh `port_values_snapshot`. With `select_tree` on a multi-tree server, an active subscription automatically moves to the new tree and sends its snapshot; clients that never subscribe receive no new messages, keeping existing protocol version 1 clients unchanged.

Additional monitor capabilities (all opt-in, additive to protocol version 1):

- **Node models**: `monitor.set_node_models(factory.node_models())` + `get_node_models` → `node_models { models }` with declared port direction/type/default/description; GUI can join `registration_name` with node models to show unread ports.
- **Port value recording/replay**: `start_recording()` also records resolved port value updates; `monitor.recorded_port_values()` / `get_port_values_recording` returns `RecordedPortValues { elapsed_us, tick_seq, values }`; `monitor.replay_port_values()` / `PortValuesReplayState` accumulates the latest value per `(node, port)` without changing existing `AuditRecording` / `ReplayState`.
- **XML / definition export**: register `monitor.set_runtime_xml_provider(...)` (e.g. wrapping `RuntimeXmlObserver::render_xml()`) and `monitor.set_tree_definition_provider(...)` (e.g. `render_definition_xml()`); `get_runtime_xml` → `runtime_xml { xml }`, `get_tree_definition` → `tree_definition { xml }`; missing provider returns `runtime_xml_unavailable` / `tree_definition_unavailable`, provider failure returns `*_error`.
- **Port value breakpoints**: `BreakpointCondition::PortValue { node?, port, type_name?, value? }` evaluated at tick end; hit sets `paused` and broadcasts `port_value_breakpoint_hit` (pauses next tick).
- **Port value filter/throttle**: `set_port_value_filter { nodes?, ports?, min_interval_ms? }` → `port_value_filter` ack + filtered snapshot; deltas are filtered per connection and coalesced per `(node, port)` at the interval boundary; `get_port_values` pulls a filtered snapshot on demand.
- **Script line breakpoints**: `BreakpointCondition::ScriptLine { node?, line, column? }` pauses inside script evaluation via `NodeContext::script_breakpoint` / `Observer::on_script_breakpoint` (Rhai debugger line breakpoints), broadcasting `script_breakpoint_hit`; resume/step continues (pending commands apply at the next tick boundary).
- **Online tree replacement**: `monitor.set_tree_rebuilder(|xml| { /* parse XML + build Tree */ })`; clients send `replace_tree_definition { request_id?, xml, preserve_blackboard }`; applied atomically at the host tick boundary (`before_tick` / `apply_pending_commands`), returning `command_result { key: "tree" }`, refreshing snapshots/metadata/blackboard/port mirror on success.

Multi-tree observation: `MultiMonitor` keeps an independent `Monitor` per named tree (isolated node ids, blackboards, control state, recordings, and event streams). Attach `multi.observer(name)` to each tree and serve all of them from one endpoint with `MonitorServer::bind_multi`:

```rust
use playact2_monitor::{MonitorServer, MonitorServerConfig, MultiMonitor};

let multi = MultiMonitor::new();
let alpha = multi.add_tree("alpha");
let beta = multi.add_tree("beta");
let mut tree_a = TreeBuilder::new()
    .with_observer(Box::new(alpha.observer()))
    .build(root_a)?;
let server = MonitorServer::bind_multi(MonitorServerConfig::loopback(1667), multi).await?;
```

- The multi-tree server advertises the `multi_tree` capability and sends an initial `tree_list` after `welcome`.
- Clients send `list_trees` → `tree_list { trees }` and `select_tree { tree }` → `tree_selected { tree }` + `control_state`;
  the selection applies to the connection until switched, and all other commands/events/control operate on the selected tree.
- Before a tree is selected, other commands return error `tree_not_selected`; unknown names return `unknown_tree` without changing the selection. Single-tree servers reject these messages with `unsupported_message`.

Optional configuration:

- **Recording/replay**: `monitor.start_recording()` / `stop_recording()` / `recorded_events()`;
  `Monitor::set_recording_limit(Some(n))` limits the number of events; `playact2_monitor::Replay` supports offline replay and JSON persistence.
  Resolved port value updates recorded during the same session are available via `monitor.recorded_port_values()` / `replay_port_values()` and the protocol `get_port_values_recording`.
- **Audit recording**: `monitor.audit_recording()` returns an `AuditRecording` (initial tree/blackboard snapshot + each event with
  `elapsed_us`/`tick_duration_us` + control command audit such as pause/resume/step/breakpoint/blackboard edit/halt);
  `AuditReplay` can fully replay from the initial snapshot; the protocol provides `get_audit_recording` and `set_event_timestamps`
  (pushes `timestamped_event` in real time).
- **Heartbeat/timeout**: `with_heartbeat_interval(duration)` periodically sends `heartbeat`;
  `with_handshake_timeout(duration)` limits the entire TLS / WebSocket / `Hello` handshake time (default 10 seconds,
  non-zero lower bound 1ms); the send path has a 10-second write timeout.
- **Custom type codecs**: implement `MonitorValueCodec`, or use `monitor.register_json_value_codec::<T>()`; `MonitorValueCodec::set_in_blackboard` takes `&mut BlackboardMut<'_>` and writes through the guard (the guard emits the event; the returned event is only used for the unattached-mirror fallback).
- **Server security**: loopback by default; non-loopback requires a static token or a custom authenticator (`MonitorServerConfig::new_with_authenticator(addr, auth)` / `with_authenticator(auth)`). A `MonitorAuthenticator` receives `MonitorAuthRequest { remote_addr, path, query, headers, token }` after `hello` (with case-insensitive `header(name)` and `query_param(name)` helpers) and returns `Ok(())` or `Err(message)` → `unauthorized` + close; a configured authenticator replaces static token verification and still receives the `hello` token.
  **Custom port**: `MonitorServerConfig::loopback(port)` / `new(addr, token)` bind the given port, and `config.port()` / `config.with_port(port)` read or change it on any config (`0` requests an OS-assigned port, readable from `server.local_addr()` afterwards). Cross-site
  WebSocket requests with an `Origin` header are rejected by default, and browser access must be explicitly allowed with `with_allowed_origins([...])`;
  defaults are a maximum of 64 concurrent connections (`with_max_connections`) and a maximum inbound message size of 1 MiB (`with_max_message_size`); breakpoints and pending command queues
  are both bounded; optional TLS (`wss://`): `with_tls_pem(...)` / `with_tls_files(cert, key)`, and mTLS:
  `with_client_ca_pem(ca)` / `with_client_ca_files(ca_path)` require and verify client certificates.
- **Handshake**: after `Hello`, returns `Welcome` + `ControlState`; version mismatch returns `unsupported_protocol_version`;
  `protocol_schema()` generates a JSON Schema containing `protocol_version: 1` and capabilities.

## 14. Logging, Audit, Statistics, and Replay

Full source: [`crates/playact2-logger/examples/jsonl_and_stats.rs`](../crates/playact2-logger/examples/jsonl_and_stats.rs);
for detailed behavior, see [`docs/design/logger.md`](design/logger.md).

### 14.1 JSON Lines and Audit Control

```rust
use playact2_logger::{JsonlLogger, LogReplay, StatisticsObserver, TimestampType, read_jsonl_file};

let mut logger = JsonlLogger::to_file("run.jsonl")?; // Overwrite; append_file appends; automatic .lock cross-process lock
logger.set_audit_metadata(true);                   // Writes the tick_duration_us audit field
logger.set_timestamp_type(TimestampType::Absolute);
logger.enable_transition_to_idle(false);           // Filter out Idle transitions
logger.set_enabled(true);

let tree = TreeBuilder::new()
    .with_observer(Box::new(logger))
    .with_observer(Box::new(StatisticsObserver::new()))
    .build(root)?;

let lines = read_jsonl_file("run.jsonl")?;
let mut replay = LogReplay::new(lines);
let state = replay.finish();
```

- `JsonlLogger` supports overwrite/append/multi-generation backup rotation (`to_rotating_file_with_backups(path, max_bytes, max_backups)`),
  `stdout()`, `flush()`, and `last_error()`.
- Audit line mode writes `AuditLogLine { elapsed_us, tick_duration_us?, event }`, read with
  `read_audit_jsonl` / `read_audit_jsonl_file`; regular `read_jsonl` remains compatible.
- Custom blackboard values: implement `LogValueCodec` or use `JsonLogValueCodec<T>` / `with_json_value_codec::<T>()`.

### 14.2 Statistics Observer (TreeObserver Equivalent)

```rust
use playact2_logger::StatisticsObserver;

let observer = StatisticsObserver::new();
let handle = observer.handle();
let mut tree = TreeBuilder::new()
    .with_observer(Box::new(observer))
    .build(root)?;
tree.tick_once()?;

let stats = handle.stats();
let last = handle.get_statistics_by_path("root/last_action");
let uid = handle.path_to_uid("root/last_action");
let path = uid.and_then(|id| handle.uid_to_path(id));
handle.reset_statistics();
```

- `NodeStatistics`: `running`/`success`/`failure`/`skipped`/`errors`/`current_status`/`last_result`/
  `transitions_count`/`last_timestamp`.
- Supports bidirectional path and UID mapping and queries by path/UID; path mappings are automatically established via `on_tree_snapshot`.

### 14.3 Other Built-in Loggers

```rust
use playact2_logger::{FileLogger2, MinitraceLogger, StdCoutLogger, read_btlog_file};

// Human-readable console log
let logger = StdCoutLogger::new(); // or with_writer(buffer)

// Chrome Trace JSON
let logger = MinitraceLogger::to_file("trace.json")?;
drop(logger); // Drop/finish writes the JSON trailer

// BT.CPP v4 FileLogger2 (compatible with the .btlog binary format)
let logger = FileLogger2::to_file("run.btlog", xml_tree)?;
// Reading: let parsed = read_btlog_file("run.btlog")?;
```

Optional SQLite (`playact2-logger` feature `sqlite`):

```rust
let mut logger = SqliteLogger::to_file("run.db3", xml_tree, false)?;
logger.set_additional_callback(|ctx| format!("{}:{:?}->{:?}", ctx.path, ctx.old, ctx.new));
logger.exec_sql_statement("CREATE TABLE IF NOT EXISTS Notes(note TEXT)")?;
```

Writes to the `Definitions` / `Nodes` / `Transitions` tables; `append=true` appends a new session; the file extension must be `.db3`/`.btdb`.

## 15. Game Battle Command Use Case

Full runnable source: [`crates/playact2/examples/battle_commander.rs`](../crates/playact2/examples/battle_commander.rs)

The example builds a turn-based battle AI using strongly typed port nodes with `#[derive(BTNode)]`, with a priority decision tree:

```text
ReactiveFallback "battle_commander"
├─ Sequence "emergency"          condition: player_hp <= 35
│   └─ Fallback "heal_or_defend"
│       ├─ Sequence "use_potion" condition: potions > 0 → DrinkPotion
│       └─ Defend
├─ Sequence "execute_fireball"   condition: enemy_hp > 0 && player_mp >= fireball_cost → CastFireball
├─ Sequence "empower"            condition: !empowered && player_mp >= empower_cost → Empower
├─ Sequence "basic_attack"       condition: enemy_hp > 0 → BasicAttack
└─ Defend
```

```rust
#[derive(BTNode)]
#[node(name = "PlayerLowHealth", kind = "condition")]
struct PlayerLowHealth {
    #[port(input)]
    player_hp: Input<i32>,
}

impl Node for PlayerLowHealth {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(if self.player_hp.get(ctx)? <= 35 {
            Status::Success
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

#[derive(BTNode)]
#[node(name = "CastFireball", kind = "action")]
struct CastFireball {
    #[port(inout)]
    player_mp: InOut<i32>,
    #[port(inout)]
    enemy_hp: InOut<i32>,
    #[port(input)]
    fireball_cost: Input<i32>,
    #[port(input)]
    fireball_damage: Input<i32>,
}
```

The host turn loop is decoupled from the behavior tree: each turn first runs `tree.tick_once()` to let the commander make decisions, then prints the battle log from the blackboard and
checks whether the enemy is dead; if the enemy is still alive, the host performs the enemy counterattack (the shield absorbs damage and is then zeroed), until victory, defeat, or the turn limit is reached.
Example run output (the example prints Chinese text literally):

```text
--- 第 1 回合：指挥官 HP=100 MP=45 | 敌人 HP=150 ---
[指挥官] 施放火球术：造成 45 伤害，敌人生命 150 -> 105
[敌人] 敌人反击：护盾抵消 0，实际伤害 20，指挥官生命 100 -> 80
...
--- 第 11 回合：指挥官 HP=41 MP=36 | 敌人 HP=9 ---
[指挥官] 施放火球术：造成 45 伤害，敌人生命 9 -> 0
🏆 战斗胜利：敌人在第 11 回合被击败！
```

The Chinese lines report each turn's HP, the commander's Fireball cast and damage, the enemy counterattack, and the final victory on turn 11.

The example also demonstrates:

- `Input<T>` / `InOut<T>` strongly typed ports bound to blackboard key field names;
- `ReactiveFallback` re-evaluates priorities every turn;
- Condition/action nodes are separated from the host simulation loop, making it easy to replace the loop with real game engine callbacks;
- The full battle log is recorded through the blackboard.

## 16. Decision and Execution Separation (Long-Running and Delayed Tasks)

Full runnable source: [`crates/playact2/examples/decision_execution_split.rs`](../crates/playact2/examples/decision_execution_split.rs)

When tasks may run for a long time, need delayed startup, or can be preempted by higher-priority events, it is recommended to split the system into three layers:

```text
┌────────────────────────────────────────┐
│ Decision layer: behavior tree          │  ReactiveFallback + condition nodes, deciding only "what to do next"
│ (fast, non-blocking)                   │
└──────────────────┬─────────────────────┘
                   │ AsyncCommand (AsyncNodeAdapter)
┌──────────────────▼─────────────────────┐
│ Bridge layer: start / poll / cancel     │  Submit tasks, poll progress, write results back to the blackboard
└──────────────────┬─────────────────────┘
                   │ ctx.executor().spawn(...)
┌──────────────────▼─────────────────────┐
│ Execution layer: Executor/worker        │  Runs long-running/delayed work, supporting CancelToken cooperative cancellation
└────────────────────────────────────────┘
```

The example simulates a warehouse robot resupply mission: low-battery charging (long-running) → cargo transport (long-running, preempted and cancelled midway by an emergency alert) →
cargo delivery after a 40ms delay.

### 16.1 Decision Layer: ReactiveFallback + Pure Condition Nodes

```rust
let decision_tree = reactive_fallback()
    .named("mission_decision")
    .child(
        seq()
            .named("emergency")
            .child(node(FlagIs::new("emergency", true)))
            .child(command(CommandKind::EmergencyAbort, Duration::from_millis(50), &log)),
    )
    .child(
        seq()
            .named("charge")
            .child(node(FlagIs::new("charge_ready", false)))
            .child(command(CommandKind::ChargeBattery, Duration::from_millis(100), &log)),
    )
    .child(
        seq()
            .named("collect")
            .child(node(FlagIs::new("charge_ready", true)))
            .child(node(FlagIs::new("cargo_ready", false)))
            .child(command(CommandKind::CollectCargo, Duration::from_millis(160), &log)),
    )
    .child(
        seq()
            .named("deliver")
            .child(node(FlagIs::new("charge_ready", true)))
            .child(node(FlagIs::new("cargo_ready", true)))
            .child(node(FlagIs::new("delivered", false)))
            // Delayed execution: wait 40ms before starting the background task
            .child(delay(40).child(command(
                CommandKind::DeliverCargo,
                Duration::from_millis(100),
                &log,
            ))),
    )
    .child(
        seq()
            .named("mission_complete")
            .child(node(FlagIs::new("delivered", true)))
            .child(always_success()),
    );
```

Condition nodes only read the blackboard and immediately return `Success`/`Failure`; tree ticks execute no blocking `sleep` or business computation.

### 16.2 Bridge Layer: AsyncActionNode Submit/Poll/Cancel

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobOutcome {
    Done,
    Cancelled,
}

struct CancellableAsyncCommand {
    kind: CommandKind,
    duration: Duration,
    running_task: Option<Box<dyn Task>>,
    progress: Arc<AtomicI32>,
    outcome: Arc<Mutex<Option<JobOutcome>>>,
    log: EventLog,
}

impl AsyncActionNode for CancellableAsyncCommand {
    fn start(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        let progress = Arc::new(AtomicI32::new(0));
        let outcome = Arc::new(Mutex::new(None));
        let (p, o) = (Arc::clone(&progress), Arc::clone(&outcome));
        let duration = self.duration;

        // Hand off to the injected Executor (default ThreadExecutor / replaceable with a thread pool or tokio adapter)
        let task = ctx.executor().spawn(Box::new(move |cancel: CancelToken| {
            let started = Instant::now();
            loop {
                if cancel.is_cancelled() {
                    *o.lock().unwrap() = Some(JobOutcome::Cancelled);
                    return;
                }
                let elapsed = started.elapsed();
                if elapsed >= duration {
                    p.store(100, Ordering::SeqCst);
                    *o.lock().unwrap() = Some(JobOutcome::Done);
                    return;
                }
                let pct = (elapsed.as_micros() * 100 / duration.as_micros().max(1)) as i32;
                p.store(pct.clamp(0, 100), Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(10));
            }
        }))?;

        self.running_task = Some(task);
        self.progress = progress;
        self.outcome = outcome;
        ctx.blackboard_mut()
            .set(&Key::<String>::new("active_job"), self.kind.name().to_string())?;
        ctx.blackboard_mut().set(&Key::<i32>::new("job_progress"), 0)?;
        Ok(())
    }

    fn poll(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let active = ctx
            .blackboard()
            .get(&Key::<String>::new("active_job"))?
            .unwrap_or_default();
        if active == self.kind.name() {
            let pct = self.progress.load(Ordering::SeqCst);
            ctx.blackboard_mut().set(&Key::<i32>::new("job_progress"), pct)?;
        }
        match *self.outcome.lock().unwrap() {
            Some(JobOutcome::Done) => {
                self.running_task = None;
                self.apply_success(ctx)?; // Write back business results, e.g. battery=100 / delivered=true
                Ok(Status::Success)
            }
            Some(JobOutcome::Cancelled) => {
                self.running_task = None;
                Ok(Status::Failure)
            }
            None => Ok(Status::Running),
        }
    }

    fn cancel(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        if let Some(task) = self.running_task.take() {
            task.cancel(); // Trigger the background task's CancelToken
        }
        self.clear_active_if_owned(ctx);
        Ok(())
    }
}
```

After wrapping with `AsyncNodeAdapter`, add it to the tree as a regular node:

```rust
let mut tree = TreeBuilder::new()
    .with_executor(Box::new(ThreadExecutor::new()))
    .build(decision_tree)?;

loop {
    let state = tree.tick_once()?;
    if state == Running {
        std::thread::sleep(Duration::from_millis(10)); // Host polling interval
    }
}
```

### 16.3 Preemption, Cancellation, and Delay Key Points

- **Preemption**: `ReactiveFallback` re-evaluates from higher-priority branches every tick; when the alert branch succeeds or is running,
  it halts lower-priority branches; a `Running` `AsyncNodeAdapter` receives `halt` → calls `cancel` →
  `Task::cancel()` triggers `CancelToken`; once recovered, the lower-priority task can be submitted again.
- **Long-running tasks**: the background closure checks the cancellation token every 10ms and updates `progress`; tree ticks only read progress and do not block.
- **Delayed tasks**: the `delay(ms)` decorator waits for a period in the decision layer before first ticking its child (based on the injected `Clock`;
  tests can advance `ManualClock` precisely); after the delay ends, the task is submitted to the executor.
- **Result write-back**: after `poll()` reads a completed result, it writes the business state through the blackboard; on the next tick the decision layer uses that to choose subsequent branches.
- **Testability**: `ManualExecutor` can manually advance background tasks (`run_next`/`run_all`), and `ManualClock` can precisely control `delay`; no real waiting is needed.

Running the example shows (literal Chinese runtime output):

```text
[host tick  18] state=Running job=  collect_cargo progress=  0% ...
  [executor] dispatch collect_cargo (~160ms)
  [bridge] collect_cargo started
[host tick  19] state=Running job=  collect_cargo progress=  4% ...
  >>> 外部告警：emergency=true（在 collect_cargo 执行中触发）
[host tick  20] state=Running job=emergency_abort progress=  0% ...
  [executor] dispatch emergency_abort (~50ms)
  [bridge] collect_cargo cancel requested
...
[host tick  51] state=Success job= - ... delivered=true
  [executor] completed deliver_cargo
🏆 任务完成：货物已送达，决策层停止调度。
```

The Chinese lines here indicate that an external alert (`emergency=true`) arrives during `collect_cargo` execution and triggers preemption/cancellation, and that the mission completes with cargo delivered on tick 51.

### 16.4 Using tokio Safely (Decision/Execution Separation)

Full runnable source: [`crates/playact2/examples/tokio_decision_execution.rs`](../crates/playact2/examples/tokio_decision_execution.rs); deterministic safety test: [`crates/playact2/tests/tokio_decision_execution.rs`](../crates/playact2/tests/tokio_decision_execution.rs).

`playact2`'s core stays synchronous and has no mandatory tokio dependency; tokio is used only as a dev-dependency for this example/test. When integrating tokio in an application, use tokio only for the execution layer and keep the decision tree tick synchronous and non-blocking:

```rust
// The host owns the runtime and injects its Handle; the tick loop only awaits between ticks.
let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build()?;
let handle = runtime.handle().clone();
let mut tree = TreeBuilder::new()
    .with_blackboard(initial)
    .build(decision_tree(handle))?;

runtime.block_on(async {
    loop {
        let state = tree.tick_once()?; // fast, never awaits or blocks
        if state != NodeState::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    Ok::<(), Error>(())
})?;
```

The example's `TokioDownload` bridge follows these safety rules:

- **Runtime context**: create the tokio runtime in the host, keep it alive for the whole tree lifetime, and inject `Handle` explicitly into the node (avoid `Handle::current()` or creating a runtime per node/tick). The tick thread never relies on implicit runtime context. If a node uses `FutureAction` with tokio timers, poll it inside the runtime context (`let _guard = handle.enter();`) or prefer the spawned-task + channel bridge shown here; never call `block_on`/blocking waits inside `Node::tick`, and use `spawn_blocking` for blocking work.
- **No blackboard crossing tasks**: background tokio tasks must not capture `NodeContext` or `Blackboard`. They send progress/results through `tokio::sync::mpsc` (or `watch`/atomics), and `poll` writes the blackboard on the tick thread.
- **Cancellation**: each activation owns a cancellation channel plus a `JoinHandle`; `AsyncActionNode::cancel` (called by `halt` during preemption) signals cancellation and calls `join.abort()` without awaiting; the task waits with `tokio::select!` on cancellation; `Drop` cancels any remaining activation.
- **Stale results**: increment a generation on every activation, create a fresh channel per activation, reject messages whose generation does not match in `poll`, and drop the old receiver in `cancel`. An aborted/old activation can therefore never overwrite the blackboard of a newer activation.
- **Test clock**: drive both runtimes deterministically with a paused current-thread runtime (`Builder::new_current_thread().enable_time().start_paused(true)` or `#[tokio::test(start_paused = true)]`), advance with `tokio::time::advance(...).await`, and yield once before advancing so newly spawned tasks register their first timer; do not mix tokio paused time with playact2's `ManualClock` unless tests advance both explicitly.
- **Reusable helper**: the optional `playact2-tokio` crate packages this pattern as `tokio_task(handle, task, on_message)` (progress messages via `TokioTaskReporter::report`) and `tokio_action(handle, task)` (no progress), both returning `AsyncNodeAdapter<TokioTaskNode<T>>`; `TokioTaskNode` implements the cancellation/generation/abort rules above.

## 17. Example List

All examples can be compiled and run independently (`cargo run -p <crate> --example <name>`):

| Example | crate / command | Contents |
|---|---|---|
| [`quick_start`](../crates/playact2/examples/quick_start.rs) | `playact2` · `cargo run -p playact2 --example quick_start` | `#[derive(BTNode)]`, blackboard input/output, `seq()` |
| [`battle_commander`](../crates/playact2/examples/battle_commander.rs) | `playact2` · `cargo run -p playact2 --example battle_commander` | Game battle command: priority decisions, strongly typed port nodes, turn-based simulation and logging |
| [`decision_execution_split`](../crates/playact2/examples/decision_execution_split.rs) | `playact2` · `cargo run -p playact2 --example decision_execution_split` | Decision/execution separation: `AsyncNodeAdapter` + `ThreadExecutor` long-running tasks, delayed tasks, alert preemption, and cooperative cancellation |
| [`simple_async_decision`](../crates/playact2/examples/simple_async_decision.rs) | `playact2` · `cargo run -p playact2 --example simple_async_decision` | Minimal non-blocking tick loop: background `ThreadExecutor` task, `async_action_fn` polling, and blackboard-driven decision/execution separation |
| [`tokio_decision_execution`](../crates/playact2/examples/tokio_decision_execution.rs) | `playact2` · `cargo run -p playact2 --example tokio_decision_execution` | Safe tokio decision/execution separation: injected runtime `Handle`, generation-tagged channel results, cancellation, and paused-time deterministic test |
| [`composite_nodes`](../crates/playact2/examples/composite_nodes.rs) | `playact2` · `cargo run -p playact2 --example composite_nodes` | Sequence/Fallback/ReactiveSequence/Parallel/ParallelAll/Switch2/IfThenElse/WhileDoElse |
| [`decorator_nodes`](../crates/playact2/examples/decorator_nodes.rs) | `playact2` · `cargo run -p playact2 --example decorator_nodes` | Inverter/Force*/Repeat/Retry/RunOnce/Timeout/Delay/Finally/ManualSelector |
| [`simple_nodes`](../crates/playact2/examples/simple_nodes.rs) | `playact2` · `cargo run -p playact2 --example simple_nodes` | Closure nodes, `SimplePorts`, `{key}` pointers, `Factory` instantiation |
| [`nested_subtree`](../crates/playact2/examples/nested_subtree.rs) | `playact2` · `cargo run -p playact2 --example nested_subtree` | Pure-code three-level nested subtrees (`SubTreeRef`), model default ports, layer-by-layer remapping |
| [`closure_nodes`](../crates/playact2/examples/closure_nodes.rs) | `playact2` · `cargo run -p playact2 --example closure_nodes` | `action_fn`/`condition_fn`/`decorator_fn`, `FnNode`, closure Guard/Hook, async closure node |
| [`runtime_features`](../crates/playact2/examples/runtime_features.rs) | `playact2` · `cargo run -p playact2 --example runtime_features` | Injected clock, observers, Guard/Hook, snapshots/visitors, blackboard backup/restore, interruptible sleep |
| [`load_tree`](../crates/playact2-xml/examples/load_tree.rs) | `playact2-xml` · `cargo run -p playact2-xml --example load_tree` | XML multi-tree document, `<SubTree>`, writing with default namespace |
| [`subtree_usage`](../crates/playact2-xml/examples/subtree_usage.rs) | `playact2-xml` · `cargo run -p playact2-xml --example subtree_usage` | XML subtree definition, port remapping, subtree boundaries, and report output |
| [`nested_subtree_usage`](../crates/playact2-xml/examples/nested_subtree_usage.rs) | `playact2-xml` · `cargo run -p playact2-xml --example nested_subtree_usage` | Three-level nested `<SubTree>`, model default ports, layer-by-layer remapping, and subtree wrapper paths |
| [`load_config`](../crates/playact2-config/examples/load_config.rs) | `playact2-config` · `cargo run -p playact2-config --example load_config` | JSON multi-tree document, Factory instantiation, YAML writing |
| [`script_nodes`](../crates/playact2-script/examples/script_nodes.rs) | `playact2-script` · `cargo run -p playact2-script --example script_nodes` | `Script`/`ScriptCondition`, enum tables, blackboard writes |
| [`monitor_server`](../crates/playact2-monitor/examples/monitor_server.rs) | `playact2-monitor` · `cargo run -p playact2-monitor --example monitor_server` | Monitor observer, recording, WebSocket server, and graceful shutdown |
| [`multi_agents`](../crates/playact2-visualizer-multi/examples/multi_agents.rs) | `playact2-visualizer-multi` · `cargo run -p playact2-visualizer-multi --example multi_agents` | Multi-tree/multi-instance browser visualizer: commander + two same-definition scout instances, instance switching and runtime removal |
| [`jsonl_and_stats`](../crates/playact2-logger/examples/jsonl_and_stats.rs) | `playact2-logger` · `cargo run -p playact2-logger --example jsonl_and_stats` | JSON Lines logging, statistics observer, `LogReplay` |

Compile-check all examples at once:

```bash
cargo check --workspace --examples
```

Cross-validation tests against upstream BehaviorTree.CPP v4.11.2 official examples:

```bash
cargo test -p playact2-xml --test upstream_examples
```

## 18. FAQ and Current Boundaries

- **Why does reading a value written by `SetBlackboard` report a type mismatch?** `SetBlackboard` stores a string value;
  `Input<T>` now converts string blackboard entries into built-in numeric/`bool` types automatically (custom types convert via `PortValue`/`parse_port_text` or `Input::with_parser`, including the `json:` literal prefix via `PortValue::from_port_json`). Reading through `Blackboard::get(&Key::<T>)` directly still requires the entry type to match (use `Key<String>` for string entries), or read through `Input<T>`.
- **Why doesn't `_failureIf` in XML take effect?** You must explicitly call `XmlLoader::new().with_script_conditions()`,
  and inject the compiler via `ScriptFactoryExt::set_script_condition_compiler_with_functions` (or the core
  `Factory::set_condition_compiler`); the core does not depend on the script engine.
- **How do I create a script variable?** Scripts use native Rhai syntax: `let x = ...` declares a new variable, while `=`/compound assignments update existing blackboard/environment variables. Existing blackboard entry types never change. The upstream `@key` root-blackboard prefix is accepted and resolves to `key` on the shared blackboard.
- **Root/global `@key` blackboard syntax**: `{@key}` port pointers, `@key` script identifiers, `Key::new("@key")`/`Blackboard` API calls, and `SetBlackboard`/`UnsetBlackboard` keys all resolve to `key` on playact2's single shared (root) blackboard.
- **`json:` port literals**: `parse_port_text` routes `json:<payload>` to `PortValue::from_port_json` (default falls back to `from_port_str`), so built-ins like `json:42` work and custom types can override `from_port_json` for JSON payloads such as `json:{"x":9,"y":10}`.
- **Blackboard/tree JSON export/import**: `playact2-config` offers the typed-envelope `BlackboardJsonCodec` (`{"__type","value"}`, custom converters) and BehaviorTree.CPP-compatible plain-JSON helpers `export_blackboard_json_compat` / `import_blackboard_json_compat` / `export_tree_json_compat` / `import_tree_json_compat`. Tree JSON uses one entry keyed by tree ID because playact2 has a single shared blackboard.
- **Subscription lifetime**: `Input::subscribe`/`InOut::subscribe`/`Blackboard::subscribe_key` are bound to the entry: `unset`/`remove`/`clear` notifies `None` and then drops the subscription, so a re-created entry is not observed; `Blackboard::subscribe_entry` (blackboard-wide) keeps receiving events.
- **Upgrading to unified blackboard events (`BlackboardMut`)**: `NodeContext::blackboard_mut()` / `Tree::blackboard_mut()` now return `BlackboardMut<'_>`; reads still work via `Deref`, and mutations (`set`, `set_view`, `remove`, `unset`, `clear`, `copy_entry`) emit exactly one `BlackboardChanged`. Remove manual `ctx.notify(ObserverEvent::BlackboardChanged(...))` calls (they would duplicate events). Custom `NodeContext` implementations return `BlackboardMut::tracked(...)` or `BlackboardMut::untracked(...)`; custom `MonitorValueCodec::set_in_blackboard` implementations take `&mut BlackboardMut<'_>`; standalone `BlackboardEnv::new(&mut Blackboard)` remains (recording changes for `take_changes()`), while script nodes use `BlackboardEnv::from_guard` / `with_enums_from_guard`. Script events are now immediate per write, and monitor online edits emit before their audit/command result.
- **Upstream XML without `BehaviorTree ID` / multiple trees without `main_tree_to_execute` / subtree registration from separate files?** Use the opt-in
  `with_anonymous_trees()`, `with_main_tree(id)`, and `with_runtime_subtrees()` respectively.
- **XML remote `<include>` / XSD**: `IncludeResolver` and `XmlValidator` extension points are provided, plus built-in `verify_xml` (reports `Error at line N:`), `write_tree_xsd`, and `write_tree_schematron`; there is no built-in network download loader.
- **XML strictness**: uses `roxmltree` and requires valid XML (for example, `&&` must be written as `&amp;&amp;`).
- **Shared blackboard vs. per-subtree independent blackboards**: playact2 uses a single shared blackboard and expands `<SubTree>` port pointers at load time;
  bare keys in subtree scripts (condition attributes and `Script`/`ScriptCondition`/`Precondition`) are rewritten to `{port}` pointer targets (literal port remappings are not rewritten; for differences from upstream's per-subtree independent blackboards, see [xml-loader.md](design/xml-loader.md)).
- **Full-path naming**: `full_path` includes all ancestor nodes (including anonymous control node names), unlike upstream examples' short-path convention.
- **Monitor TLS/mTLS**: supports server-side TLS certificate loading (`with_tls_pem`/`with_tls_files`) and mTLS client certificate
  verification (`with_client_ca_pem`/`with_client_ca_files`); `with_handshake_timeout` covers the entire TLS/WebSocket/Hello
  handshake (default 10 seconds).
- **Monitor Groot2 compatibility**: follows the established architecture using its own WebSocket protocol; it does not implement the Groot2/ZeroMQ wire protocol.
- **Script capabilities**: designed as an expression subset; function declarations/type declarations inside scripts are not supported yet.
- **Unsupported upstream port features**: polymorphic ports (`registerPolymorphicCast`, `t19`), generic `AnyTypeAllowed` ports, and locked port content (`getLockedPortContent`, `t13`) have no Rust equivalent; use strongly typed ports, `PortValue`/`parse_port_text`, `SimplePorts`, or `InOut::modify`. `ManualSelector` uses a `selection` port instead of upstream's ncurses UI.
- **Logging backends**: provides JSONL/StdCout/Minitrace/FileLogger2 (.btlog)/optional SQLite; no Minitrace external library dependency,
  outputs Chrome Trace Event JSON. `StdCoutLogger` is API/role-compatible but prints playact2's own line format (no ANSI colors); `.btlog` and SQLite formats match upstream.
- **Error handling**: core APIs uniformly return `Result<_, Error>`/`NodeError` and do not panic; observer callback errors can be queried through interfaces such as each logger's
  `last_error()`.
- **`.codegraph/`**: the local index directory is untracked and not published with commits.
