# playact2-visualizer-multi

Browser-only live visualizer for multiple `playact2` trees and tree instances. One loopback HTTP/WebSocket server serves a single page with an instance selector, and each named instance has its own observer bound to its tree.

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2-visualizer-multi.svg)](https://crates.io/crates/playact2-visualizer-multi)
[![docs.rs](https://docs.rs/playact2-visualizer-multi/badge.svg)](https://docs.rs/playact2-visualizer-multi)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

English | [简体中文](https://github.com/hushink/playact2/blob/main/crates/playact2-visualizer-multi/README.zh-CN.md)

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [Single-tree Visualizer](https://github.com/hushink/playact2/blob/main/crates/playact2-visualizer/README.md)

## Installation

Prerequisites: Rust 1.95 or newer (edition 2024).

```bash
cargo add playact2 playact2-visualizer-multi
```

## Quick start

```rust
use playact2::*;
use playact2_visualizer_multi::MultiTreeVisualizer;

let visualizer = MultiTreeVisualizer::browser(0)?; // port 0 picks a free port
println!("open {}", visualizer.url().unwrap());

let observer_a = visualizer.observer("agent-a")?;
let observer_b = visualizer.observer("agent-b")?;

let mut tree_a = TreeBuilder::new()
    .with_observer(Box::new(observer_a))
    .build(seq().named("root-a").child(always_success().named("leaf-a")))?;
let mut tree_b = TreeBuilder::new()
    .with_observer(Box::new(observer_b))
    .build(seq().named("root-b").child(always_success().named("leaf-b")))?;

tree_a.tick_once()?;
tree_b.tick_once()?;
```

Open the printed URL, then pick `agent-a` or `agent-b` in the instance list.

## Complex example

Run the multi-agent showcase from the repository root:

```bash
cargo run -p playact2-visualizer-multi --example multi_agents
# optional: set the number of ticks (default 160, about 24 seconds)
cargo run -p playact2-visualizer-multi --example multi_agents -- 40
```

[`examples/multi_agents.rs`](https://github.com/hushink/playact2/blob/main/crates/playact2-visualizer-multi/examples/multi_agents.rs) runs three live instances on one page: a 27-node tactical `commander` tree plus `scout-1` and `scout-2` built from the same 20-node patrol definition with different phase offsets. Halfway through the run `scout-2` finishes its patrol and is dropped from the visualizer, demonstrating runtime instance removal while the other trees keep ticking.

## Capabilities

- **Single browser server**: `MultiTreeVisualizer::browser(port)` binds `127.0.0.1:port` and serves `/` (interactive page) and `/ws` (WebSocket updates).
- **Multiple trees and instances**: each `observer(id)` returns a `MultiTreeObserver` for one tree or tree instance; snapshots are keyed by instance id, so identical `NodeId` values from different trees never collide.
- **Interactive graph**: the page reuses the dark SVG graph style with drag-to-pan, wheel zoom, Fit/+/−/Reset controls, node selection/details, and per-instance pan/zoom/selection state.
- **Isolated updates**: the WebSocket server sends the existing instances on connect, then per-instance `update` messages and `removed` messages when an observer is dropped.
- **Lifecycle**: dropping an observer removes only its instance; the server stays alive while the visualizer or any observer handle remains and shuts down when the last handle is dropped.
- **Duplicate ids rejected**: `observer(id)` returns `MultiVisualizerError::DuplicateTreeId` while a live observer already uses that id; the id can be reused after the observer is dropped.

## WebSocket messages

Messages are JSON objects for the built-in page:

- `{"type":"snapshot","trees":[...]}` on connect, where each tree has `id`, `tick`, `root`, and `nodes`.
- `{"type":"update","tree":{...}}` when an instance's snapshot changes.
- `{"type":"removed","id":"instance-id"}` when an instance is removed.

## Notes

- This crate is browser-only by design. Use `playact2-visualizer` for terminal and HTML-file backends, or `playact2-monitor` for the full custom monitoring protocol.
- The page CSS/JS is maintained independently from `playact2-visualizer` for multi-instance selection and layout.

## Related documentation and license

See the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) and the [Single-tree Visualizer](https://github.com/hushink/playact2/blob/main/crates/playact2-visualizer/README.md).

Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
