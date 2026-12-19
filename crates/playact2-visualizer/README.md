English | [Simplified Chinese](README.zh-CN.md)

# playact2-visualizer

Live tree visualizer observer for `playact2` with terminal, HTML file, and browser (SSE) backends controlled by cargo features.

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md)

## Feature flags

All backends are opt-in (`default = []`):

| Feature | Backend | Constructor |
|---|---|---|
| `terminal` | ANSI colored redraw in a terminal | `VisualizerObserver::terminal()` / `terminal_with_writer(writer)` |
| `file` | Self-contained HTML file (1s meta refresh) | `VisualizerObserver::file(path)` |
| `browser` | Loopback HTTP page with live Server-Sent Events updates | `VisualizerObserver::browser(port)` / `url()` |

Dependencies on `playact2` and `serde_json` are optional and enabled by these features; building with no feature compiles an empty crate.

## Usage

```rust
use playact2::TreeBuilder;
use playact2_visualizer::VisualizerObserver;

let observer = VisualizerObserver::browser(0)?;
println!("open {}", observer.url().unwrap());
let mut tree = TreeBuilder::new()
    .with_observer(Box::new(observer))
    .build(my_root)?;
tree.tick_once()?;
```

- The observer tracks `TreeSnapshot` plus `NodeStateChanged` events and renders on snapshot and at `flush()` (end of each tick).
- Terminal/file/browser writing errors are recorded in `last_error()`; browser mode binds only `127.0.0.1` and serves `/` (HTML page using `EventSource("/events")`) and `/events` (SSE frames containing JSON-escaped HTML rows). Dropping the observer stops the background server.

## Preview examples

```bash
cargo run -p playact2-visualizer --features terminal --example preview
cargo run -p playact2-visualizer --features file --example preview
cargo run -p playact2-visualizer --features browser --example preview
```

The example ticks a small tree for about 10 seconds so the state changes are visible; with multiple features enabled, pass `terminal`, `file`, or `browser` as the first argument.

## Related Documentation and License

See the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) for observer events and the [Blackboard contract](https://github.com/hushink/playact2/blob/main/docs/design/milestone-1-abstractions.md).

Licensed under Apache-2.0; see [LICENSE](LICENSE) and [NOTICE](NOTICE).
