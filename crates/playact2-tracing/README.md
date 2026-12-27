# playact2-tracing

`Observer` integration for `playact2` built on [`tracing`](https://docs.rs/tracing).

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2-tracing.svg)](https://crates.io/crates/playact2-tracing)
[![docs.rs](https://docs.rs/playact2-tracing/badge.svg)](https://docs.rs/playact2-tracing)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

English | [简体中文](https://github.com/hushink/playact2/blob/main/crates/playact2-tracing/README.zh-CN.md)

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md)

## Installation

Prerequisites: Rust 1.95 or newer (edition 2024).

```bash
cargo add playact2 playact2-tracing
```

## Usage

```rust
use playact2::{TreeBuilder, always_success, seq};
use playact2_tracing::TracingObserver;

let mut tree = TreeBuilder::new()
    .with_observer(Box::new(TracingObserver::new()))
    .build(seq().named("root").child(always_success()))
    .unwrap();
tree.tick_once().unwrap();
```

`TracingObserver` records to the current tracing subscriber:

- `TreeTickStarted` enters `info_span!("playact2.tick", sequence = ...)`; `TreeTickFinished` emits a `DEBUG` event and exits the span;
- `NodeStateChanged` emits a `DEBUG` event with node uid, cached full path (from `on_tree_snapshot`), old/new state, tick sequence, and elapsed time;
- `BlackboardChanged` emits a `TRACE` event with key, value type or removal;
- `NodeError` emits an `ERROR` event with node and error message.

The `tracing` dependency uses `default-features = false, features = ["std"]`; the core `playact2` crate remains free of third-party dependencies.

## Related documentation and license

See the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) for observer events and the [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) for the `Observer` contract.

Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
