# playact2-metrics

Prometheus-style metrics observer for `playact2` trees: tick counts, durations, node state transitions, node errors, and blackboard changes.

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2-metrics.svg)](https://crates.io/crates/playact2-metrics)
[![docs.rs](https://docs.rs/playact2-metrics/badge.svg)](https://docs.rs/playact2-metrics)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

English | [简体中文](https://github.com/hushink/playact2/blob/main/crates/playact2-metrics/README.zh-CN.md)

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md)

## Installation

Prerequisites: Rust 1.95 or newer (edition 2024).

```bash
cargo add playact2 playact2-metrics
```

## Quick start

```rust
use playact2::*;
use playact2_metrics::MetricsObserver;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let observer = MetricsObserver::new();
    let handle = observer.clone(); // share with an HTTP `/metrics` handler

    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(seq().named("root").child(always_success().named("leaf")))?;
    tree.tick_once()?;

    let snapshot = handle.snapshot();
    assert_eq!(snapshot.ticks_finished, 1);
    println!("{}", handle.render_prometheus());
    Ok(())
}
```

`MetricsObserver` is cheaply cloneable; clones share one `Arc<Mutex<_>>` state, so a server thread can render metrics while the boxed observer feeds the tree.

## Exported metrics

- `playact2_ticks_started_total` / `playact2_ticks_finished_total`
- `playact2_root_state_total{state}` from `TreeTickFinished`
- `playact2_tick_duration_seconds` histogram (`_bucket`, `_sum`, `_count`) with fixed buckets from `0.0001s` to `5s` plus `+Inf`
- `playact2_node_state_transitions_total{node,kind,from,to}` using node `full_path` and kind
- `playact2_node_errors_total{node,kind}`
- `playact2_blackboard_changes_total{change="written"|"removed"}`

`MetricsObserver::snapshot()` returns strongly typed `MetricsSnapshot` structs; `reset()` clears counters while preserving observed node metadata. The crate does not start an HTTP server; serve `render_prometheus()` from your own endpoint.

## Related documentation and license

See the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) and [Tracing Crate](https://github.com/hushink/playact2/blob/main/crates/playact2-tracing/README.md) for trace-level observability.

Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
