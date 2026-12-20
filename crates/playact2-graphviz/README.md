English | [Simplified Chinese](README.zh-CN.md)

# playact2-graphviz

Graphviz (DOT) export observer for `playact2`.

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md)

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

## Capabilities Overview

- `GraphvizObserver::to_file(path)` implements `Observer`: writes the DOT file on the tree snapshot and rewrites it when node states change (flushed at the end of each tick).
- `GraphvizObserver::to_dot(&TreeSnapshot)` builds the snapshot as a `petgraph` stable directed graph and renders it without I/O in a unified clean style: every node is an `ellipse` with a single-line name label; idle nodes stay white with a black outline, while non-idle states map to fill colors (running=yellow, success=green, failure=red, skipped=gray); labels escape quotes, backslashes, and newlines; missing child references are ignored instead of producing dangling edges.
- `last_error()` records write failures (observer callbacks cannot return errors).

## Related Documentation and License

See the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) for observer events and the [Blackboard contract](https://github.com/hushink/playact2/blob/main/docs/design/milestone-1-abstractions.md).

Licensed under Apache-2.0; see [LICENSE](LICENSE) and [NOTICE](NOTICE).
