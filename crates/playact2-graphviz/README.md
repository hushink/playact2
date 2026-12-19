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

Writes a DOT file to the system temp directory, prints its path and contents, then open it with Graphviz (`dot -Tsvg tree.dot -O`) or paste it into an online Graphviz viewer.

## Capabilities Overview

- `GraphvizObserver::to_file(path)` implements `Observer`: writes the DOT file on the tree snapshot and rewrites it when node states change (flushed at the end of each tick).
- `GraphvizObserver::to_dot(&TreeSnapshot)` renders a snapshot without I/O: node labels contain name / kind / state; `NodeKind` maps to shapes (action=box, condition=diamond, decorator=trapezium, control=ellipse); `NodeState` maps to fill colors (idle=white, running=yellow, success=green, failure=red, skipped=gray); labels escape quotes, backslashes, and newlines.
- `last_error()` records write failures (observer callbacks cannot return errors).

## Related Documentation and License

See the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) for observer events and the [Blackboard contract](https://github.com/hushink/playact2/blob/main/docs/design/milestone-1-abstractions.md).

Licensed under Apache-2.0; see [LICENSE](LICENSE) and [NOTICE](NOTICE).
