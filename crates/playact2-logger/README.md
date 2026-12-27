# playact2-logger

Optional logging, auditing, statistics, and offline replay crate for `playact2`, providing a JSON Lines logger, a statistics observer, and BehaviorTree.CPP v4-aligned `StdCoutLogger`, `MinitraceLogger`, `FileLogger2` (`.btlog`), and an optional SQLite logger.

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2-logger.svg)](https://crates.io/crates/playact2-logger)
[![docs.rs](https://docs.rs/playact2-logger/badge.svg)](https://docs.rs/playact2-logger)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

English | [简体中文](https://github.com/hushink/playact2/blob/main/crates/playact2-logger/README.zh-CN.md)

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [Logger Design Document](https://github.com/hushink/playact2/blob/main/docs/design/logger.md)

## Installation and quick start

Prerequisites: Rust 1.95 or newer (edition 2024).

Add the crates from crates.io:

```bash
cargo add playact2 playact2-logger
```

The optional `sqlite` feature enables `SqliteLogger`:

```bash
cargo add playact2-logger --features sqlite
```

Write a JSON Lines log, read statistics, and reconstruct state offline:

```rust
use playact2::{NodeState, TreeBuilder, always_success, seq, set_blackboard};
use playact2_logger::{
    JsonlLogger, LogReplay, LogReplayState, StatisticsObserver, read_jsonl_file,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let stats = StatisticsObserver::new();
    let handle = stats.handle();

    {
        let logger = JsonlLogger::to_file("run.jsonl")?;
        let mut tree = TreeBuilder::new()
            .with_observer(Box::new(logger))
            .with_observer(Box::new(stats))
            .build(
                seq()
                    .child(set_blackboard("count", "42"))
                    .child(always_success()),
            )?;
        assert_eq!(tree.tick_once()?, NodeState::Success);
    }

    let snapshot = handle.stats();
    println!(
        "ticks_started={}, ticks_finished={}, nodes={}",
        snapshot.ticks_started,
        snapshot.ticks_finished,
        snapshot.nodes.len()
    );

    let lines = read_jsonl_file("run.jsonl")?;
    let mut replay = LogReplay::new(lines);
    let state: &LogReplayState = replay.finish();
    println!(
        "replayed ticks={} events={} root={:?}",
        state.tick_sequence, state.events_applied, state.root_state
    );
    Ok(())
}
```

Run the example from the repository root (writes a temporary log and cleans it up afterward):

```bash
cargo run -p playact2-logger --example jsonl_and_stats
```

## Capabilities overview

- **`JsonlLogger`**: JSON Lines event logging; `to_file`, `append_file`, `to_rotating_file`, `to_rotating_file_with_backups`, `stdout`, and any `Write + Send` target; rotating files use `<path>.lock` for cross-process mutual exclusion.
- **Auditing and time**: `set_enabled`, `enable_transition_to_idle`, `set_timestamp_type` (`TimestampType::{Absolute, Relative}`), `set_audit_metadata`/`with_audit_metadata`; audit lines `AuditLogLine` and `read_audit_jsonl`/`read_audit_jsonl_file`.
- **Readback and statistics**: `read_jsonl`/`read_jsonl_file`, `LogReplay`/`LogReplayState`; `StatisticsObserver` records node/tree statistics (`current_status`, `last_result`, `transitions_count`, `last_timestamp`), supports queries by path/`NodeId`, and provides `reset_statistics`.
- **Upstream-aligned backends**: `StdCoutLogger` (API/role-compatible; line format is playact2's own `[  0.000043] [path] IDLE -> SUCCESS` without ANSI colors, not byte-identical to upstream), `MinitraceLogger` (Chrome Trace JSON), `FileLogger2` + `read_btlog`/`read_btlog_file` (`.btlog` protocol 1 binary format); the `sqlite` feature provides `SqliteLogger` (SQLite session/node/transition tables, append sessions, `additional_callback`, `exec_sql_statement`).
- **Custom value encoding**: `LogValueCodec` / `JsonLogValueCodec<T>` with `with_value_codec`/`with_json_value_codec` to log custom blackboard types.

## Related documentation and license

See Section 14 of the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) for usage and audit configuration, and the [Logger Design Document](https://github.com/hushink/playact2/blob/main/docs/design/logger.md) for log formats and API details.

Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
