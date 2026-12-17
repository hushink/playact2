# playact2

English | [简体中文](README.md)

A **type-safe, abstraction-first** behavior tree engine for Rust, inspired by the semantics of
[BehaviorTree.CPP](https://github.com/BehaviorTree/BehaviorTree.CPP) v4 (reference: 4.11.2).

> Rather than copying the C++ API and internals, playact2 preserves the proven behavior tree semantics
> (tick/halt state machine, control/decorator rules, blackboard and ports, subtrees, XML interop) while
> redesigning APIs, data structures, error handling and internals in idiomatic Rust.

📚 [Usage guide (Chinese)](docs/usage.md) · 🧪 [Runnable examples](#documentation-and-examples) · 🔍 [Upstream v4.11.2 example cross-validation](docs/design/upstream-examples-cross-validation.md) · 📐 [Design documents](#design-documents)

## Features

- **Type safety**: typed blackboard keys (`Key<T>`), strongly typed ports (`Input<T>` / `Output<T>` / `InOut<T>`),
  separated `Status` / `NodeState`, and `compile_fail` contract doc-tests.
- **Abstractions first**: core contracts live in `playact2::api` (`Node`, `NodeContext`, `Observer`,
  `Guard`/`Hook`, `Clock`, `Executor`, `Blackboard`, `Factory` including closure nodes
  `register_simple_action`/`register_simple_condition`/`register_simple_decorator` and port-aware
  `*_with_ports` + `SimplePorts`, `TreeLoader`, etc.).
- **Runtime**: arena + `NodeId` storage; `Tree::tick_once` / `tick_until_complete` / `halt` / `halt_node` /
  `tick_seq`; injectable `Clock` (`ManualClock`) and `Executor` (`ManualExecutor`); `Observer`
  (`Tree::add_observer`/`remove_observer`, `on_event_with_meta` with engine-clock `EventMeta`
  timestamps and tick duration, `on_tree_snapshot`, `flush`); runtime guards/hooks
  (`add_guard_with_id`/`add_hook_with_id`/remove/clear); `Hook::after_tick_override` and
  `after_tick_with_duration`; per-node `Tree::subscribe_status_change` (RAII handle) and
  `Tree::set_tick_monitor_callback`; `Tree::last_tick_duration`; blackboard events on
  `set_blackboard`/`remove_blackboard`/`unset_blackboard`/`copy_blackboard_entry`; `AsyncNodeAdapter`;
  `Factory::instantiate_tree_with`; `Tree::apply_visitor`, `blackboard_backup`/`restore_blackboard`,
  interruptible `Tree::sleep`/`WakeUpSignal`; structured snapshots.
- **Proc macro**: `#[derive(BTNode)]` generates `NodeManifest`, `Default` and `FromPortValues`.
- **Control nodes**: `Sequence`, `Fallback`, `ReactiveSequence`, `ReactiveFallback`, `Parallel`,
  `ParallelAll`, `IfThenElse`, `WhileDoElse`, `Switch2`..`Switch6`, `SequenceWithMemory`
  (`SequenceStar` alias), `TryCatch`, `Finally`, `ManualSelector` (headless selection),
  `AsyncSequence`/`AsyncFallback` (yield per tick), `SubTree`.
- **Decorators & loops**: `Inverter`, `ForceSuccess`, `ForceFailure`, `Repeat`,
  `RetryUntilSuccessful`, `RunOnce`, `KeepRunningUntilFailure`, `Timeout`, `Delay`,
  `SkipUnlessUpdated`, `WaitValueUpdate`; `LoopInt`/`LoopBool`/`LoopDouble`/`LoopString`; queue nodes
  `PopFromQueue<T>`, `QueueSize<T>`, `ConsumeQueue<T>` with `SharedQueue<T>`.
- **Blackboard actions**: `SetBlackboard`, `UnsetBlackboard`, `WasEntryUpdated`; write sequence numbers,
  typed copy/remove/clear and `subscribe_entry`/`subscribe_key` subscriptions across all write paths.
- **BT.CPP v4 compatible XML**: `XmlLoader` (`BTCPP_format="4"`, default/prefixed namespaces,
  `<include>` + custom `IncludeResolver`, pluggable `XmlValidator`, `<SubTree>` port remapping,
  `<TreeNodesModel>` models/ports/`MetadataFields`, strict subtree port validation, `load_models*`,
  multi-tree `load_document*`, ignored metadata attributes) and `XmlWriter` (subtree extraction,
  dedupe/rename, model & metadata output, optional default `xmlns`, escaping). Opt-in upstream
  compatibility: `with_anonymous_trees()`, `with_main_tree(id)`, `with_runtime_subtrees()`.
- **Pluggable script pre/postconditions**: XML attributes (`_failureIf`, `_successIf`, `_skipIf`,
  `_while`, `_onlyIf`, `_onStart`, `_onSuccess`, `_onFailure`, `_onHalted`, `_post`) compiled through a
  pluggable `ConditionCompiler` into `Guard`/`Hook` (`ScriptConditionCompiler` in `playact2-script`);
  enable with `XmlLoader::with_script_conditions()`.
- **Multi-format configuration**: `playact2-config` provides JSON / YAML / TOML / RON `ConfigLoader`
  (implements `TreeLoader`) and `ConfigWriter`, preserving port order, `subtree` references,
  `TreeDocument` multi-tree documents (`register_subtrees`), `models`/`metadata` round-trip and
  pluggable `ConfigValidator`.
- **Runtime subtree resolution**: `Factory::register_tree_definition` + `NodeDefKind::SubTreeRef`
  expanded at instantiation time (recursion detection, wrapper naming); opt-in
  `set_runtime_subtree_remapping(true)` and `set_strict_subtree_ports(true)`; registry queries and
  unregister support.
- **Own monitoring protocol** (not Groot2-compatible): WebSocket + JSON + `schemars` JSON Schema; a
  single protocol (`protocol_version = 1`) combining observation (tree/blackboard snapshots, event stream)
  and interactive control (pause/resume/step, event and node before/after tick breakpoints, blackboard
  key change breakpoints, live blackboard edit/unset/clear, live `halt`, event recording and `Replay`
  offline playback/JSON persistence); **audit recording** `AuditRecording` (initial tree/blackboard
  snapshots + timestamped events with `tick_duration_us` + control command audit) and `AuditReplay`;
  `get_audit_recording`, `set_event_timestamps`/`timestamped_event`, optional heartbeat
  (`with_heartbeat_interval`) and `with_handshake_timeout`; `MonitorValueCodec`/`JsonValueCodec<T>`;
  loopback default, mandatory token for non-loopback; optional TLS (`wss://` via
  `with_tls_pem`/`with_tls_files`); graceful `run_with_shutdown`.
- **Optional logger**: `JsonlLogger` (JSON Lines; overwrite/append/rotating multi-backup files with
  `<path>.lock` cross-process locking; `set_enabled`/`enable_transition_to_idle`/`set_timestamp_type`/
  audit lines `AuditLogLine` + `read_audit_jsonl`; custom value codecs), `read_jsonl`/`LogReplay`,
  `StatisticsObserver` (`current_status`, `last_result`, `transitions_count`, `last_timestamp`,
  path/UID lookups, `reset_statistics`); upstream-aligned loggers: `StdCoutLogger`, `MinitraceLogger`
  (Chrome Trace JSON), `FileLogger2` + `read_btlog` (`.btlog` binary compatibility), and optional
  feature `sqlite` `SqliteLogger` (SQLite sessions/nodes/transitions, append sessions,
  `additional_callback`, `exec_sql_statement`).
- **Optional scripting**: `playact2-script` expression parser/evaluator (`:=`/`=`, compound assignments,
  comments, string escapes, `@`-prefixed identifiers, built-in functions, custom `ScriptFunctions`,
  enums, chaining/comparison precedence, bitwise ops, `..` concatenation) and `Script`,
  `ScriptCondition`, `Precondition`, `TestNode` nodes, shared enums/functions, `ScriptFactoryExt`
  registration and BT.CPP-style TestNode JSON substitution rules.
- **Zero third-party dependencies in the core**; optional capabilities live in separate crates.

## Workspace layout

| Crate | Purpose |
|---|---|
| `crates/playact2` | Core: `api` contracts, `runtime`, built-in nodes, re-exported `BTNode` macro |
| `crates/playact2-macros` | `#[derive(BTNode)]` proc macro |
| `crates/playact2-xml` | BT.CPP v4 compatible XML loader/writer (`roxmltree`) |
| `crates/playact2-config` | JSON / YAML / TOML / RON tree definition loader/writer (`serde` ecosystem) |
| `crates/playact2-monitor` | Own monitoring protocol (observation + interactive control + audit recording), WebSocket + JSON (`tokio`, `tokio-tungstenite`, `serde`, `schemars`; optional TLS via `rustls`) |
| `crates/playact2-logger` | JSONL logger/replay/statistics plus `StdCoutLogger`, `MinitraceLogger`, `FileLogger2` (`.btlog`), optional `SqliteLogger` (`serde`, `serde_json`; feature `sqlite` adds `rusqlite`) |
| `crates/playact2-script` | Script expressions, `ScriptConditionCompiler`, `Script`/`ScriptCondition`/`Precondition`/`TestNode`, TestNode JSON substitution rules |

## Quick start

```toml
[dependencies]
playact2 = { path = "crates/playact2" }
```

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

### Composites and decorators

```rust
// Priority decision tree: ReactiveFallback re-evaluates every tick
let root = reactive_fallback()
    .named("commander")
    .child(seq().named("emergency").child(node(LowHealth)).child(node(DrinkPotion)))
    .child(seq().named("attack").child(node(EnemyAlive)).child(node(BasicAttack)))
    .child(node(Defend));

// Decorators
let tree = repeat(3).child(node(Work));
let tree = retry_until_successful(5).child(node(AccessNetwork));
let tree = timeout(500).child(node(LongTask));
let tree = finally().child(node(DoWork)).child(node(ReleaseResource));
let tree = run_once(true).child(node(Initialize));
```

See the [usage guide](docs/usage.md) and [examples](#documentation-and-examples) for composites,
decorators, loops, subtrees and the game battle commander case in detail.

### XML load / write

```rust
use playact2::TreeLoader;
use playact2_xml::{XmlLoader, write_xml};

let mut factory = Factory::new();
factory.register_builtins()?;
factory.register_ports::<MoveTo>()?;

let def = XmlLoader::new().load(xml_text)?;     // or with_base_dir(dir).load(..) / load_file(path)
let mut tree = factory.instantiate_tree(&def)?;
let xml_out = write_xml(&def)?;
```

### Monitoring protocol

```rust
use playact2_monitor::{Monitor, MonitorServer, MonitorServerConfig};

let monitor = Monitor::new();
let mut tree = TreeBuilder::new()
    .with_observer(Box::new(monitor.observer()))
    .build(root)?;
monitor.set_tree_snapshot(tree.tree_snapshot());
monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

// Interactive host loop (single protocol, protocol_version = 1)
while monitor.before_tick(&mut tree) {
    tree.tick_once()?;
}

let server = MonitorServer::bind(MonitorServerConfig::loopback(1667), monitor.clone()).await?;
tokio::spawn(server.run());
```

### Logging and statistics

```rust
use playact2_logger::{JsonlLogger, StatisticsObserver};

let stats = StatisticsObserver::new();
let handle = stats.handle();
let tree = TreeBuilder::new()
    .with_observer(Box::new(JsonlLogger::to_file("run.jsonl")?))
    .with_observer(Box::new(stats))
    .build(root)?;
```

### Script node

```rust
use playact2_script::ScriptNode;

let script = ScriptNode::new("count += 1; label := 'n=' .. count")?;
let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(node(script))?;
tree.tick_once()?;
```

## Documentation and examples

- 📖 [Usage guide (Chinese, rich code examples)](docs/usage.md): custom nodes, runtime/audit,
  composites, decorators & loops, subtrees, XML/config, scripts, monitoring, logging, battle commander
  walkthrough, decision/execution separation (long-running/delayed tasks, cancellation & preemption)
  and FAQ.
- 🔍 [Cross-validation against upstream v4.11.2 official examples](docs/design/upstream-examples-cross-validation.md):
  10 upstream examples compared, opt-in XML options and documented differences.
- Runnable examples (all compile-checked via `cargo check --workspace --examples`):

| Example | Command | What it shows |
|---|---|---|
| `playact2::quick_start` | `cargo run -p playact2 --example quick_start` | derive macro node, blackboard ports, `seq()` |
| `playact2::battle_commander` | `cargo run -p playact2 --example battle_commander` | **game battle commander**: `ReactiveFallback` priority AI, typed port nodes, turn-based simulation and battle log |
| `playact2::decision_execution_split` | `cargo run -p playact2 --example decision_execution_split` | **decision/execution separation**: `AsyncNodeAdapter` + `ThreadExecutor` long-running/delayed tasks, emergency preemption and cooperative cancellation |
| `playact2::composite_nodes` | `cargo run -p playact2 --example composite_nodes` | **composites**: Sequence/Fallback/ReactiveSequence/Parallel/ParallelAll/Switch2/IfThenElse/WhileDoElse |
| `playact2::decorator_nodes` | `cargo run -p playact2 --example decorator_nodes` | **decorators**: Inverter/ForceSuccess/ForceFailure/Repeat/RetryUntilSuccessful/RunOnce/Timeout/Delay/Finally/ManualSelector |
| `playact2::simple_nodes` | `cargo run -p playact2 --example simple_nodes` | closure nodes, `SimplePorts`, `{key}` pointers |
| `playact2::runtime_features` | `cargo run -p playact2 --example runtime_features` | injected clock, observers, runtime Guard/Hook, snapshots/backup, interruptible sleep |
| `playact2-xml::load_tree` | `cargo run -p playact2-xml --example load_tree` | XML multi-tree document, `<SubTree>`, default xmlns output |
| `playact2-xml::subtree_usage` | `cargo run -p playact2-xml --example subtree_usage` | **subtree usage**: definitions, port remapping, subtree boundaries and reports |
| `playact2-config::load_config` | `cargo run -p playact2-config --example load_config` | JSON multi-tree document, Factory instantiation, YAML output |
| `playact2-script::script_nodes` | `cargo run -p playact2-script --example script_nodes` | `Script`/`ScriptCondition`, enums, blackboard writes |
| `playact2-monitor::monitor_server` | `cargo run -p playact2-monitor --example monitor_server` | monitor observer, recording, WebSocket server and graceful shutdown |
| `playact2-logger::jsonl_and_stats` | `cargo run -p playact2-logger --example jsonl_and_stats` | JSON Lines logger, statistics observer, `LogReplay` |

```bash
cargo check --workspace --examples
cargo test -p playact2-xml --test upstream_examples
```

## Design documents

- [Core abstraction contracts](docs/design/milestone-1-abstractions.md)
- [Cross-validation against upstream v4.11.2 examples](docs/design/upstream-examples-cross-validation.md)
- [Own monitoring protocol (observation + interactive control)](docs/design/monitoring-protocol.md)
- [BT.CPP v4 compatible XML loader and writer](docs/design/xml-loader.md)
- [Optional logger and statistics observer](docs/design/logger.md)
- [Advanced built-in nodes](docs/design/advanced-nodes.md)
- [Scripting engine and Script nodes](docs/design/scripting.md)
- [Extra control nodes (ParallelAll/Switch2-6/SequenceWithMemory)](docs/design/extra-control-nodes.md)
- [Blackboard actions and update detection](docs/design/blackboard-actions.md)
- [Finally control node](docs/design/finally.md)
- [Loop node family](docs/design/loop-nodes.md)
- [Queue nodes (PopFromQueue/QueueSize/ConsumeQueue)](docs/design/queue-nodes.md)
- [Pre/postconditions (script attributes + Guard/Hook compilation)](docs/design/conditions.md)
- [Async adapter (AsyncNodeAdapter)](docs/design/async-adapter.md)
- [Config loaders and writers (JSON/YAML/TOML/RON)](docs/design/config-loaders.md)
- [TestNode (configurable test/mock action)](docs/design/test-node.md)
- [Runtime Guard/Hook injection](docs/design/runtime-injection.md)
- [SubTreeRef runtime resolution](docs/design/subtree-runtime.md)

## Intentional differences from upstream

- `Status { Success, Failure, Running, Skipped }` is separated from runtime `NodeState { Idle, Running,
  Success, Failure, Skipped }` (nodes never return `Idle`; control nodes may propagate `Skipped`).
- Pre/postconditions can be native Rust `Guard`/`Hook` or script attributes compiled via
  `playact2-script::ScriptConditionCompiler`; XML script-condition attributes are opt-in via
  `with_script_conditions()`.
- Subtrees use a shared blackboard model with load-time port pointer remapping; `_autoremap` is identity.
  See the cross-validation report for consequences versus upstream per-subtree blackboards.
- Script assignment requires `:=` to create new entries; `=` only updates existing entries.
- Groot2 wire protocol is intentionally not implemented; playact2 provides its own WebSocket protocol.
- Unified `Error` / `NodeError` (`Result`, no panics); zero third-party dependencies in the core.

## Tests

```bash
cargo test --workspace
cargo test -p playact2-logger --features sqlite
```

Currently **614 integration tests + 3 `compile_fail` doc-tests** (617 total with default features;
`--features sqlite` adds 3 `SqliteLogger` tests, 620 total). Coverage includes core contracts/state
machine, macros, built-in/advanced/extra control nodes, closure nodes, blackboard actions/events/
subscriptions, loops/queues, script expressions/enums/functions/conditions/TestNode substitution, XML
and config loaders/writers, runtime subtree resolution, Factory registry/unregister, runtime Guard/Hook
injection and removal, observer lifecycle, monitoring protocol observation/interaction/recording/replay,
TLS, shutdown, audit metadata/timestamps/command audit/heartbeat/handshake timeout, logger backends
(JSONL/StdCout/Minitrace/FileLogger2/SQLite), statistic queries, and 10 upstream v4.11.2 example
cross-validation tests.

## License and attribution

- Licensed under Apache-2.0.
- Interfaces and behavior semantics reference [BehaviorTree.CPP](https://github.com/BehaviorTree/BehaviorTree.CPP)
  (MIT License), see [NOTICE](NOTICE); no C++ source was copied and tests/test data are independently written.
