# playact2

playact2 is a type-safe behavior tree engine for Rust developers, inspired by the runtime semantics of BehaviorTree.CPP v4, with optional crates for XML, configuration, scripting, monitoring, logging, metrics, visualization, and testing.

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2.svg)](https://crates.io/crates/playact2)
[![docs.rs](https://docs.rs/playact2/badge.svg)](https://docs.rs/playact2)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

English | [简体中文](README.zh-CN.md)

## Quick start

Prerequisites: Rust 1.95 or newer (edition 2024).

Add the core crate from crates.io:

```bash
cargo add playact2
```

Save this program as `src/main.rs`:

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

The same program ships as the `quick_start` example. From a repository checkout you can run it directly with `cargo run -p playact2 --example quick_start`. See the [usage guide](docs/usage.md) for the full walkthrough.

## Features

- **Type-safe modeling** — typed blackboard keys (`Key<T>`), strongly typed ports (`Input<T>` / `Output<T>` / `InOut<T>`), `#[derive(BTNode)]` with compile-time port validation, and `Status` separated from runtime `NodeState`. The core runtime has no third-party dependencies by default (apart from the `playact2-macros` proc-macro build dependency); the optional `serde` feature derives serialization for status and metadata enums.
- **Complete runtime and node library** — built-in control, decorator, loop, queue, blackboard, async, and subtree nodes; injectable `Clock` (`ManualClock`), `Executor` (`ManualExecutor`), and `Observer`; a `BlackboardMut` guard that emits one `BlackboardChanged` event per successful write; runtime guards/hooks, subscriptions, snapshots and backup/restore, interruptible sleep/wakeup, closure nodes, and async/`Future` adapters. `AsyncNodeAdapter` separates decision from execution for long-running tasks with cooperative cancellation and preemption, and [`playact2-tokio`](crates/playact2-tokio/README.md) provides a safe tokio bridge node.
- **BehaviorTree.CPP v4 interop** — [`playact2-xml`](crates/playact2-xml/README.md) reads and writes BT.CPP v4 compatible XML (namespaces, `<include>`, subtree port remapping, `verify_xml`, XSD/Schematron generation); [`playact2-config`](crates/playact2-config/README.md) loads JSON, YAML, TOML, and RON tree definitions; [`playact2-script`](crates/playact2-script/README.md) evaluates Rhai script expressions, conditions, and action nodes.
- **Live monitoring and visualization** — [`playact2-monitor`](crates/playact2-monitor/README.md) implements a WebSocket + JSON protocol (`protocol_version = 1`, not Groot2-compatible) for tree/blackboard observation, breakpoints, live editing, online tree replacement, and event/audit recording and replay, with optional TLS/mTLS and authentication. [`playact2-visualizer`](crates/playact2-visualizer/README.md) renders a live tree in the terminal, an interactive HTML file, or a browser over WebSocket; [`playact2-visualizer-multi`](crates/playact2-visualizer-multi/README.md) serves multiple tree instances to one browser page with an instance selector.
- **Logging, metrics, and tracing** — [`playact2-logger`](crates/playact2-logger/README.md) provides JSON Lines logs and offline replay, `StatisticsObserver`, `StdCoutLogger`, `MinitraceLogger`, `FileLogger2` (`.btlog`), and optional `SqliteLogger` behind the `sqlite` feature; [`playact2-metrics`](crates/playact2-metrics/README.md) exports Prometheus-style counters and tick-duration histograms; [`playact2-tracing`](crates/playact2-tracing/README.md) emits `tracing` spans and events; [`playact2-graphviz`](crates/playact2-graphviz/README.md) exports DOT graphs.
- **Tooling and testing** — [`playact2-lint`](crates/playact2-lint/README.md) checks XML with rule IDs, severities, source positions, and a CLI; [`playact2-testkit`](crates/playact2-testkit/README.md) provides deterministic `TestTree` harnesses with manual clock/executor, scripted status nodes, and assertions; [`playact2-watch`](crates/playact2-watch/README.md) polls XML/config files for hot reload; `playact2-config`'s `schema` feature exports Draft 2020-12 JSON Schemas for tree configs and typed blackboard JSON.

## Workspace crates

All workspace crates are published on crates.io. Each crate README covers its installation, usage, configuration, and API.

| Crate | Purpose |
|---|---|
| [`playact2`](crates/playact2/README.md) | Core `api` contracts, runtime, built-in nodes, and the re-exported `BTNode` macro |
| [`playact2-macros`](crates/playact2-macros/README.md) | `#[derive(BTNode)]` procedural macro |
| [`playact2-xml`](crates/playact2-xml/README.md) | BehaviorTree.CPP v4 compatible XML loader and writer |
| [`playact2-config`](crates/playact2-config/README.md) | JSON / YAML / TOML / RON tree definition loader and writer (optional `schema` JSON Schema export) |
| [`playact2-script`](crates/playact2-script/README.md) | Rhai-based script expression engine, script nodes, and pre/postcondition compiler |
| [`playact2-monitor`](crates/playact2-monitor/README.md) | WebSocket + JSON monitoring protocol (observation, interactive control, audit replay) |
| [`playact2-tokio`](crates/playact2-tokio/README.md) | Optional tokio bridge node (explicit `Handle`, generation-guarded progress, cancellation) |
| [`playact2-runtime-xml`](crates/playact2-runtime-xml/README.md) | Live runtime tree XML observer (`render_xml`) and loadable definition export |
| [`playact2-logger`](crates/playact2-logger/README.md) | Event loggers, audit, statistics, and offline replay |
| [`playact2-tracing`](crates/playact2-tracing/README.md) | `tracing`-based observer (tick span and structured events) |
| [`playact2-metrics`](crates/playact2-metrics/README.md) | Prometheus-style metrics observer (tick counts, durations, state transitions, errors) |
| [`playact2-graphviz`](crates/playact2-graphviz/README.md) | Graphviz (DOT) export observer |
| [`playact2-visualizer`](crates/playact2-visualizer/README.md) | Live tree visualizer observer (terminal, interactive HTML file, browser WebSocket; feature-gated) |
| [`playact2-visualizer-multi`](crates/playact2-visualizer-multi/README.md) | Multi-tree/multi-instance browser visualizer observer (single WebSocket server with instance selector) |
| [`playact2-lint`](crates/playact2-lint/README.md) | XML linter with rule IDs, severities, positions, and CLI |
| [`playact2-testkit`](crates/playact2-testkit/README.md) | Deterministic test harness (`TestTree`, manual clock/executor, scripted nodes, assertions) |
| [`playact2-watch`](crates/playact2-watch/README.md) | Polling file watcher and hot-reload helper for XML/config definitions |

## Documentation and examples

- [Usage guide](docs/usage.md): crate selection, custom nodes, runtime, composites/decorators/loops/subtrees, XML/config, scripting, monitoring, logging/audit, the game battle commander case, the decision/execution separation case, and FAQ.
- [Built-in Node Reference](docs/builtin-nodes.md): meaning/semantics, ports, combinators, and usage examples for every built-in node (control, decorator, loop, action/blackboard, queue).
- [Cross-validation against upstream v4.11.2 official examples](docs/design/upstream-examples-cross-validation.md): behavior comparison for 11 upstream examples, XML opt-in options, and documented differences.
- Design documents live in [docs/design/](docs/design/); each crate README lists the relevant design documents. The full example list is in the usage guide and each crate README.

Common examples (run from the repository root):

| Example | Command | What it shows |
|---|---|---|
| [Getting started](crates/playact2/examples/quick_start.rs) | `cargo run -p playact2 --example quick_start` | Derived node, blackboard ports, `seq()` |
| [Game battle commander](crates/playact2/examples/battle_commander.rs) | `cargo run -p playact2 --example battle_commander` | `ReactiveFallback` priority AI, typed ports, turn-based battle |
| [Decision/execution split](crates/playact2/examples/decision_execution_split.rs) | `cargo run -p playact2 --example decision_execution_split` | `AsyncNodeAdapter` + `ThreadExecutor` long-running/delayed tasks, preemption, cooperative cancellation |
| [Simple async decision](crates/playact2/examples/simple_async_decision.rs) | `cargo run -p playact2 --example simple_async_decision` | Minimal non-blocking tick loop with background executor task and decision/execution separation |
| [Safe tokio decision/execution](crates/playact2/examples/tokio_decision_execution.rs) | `cargo run -p playact2 --example tokio_decision_execution` | Tokio runtime `Handle` injection, generation-guarded channels, cancellation, and paused-time test |
| [Composite nodes](crates/playact2/examples/composite_nodes.rs) | `cargo run -p playact2 --example composite_nodes` | Sequence/Fallback/ReactiveSequence/Parallel/ParallelAll/Switch2/IfThenElse/WhileDoElse |
| [Decorator nodes](crates/playact2/examples/decorator_nodes.rs) | `cargo run -p playact2 --example decorator_nodes` | Inverter/ForceSuccess/ForceFailure/Repeat/RetryUntilSuccessful/RunOnce/Timeout/Delay/Finally/ManualSelector |
| [Subtrees](crates/playact2-xml/examples/subtree_usage.rs) | `cargo run -p playact2-xml --example subtree_usage` | Multi-tree XML, port remapping, subtree boundaries and reports |
| [Nested subtrees (XML)](crates/playact2-xml/examples/nested_subtree_usage.rs) | `cargo run -p playact2-xml --example nested_subtree_usage` | Three-level `<SubTree>` nesting, model default ports, layer-by-layer remapping |
| [Nested subtrees (code)](crates/playact2/examples/nested_subtree.rs) | `cargo run -p playact2 --example nested_subtree` | Pure-Rust three-level `SubTreeRef` nesting, model default ports, layer-by-layer remapping |
| [Graphviz export preview](crates/playact2-graphviz/examples/preview.rs) | `cargo run -p playact2-graphviz --example preview` | Writes and prints a DOT graph of the 27-node tactical showcase with unified ellipse nodes and live state fill colors |
| [Visualizer preview](crates/playact2-visualizer/examples/preview.rs) | `cargo run -p playact2-visualizer --features browser --example preview` | Interactive dark graph over WebSocket (and terminal/file backends) ticking the same 27-node showcase; swap `browser` for `terminal` or `file` |
| [Multi-tree visualizer preview](crates/playact2-visualizer-multi/examples/multi_agents.rs) | `cargo run -p playact2-visualizer-multi --example multi_agents` | Three live instances (27-node commander plus two same-definition scouts with phase offsets), interactive instance selector and mid-run instance removal |

## Intentional differences from upstream

- **Separate `Status` and `NodeState`** — `Status { Success, Failure, Running, Skipped }` is separated from runtime `NodeState { Idle, Running, Success, Failure, Skipped }`: nodes never return `Idle`, and control nodes may propagate `Skipped`.
- **Pre/postconditions** — Use native Rust `Guard`/`Hook` or XML script attributes compiled by `playact2-script::ScriptConditionCompiler`; `XmlLoader` rejects script attributes by default unless `with_script_conditions()` is enabled.
- **Subtrees** — Subtrees use a shared blackboard with load-time port remapping, and `_autoremap` is treated as identity; bare keys in subtree scripts (condition attributes and `Script`/`ScriptCondition`/`Precondition`) are rewritten to `{port}` pointer targets at expansion/instantiation time (literal port remappings are not rewritten); see the cross-validation report for differences from upstream's per-subtree blackboards.
- **Scripts** — Scripts use native Rhai syntax (`let` declares variables; blackboard variables are preloaded and written back); this replaces the upstream BehaviorTree.CPP script dialect. The upstream `@key` root/global identifier prefix is accepted and resolves to `key` on the shared blackboard; `{@key}` port pointers, `Key::new("@key")` and blackboard APIs behave the same way.
- **JSON export/import** — Two formats are available: the typed envelope (`BlackboardJsonCodec`: `{"__type","value"}` per entry, custom converters) and BehaviorTree.CPP-compatible plain JSON (`export_blackboard_json_compat` / `import_blackboard_json_compat` / `export_tree_json_compat` / `import_tree_json_compat`). Because playact2 uses one shared blackboard, tree JSON has a single entry keyed by tree ID instead of upstream's per-subtree map.
- **Port text parsing** — Supports upstream's `json:` literal prefix (`parse_port_text` routes it to `PortValue::from_port_json`, defaulting to `from_port_str`). Upstream polymorphic ports (`registerPolymorphicCast`), generic `AnyTypeAllowed` ports, and locked port content (`getLockedPortContent`) have no Rust equivalent (use strongly typed ports, `PortValue`, `SimplePorts`, or `InOut::modify`).
- **`ManualSelector` and `StdCoutLogger`** — `ManualSelector` uses a `selection` port instead of upstream's ncurses UI; `StdCoutLogger` keeps playact2's own line format (API/role compatible, not byte-identical).
- **Monitoring protocol** — The Groot2 wire protocol is intentionally not implemented; playact2 provides its own WebSocket + JSON monitoring protocol. Errors use unified `Error` / `NodeError` results.

## Development

CI runs the workspace tests with all features on Ubuntu, Windows, and macOS (stable and Rust 1.95.0 MSRV) and runs Clippy with warnings denied.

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

Do not report security vulnerabilities in public issues. Use the private GitHub Security Advisories channel described in [SECURITY.md](SECURITY.md).

## License and attribution

Licensed under Apache-2.0, see [LICENSE](LICENSE) and [NOTICE](NOTICE). Each crate directory also carries its own `LICENSE` and a `NOTICE` listing that crate's third-party dependencies, so both are included in the published package.

Interfaces and behavior semantics reference [BehaviorTree.CPP](https://github.com/BehaviorTree/BehaviorTree.CPP) v4 (MIT License); no C++ source was copied, and tests and test data are independently written.
