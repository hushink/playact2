# playact2-monitor

`playact2`'s own monitoring protocol implementation: WebSocket + JSON, a single protocol (`protocol_version = 1`, not compatible with Groot2) that provides tree/blackboard observation, interactive control, event recording, and audit replay, plus multi-tree selection via `MultiMonitor` and `MonitorServer::bind_multi`.

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2-monitor.svg)](https://crates.io/crates/playact2-monitor)
[![docs.rs](https://docs.rs/playact2-monitor/badge.svg)](https://docs.rs/playact2-monitor)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

English | [简体中文](https://github.com/hushink/playact2/blob/main/crates/playact2-monitor/README.zh-CN.md)

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [Monitoring Protocol Design Document](https://github.com/hushink/playact2/blob/main/docs/design/monitoring-protocol.md)

## Installation and quick start

Prerequisites: Rust 1.95 or newer (edition 2024). The monitor server requires a Tokio runtime.

Add the crates from crates.io:

```bash
cargo add playact2 playact2-monitor
cargo add tokio --features macros,rt
```

Wire in the `Monitor` observer, run an interactive host loop, record events, and start a WebSocket server that can shut down gracefully:

```rust
use playact2::{Key, NodeState, TreeBuilder, always_success, seq, set_blackboard};
use playact2_monitor::{Monitor, MonitorServer, MonitorServerConfig};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(
            seq()
                .child(set_blackboard("answer", "42"))
                .child(always_success()),
        )?;
    tree.set_blackboard(&Key::<i32>::new("counter"), 1)?;

    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

    monitor.start_recording();
    if monitor.before_tick(&mut tree) {
        assert_eq!(tree.tick_once()?, NodeState::Success);
    }
    monitor.stop_recording();

    let server = MonitorServer::bind(MonitorServerConfig::loopback(0), monitor).await?;
    let addr = server.local_addr()?;
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let handle = tokio::spawn(async move {
        server
            .run_with_shutdown(async {
                let _ = shutdown_rx.await;
            })
            .await
    });
    println!("monitor server listening on ws://{addr}");
    let _ = shutdown_tx.send(());
    handle.await??;
    Ok(())
}
```

Run the example from the repository root (an optional port argument selects a custom listen port; 0/omitted uses an OS-assigned port; prints the listening address and then shuts down gracefully immediately):

```bash
cargo run -p playact2-monitor --example monitor_server -- 1667
```

## Capabilities overview

- **Observation and snapshots**: tree snapshots, blackboard snapshots, and status event streams; every successful blackboard write emits `BlackboardChanged` (including `blackboard_mut()` guards, ports, scripts, built-ins, and online edits), so the blackboard mirror tracks all writes after attaching; `MonitorObserver` hooks in as a tree observer and automatically publishes the tree snapshot via `Observer::on_tree_snapshot`, static metadata via `Observer::on_tree_structure`, and initial/runtime blackboards via `Observer::on_blackboard_snapshot`; `Monitor::before_tick` drives the interactive host loop.
- **Resolved port values and models (client-subscribed)**: `get_tree_metadata` returns registration names and raw port bindings; `get_node_models` returns node/port declarations after `Monitor::set_node_models(factory.node_models())`; `subscribe_port_values { enabled: true }` returns `port_values_snapshot` and then per-tick `port_values` carrying strongly typed resolved `Input`/`Output`/`InOut` values (`port`, `key`, `direction`, `value`, `source`, `tick_seq`). Capture stays enabled while `MonitorObserver` is attached even with no subscribers, so a late client immediately gets the latest snapshot; subscribing only controls streaming pushes. `get_port_values` pulls a snapshot on demand, while `set_port_value_filter` filters by node/port and optionally coalesces pushes by `min_interval_ms`; custom types use registered codecs, and clients that never subscribe receive no new messages.
- **XML and tree definition**: host-registered `Monitor::set_runtime_xml_provider` / `set_tree_definition_provider` back `get_runtime_xml` / `get_tree_definition` (for example wrapping `RuntimeXmlObserver`); missing providers return explicit `*_unavailable` errors.
- **Multi-tree observation**: `MultiMonitor` keeps an independent `Monitor` per named tree (isolated node ids, blackboard mirrors, control state, recordings, and event streams); `MonitorServer::bind_multi` exposes them over one WebSocket endpoint with `multi_tree` capability, `list_trees` / `tree_list`, and `select_tree` / `tree_selected` messages (the selected tree applies to the connection until switched; before selection other commands return `tree_not_selected`, unknown names return `unknown_tree`).
- **Interactive control and debugging**: pause/resume/step, node event/tick breakpoints, blackboard key change breakpoints, port value breakpoints (`port_value`, evaluated at tick end), script line breakpoints (`script_line`, pauses inside script evaluation via `playact2-script` checkpoints), online blackboard edit/delete/clear, online `halt` of the entire tree or a node, and atomic whole-tree replacement (`replace_tree_definition` with a host `set_tree_rebuilder`).
- **Recording and replay**: `Replay` / `ReplayState` offline replay and JSON persistence; `AuditRecording` (initial snapshots + events with `elapsed_us`/`tick_duration_us` + control command audit `ControlAuditRecord`/`ControlAuditAction`) and `AuditReplay`/`AuditReplayState`; resolved port values are recorded separately as `RecordedPortValues` (`recorded_port_values` / `replay_port_values` / `get_port_values_recording` / `PortValuesReplayState`); the protocol provides `get_audit_recording`, `set_event_timestamps`, and `timestamped_event`.
- **Server and security**: `MonitorServer` provides a loopback configuration by default, and non-loopback use requires a static token or custom authenticator (`MonitorServerConfig::new_with_authenticator` / `with_authenticator`; `MonitorAuthRequest` exposes peer address, path, query, handshake headers, and the `hello` token); listen port is configurable via `loopback(port)`, `new(addr, token)`, or `with_port(port)` (0 = OS-assigned, resolved by `local_addr()`); `MonitorServerConfig::with_tls_pem`/`with_tls_files` enable `wss://`; `with_heartbeat_interval` configures heartbeats and `with_handshake_timeout` configures the handshake timeout; `run_with_shutdown` provides graceful shutdown.
- **Extension points**: `MonitorValueCodec`/`JsonValueCodec<T>` provide encoding/decoding for custom blackboard types (`set_in_blackboard` receives `&mut BlackboardMut<'_>`); `Monitor::with_buffer_capacities` configures broadcast buffers, and `set_recording_limit` sets the recording event limit.

## Related documentation and license

See the [Monitoring Protocol Design Document](https://github.com/hushink/playact2/blob/main/docs/design/monitoring-protocol.md) for protocol messages, schemas, and control semantics, and Section 13 of the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) for host integration steps.

Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
