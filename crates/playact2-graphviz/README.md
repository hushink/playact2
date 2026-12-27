# playact2-graphviz

Graphviz (DOT) export observer for `playact2`.

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2-graphviz.svg)](https://crates.io/crates/playact2-graphviz)
[![docs.rs](https://docs.rs/playact2-graphviz/badge.svg)](https://docs.rs/playact2-graphviz)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

English | [简体中文](https://github.com/hushink/playact2/blob/main/crates/playact2-graphviz/README.zh-CN.md)

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md)

## Installation

Prerequisites: Rust 1.95 or newer (edition 2024).

```bash
cargo add playact2 playact2-graphviz
```

## Usage

```rust
use playact2::TreeBuilder;
use playact2_graphviz::GraphvizObserver;

let mut tree = TreeBuilder::new()
    .with_observer(Box::new(GraphvizObserver::to_file("tree.dot")))
    .build(my_root)?;
tree.tick_once()?;
```

Or render a snapshot directly:

```rust
let dot: String = GraphvizObserver::to_dot(&tree.tree_snapshot());
```

## Preview example

```bash
cargo run -p playact2-graphviz --example preview
```

Exports the same 27-node tactical combat showcase tree used by the visualizer preview (`sequence`, `If`, `low_hp`, `Selector`, `WhenAll`, `Race`, `While`, `After`, `WhenAny`, `Wait(2.00s)`, ...), ticks it to tick 69, writes a DOT file to the system temp directory, and prints its path, state summary, and contents; open it with Graphviz (`dot -Tsvg tree.dot -O`) or paste it into an online Graphviz viewer.

## Capabilities overview

- `GraphvizObserver::to_file(path)` implements `Observer`: writes the DOT file on the tree snapshot and rewrites it when node states change (flushed at the end of each tick).
- `GraphvizObserver::to_dot(&TreeSnapshot)` builds the snapshot as a `petgraph` stable directed graph and renders it without I/O in a unified clean style: every node is an `ellipse` with a single-line name label; idle nodes stay white with a black outline, while non-idle states map to fill colors (running=yellow, success=green, failure=red, skipped=gray); labels escape quotes, backslashes, and newlines; missing child references are ignored instead of producing dangling edges.
- `last_error()` records write failures (observer callbacks cannot return errors).

## Related documentation and license

See the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) for observer events and the [Blackboard contract](https://github.com/hushink/playact2/blob/main/docs/design/milestone-1-abstractions.md).

Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
