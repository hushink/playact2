# playact2

playact2 is a type-safe behavior tree engine for Rust developers, inspired by the runtime semantics of BehaviorTree.CPP v4, with optional XML, configuration, scripting, monitoring, and logging crates.

English | [简体中文](README.zh-CN.md)

## Quick start

Prerequisites: Rust 1.95 or newer (edition 2024).

Run the minimal example from the repository root:

```bash
cargo run -p playact2 --example quick_start
```

Expected output:

```text
tick result: Success
done = Some(true)
```

The crates are not published to crates.io yet; depend on the core library by path (adjust the path to your checkout):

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

See the [usage guide](docs/usage.md) for the full walkthrough.

## Features

- **Type-safe behavior tree modeling**: typed blackboard keys (`Key<T>`), strongly typed ports (`Input<T>` / `Output<T>` / `InOut<T>`), `#[derive(BTNode)]` for node manifests and defaults, separated `Status` / `NodeState`, and a core runtime with no third-party dependencies by default (aside from build-time proc-macro dependencies of `playact2-macros`; optional `serde` feature derives serialization for status/metadata enums).
- **Complete runtime and node library**: built-in control, decorator, loop, queue, blackboard, async, and subtree nodes; injectable `Clock` (`ManualClock`), `Executor` (`ManualExecutor`), and `Observer`; `blackboard_mut()` returns a `BlackboardMut` guard whose mutations emit exactly one `BlackboardChanged` observer event per successful write (no silent write path); runtime guards/hooks, per-node status subscriptions, input port subscriptions (`Input::subscribe`), blackboard write timestamps (`Blackboard::get_stamped`), path/predicate queries (`Tree::nodes_by_path`/`nodes_by_kind`/`nodes_where`), `BlackboardSnapshot::get_as`, tick monitor, snapshot/backup recovery, and interruptible sleep/wakeup; typed ports convert string blackboard entries via `PortValue` (built-in numeric/bool types convert automatically); closure nodes and callback adapters (`action_fn`/`condition_fn`/`decorator_fn`, `FnNode`, `guard_fn`/`hook_fn`/`before_tick_fn`, `observer_fn`/`ObserverFn`, `async_action_fn`/`AsyncNodeAdapter::from_fns`) let `FnMut` closures capture per-instance state; `future_action`/`AsyncNodeAdapter::from_future` adapt `Future`s directly (waker wakes `WakeUpSignal`); control-node helpers `RunningChild`/`ChildStatusCounts`/`halt_children`/`reset_children`.
- **BehaviorTree.CPP v4 interop and multi-format definitions**: `playact2-xml` reads and writes BT.CPP v4 compatible XML (namespaces, `<include>`, explicit node syntax `<Action ID="...">`, subtree port remapping and script bare-key rewriting, legacy `@key` root/global blackboard prefixes in ports, scripts and blackboard APIs, models/metadata, opt-in name validation, `verify_xml` with line numbers plus XSD/Schematron generation, `write_tree_xml` runtime export); `playact2-config` supports JSON, YAML, TOML, and RON plus typed-envelope blackboard/tree JSON export/import (`BlackboardJsonCodec`) and upstream wire-format helpers (`export_blackboard_json_compat` etc.); `playact2-script` provides script expressions, conditions, and action nodes.
- **Decision/execution separation**: `AsyncNodeAdapter` wraps async or long-running actions as regular nodes, working with `ThreadExecutor`, cancellation tokens, and delayed tasks for cooperative cancellation and preemption; the optional `playact2-tokio` crate packages a safe tokio bridge node (explicit runtime `Handle`, generation-guarded progress channel, cancellation and abort on halt/drop).
- **Own monitoring protocol**: WebSocket + JSON (`protocol_version = 1`, not Groot2-compatible) with a single protocol for tree/blackboard observation, node models, client-subscribed resolved port values with filtering/throttling and recording/replay, XML/tree-definition providers, pause/step/node/port/script breakpoints, live editing, online tree replacement and halt, event recording and replay, and audit recording/replay, plus heartbeat, unified handshake timeout, cross-origin `Origin` validation, custom authenticators or static token, connection/message/queue limits, and optional TLS / mTLS.
- **Optional logging, statistics, and replay**: `playact2-logger` offers JSON Lines logging and offline replay, `StatisticsObserver`, `StdCoutLogger`, `MinitraceLogger`, `FileLogger2` (`.btlog`), and `SqliteLogger` behind the `sqlite` feature; file logging supports rotation and cross-process locking; `playact2-tracing` provides a `tracing`-based `TracingObserver` (tick span, node states, blackboard, and error events); `playact2-metrics` exports Prometheus-style counters and a tick-duration histogram.
- **Testing and tooling helpers**: `playact2-testkit` provides deterministic `TestTree` harnesses with manual clock/executor, scripted status nodes, event history, and state/blackboard assertions; `playact2-watch` provides a standard-library polling watcher for XML/config hot reload (optionally feeding monitor online tree replacement); `playact2-config`'s `schema` feature exports Draft 2020-12 JSON Schemas for tree configs and typed blackboard JSON.

## Workspace layout

| Crate | Purpose | README |
|---|---|---|
| `playact2` | Core `api` contracts, runtime, built-in nodes, re-exported `BTNode` macro | [crates/playact2/README.md](crates/playact2/README.md) |
| `playact2-macros` | `#[derive(BTNode)]` proc macro | [crates/playact2-macros/README.md](crates/playact2-macros/README.md) |
| `playact2-xml` | BT.CPP v4 compatible XML loader and writer | [crates/playact2-xml/README.md](crates/playact2-xml/README.md) |
| `playact2-config` | JSON / YAML / TOML / RON tree definition loader and writer | [crates/playact2-config/README.md](crates/playact2-config/README.md) |
| `playact2-script` | Script expression engine, script nodes, and pre/postcondition compiler | [crates/playact2-script/README.md](crates/playact2-script/README.md) |
| `playact2-monitor` | WebSocket + JSON monitoring protocol (observation, interactive control, audit replay) | [crates/playact2-monitor/README.md](crates/playact2-monitor/README.md) |
| `playact2-tokio` | Optional tokio bridge node (explicit `Handle`, generation-guarded progress, cancellation) | [crates/playact2-tokio/README.md](crates/playact2-tokio/README.md) |
| `playact2-runtime-xml` | Live runtime tree XML observer (`render_xml`) and loadable definition export | [crates/playact2-runtime-xml/README.md](crates/playact2-runtime-xml/README.md) |
| `playact2-lint` | XML linter with rule ids, severities, positions, and CLI | [crates/playact2-lint/README.md](crates/playact2-lint/README.md) |
| `playact2-logger` | Event loggers, audit, statistics, and offline replay | [crates/playact2-logger/README.md](crates/playact2-logger/README.md) |
| `playact2-tracing` | `tracing`-based Observer (tick span and structured events) | [crates/playact2-tracing/README.md](crates/playact2-tracing/README.md) |
| `playact2-graphviz` | Graphviz (DOT) export Observer | [crates/playact2-graphviz/README.md](crates/playact2-graphviz/README.md) |
| `playact2-visualizer` | Live tree visualizer Observer (terminal, interactive HTML file, browser WebSocket; feature-gated) | [crates/playact2-visualizer/README.md](crates/playact2-visualizer/README.md) |
| `playact2-visualizer-multi` | Multi-tree/multi-instance browser visualizer Observer (single WebSocket server with instance selector) | [crates/playact2-visualizer-multi/README.md](crates/playact2-visualizer-multi/README.md) |
| `playact2-testkit` | Deterministic test harness (`TestTree`, manual clock/executor, scripted nodes, assertions) | [crates/playact2-testkit/README.md](crates/playact2-testkit/README.md) |
| `playact2-metrics` | Prometheus-style metrics observer (tick counts, durations, state transitions, errors) | [crates/playact2-metrics/README.md](crates/playact2-metrics/README.md) |
| `playact2-watch` | Polling file watcher and hot-reload helper for XML/config definitions | [crates/playact2-watch/README.md](crates/playact2-watch/README.md) |

## Documentation and examples

- [Usage guide](docs/usage.md): crate selection, custom nodes, runtime, composites/decorators/loops/subtrees, XML/config, scripting, monitoring, logging/audit, the game battle commander case, the decision/execution separation case, and FAQ.
- [Built-in Node Reference](docs/builtin-nodes.md): meaning/semantics, ports, combinators, and usage examples for every built-in node (control, decorator, loop, action/blackboard, queue).
- [Cross-validation against upstream v4.11.2 official examples](docs/design/upstream-examples-cross-validation.md): behavior comparison for 11 upstream examples, XML opt-in options, and documented differences.
- Design documents live in [docs/design/](docs/design/); each crate README lists the relevant design documents. The full example list is in the usage guide and each crate README.

Common examples (run from the repository root):

| Example | Command | What it shows |
|---|---|---|
| Getting started | `cargo run -p playact2 --example quick_start` | Derived node, blackboard ports, `seq()` |
| Game battle commander | `cargo run -p playact2 --example battle_commander` | `ReactiveFallback` priority AI, typed ports, turn-based battle |
| Decision/execution split | `cargo run -p playact2 --example decision_execution_split` | `AsyncNodeAdapter` + `ThreadExecutor` long-running/delayed tasks, preemption, cooperative cancellation |
| Simple async decision | `cargo run -p playact2 --example simple_async_decision` | Minimal non-blocking tick loop with background executor task and decision/execution separation |
| Safe tokio decision/execution | `cargo run -p playact2 --example tokio_decision_execution` | Tokio runtime `Handle` injection, generation-guarded channels, cancellation, and paused-time test |
| Composite nodes | `cargo run -p playact2 --example composite_nodes` | Sequence/Fallback/ReactiveSequence/Parallel/ParallelAll/Switch2/IfThenElse/WhileDoElse |
| Decorator nodes | `cargo run -p playact2 --example decorator_nodes` | Inverter/ForceSuccess/ForceFailure/Repeat/RetryUntilSuccessful/RunOnce/Timeout/Delay/Finally/ManualSelector |
| Subtrees | `cargo run -p playact2-xml --example subtree_usage` | Multi-tree XML, port remapping, subtree boundaries and reports |
| Nested subtrees (XML) | `cargo run -p playact2-xml --example nested_subtree_usage` | Three-level `<SubTree>` nesting, model default ports, layer-by-layer remapping |
| Nested subtrees (code) | `cargo run -p playact2 --example nested_subtree` | Pure-Rust three-level `SubTreeRef` nesting, model default ports, layer-by-layer remapping |
| Graphviz export preview | `cargo run -p playact2-graphviz --example preview` | Writes and prints a DOT graph of the 27-node tactical showcase with unified ellipse nodes and live state fill colors |
| Visualizer preview | `cargo run -p playact2-visualizer --features browser --example preview` | Interactive dark graph over WebSocket (and terminal/file backends) ticking the same 27-node showcase; swap `browser` for `terminal` or `file` |
| Multi-tree visualizer preview | `cargo run -p playact2-visualizer-multi --example multi_agents` | Three live instances (27-node commander plus two same-definition scouts with phase offsets), interactive instance selector and mid-run instance removal |

## Intentional differences from upstream

- `Status { Success, Failure, Running, Skipped }` is separated from runtime `NodeState { Idle, Running, Success, Failure, Skipped }`: nodes never return `Idle`, and control nodes may propagate `Skipped`.
- Pre/postconditions can be native Rust `Guard`/`Hook` or XML script attributes compiled by `playact2-script::ScriptConditionCompiler`; `XmlLoader` rejects script attributes by default unless `with_script_conditions()` is enabled.
- Subtrees use a shared blackboard with load-time port remapping, and `_autoremap` is treated as identity; bare keys in subtree scripts (condition attributes and `Script`/`ScriptCondition`/`Precondition`) are rewritten to `{port}` pointer targets at expansion/instantiation time (literal port remappings are not rewritten); see the cross-validation report for differences from upstream's per-subtree blackboards.
- Scripts use native Rhai syntax (`let` declares variables; blackboard variables are preloaded and written back); this replaces the upstream BehaviorTree.CPP script dialect. The upstream `@key` root/global identifier prefix is accepted and resolves to `key` on the shared blackboard; `{@key}` port pointers, `Key::new("@key")` and blackboard APIs behave the same way.
- JSON export/import offers two formats: the typed envelope (`BlackboardJsonCodec`: `{"__type","value"}` per entry, custom converters) and BehaviorTree.CPP-compatible plain JSON (`export_blackboard_json_compat` / `import_blackboard_json_compat` / `export_tree_json_compat` / `import_tree_json_compat`). Because playact2 uses one shared blackboard, tree JSON has a single entry keyed by tree ID instead of upstream's per-subtree map.
- Port text parsing supports upstream's `json:` literal prefix (`parse_port_text` routes it to `PortValue::from_port_json`, defaulting to `from_port_str`). Upstream polymorphic ports (`registerPolymorphicCast`), generic `AnyTypeAllowed` ports and locked port content (`getLockedPortContent`) have no Rust equivalent (use strongly typed ports, `PortValue`, `SimplePorts`, or `InOut::modify`).
- `ManualSelector` uses a `selection` port instead of upstream's ncurses UI; `StdCoutLogger` keeps playact2's own line format (API/role compatible, not byte-identical).
- The Groot2 wire protocol is intentionally not implemented; playact2 provides its own WebSocket + JSON monitoring protocol. Errors use unified `Error` / `NodeError` results.

## Development

```bash
cargo check --workspace --examples
cargo test --workspace
cargo test -p playact2-logger --features sqlite
cargo clippy --workspace --lib -- -D warnings
cargo clippy --workspace --examples -- -D warnings
```

License and dependency compliance checks (run on Linux/macOS or Git Bash; CI uses Ubuntu with pinned `cargo-deny`/`cargo-about` versions):

```bash
cargo deny --all-features --locked --workspace check bans licenses sources
cargo deny --all-features --locked --workspace check advisories
CARGO_ABOUT_ARGS="--all-features --threshold 0.9" bash scripts/rust-license-files.sh generate
CARGO_ABOUT_ARGS="--all-features --threshold 0.9" bash scripts/rust-license-files.sh check
```

After changing dependencies, run `generate` to refresh each crate's `LICENSE` and `NOTICE`; the CI pull-request check verifies they match `Cargo.lock`.

### Releasing

Releases are driven by `.github/workflows/release-plz.yml` (release-plz 0.4.3) and only happen after a release PR is reviewed and merged:

- On pushes to `main`, `release-pr` updates versions and each crate's `CHANGELOG.md` from conventional commits and opens or updates the release PR; the `release` job publishes, tags, and creates GitHub Releases only after that release PR is merged (`release_always = false`).
- Merge release PRs with **Create a merge commit**, not squash or rebase; otherwise the PR-to-commit association cannot be detected.
- Release PRs are created with `RELEASE_PLZ_TOKEN` (a fine-grained PAT with Contents and Pull requests read/write), so other workflows such as the license checks are triggered normally. The default `GITHUB_TOKEN` would not trigger them.
- All crates share `[workspace.package].version` and are released together. On `0.x`, `feat:` commits bump the patch version by default; `cargo-semver-checks` detects API breakage, and `release-plz set-version` can override the computed version when needed.
- The first release also runs through GitHub Actions: set repository Variable `RELEASE_PLZ_FIRST_PUBLISH=true` and Secret `CARGO_REGISTRY_TOKEN`; after the release PR is merged, the release job publishes all new crates with the registry token (crates.io trusted publishing cannot create brand-new crates).
- After the first release, set `RELEASE_PLZ_FIRST_PUBLISH=false` or delete it and remove `CARGO_REGISTRY_TOKEN`; subsequent releases use crates.io Trusted Publishing (OIDC via `id-token: write`). Configure trusted publishing in crates.io for every crate, pointing at repository `hushink/playact2` and workflow `release-plz.yml`.
- Preview local version and changelog edits with `release-plz update --allow-dirty` (`cargo-semver-checks` is required once a version has been published).

## Security

Do not report security vulnerabilities in public issues. Use the private GitHub Security
Advisories channel described in [SECURITY.md](SECURITY.md).

## License and attribution

Licensed under Apache-2.0, see [LICENSE](LICENSE) and [NOTICE](NOTICE). Each crate directory also carries its own `LICENSE` and a `NOTICE` listing that crate's third-party dependencies, so both are included in the published package.

Interfaces and behavior semantics reference [BehaviorTree.CPP](https://github.com/BehaviorTree/BehaviorTree.CPP) v4 (MIT License); no C++ source was copied, and tests and test data are independently written.
