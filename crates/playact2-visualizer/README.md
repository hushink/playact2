English | [Simplified Chinese](README.zh-CN.md)

# playact2-visualizer

Live tree visualizer observer for `playact2` with terminal, interactive HTML file, and browser (WebSocket via `tungstenite`) backends controlled by cargo features.

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md)

## Feature flags

All backends are opt-in (`default = []`):

| Feature | Backend | Constructor |
|---|---|---|
| `terminal` | ANSI colored redraw in a terminal | `VisualizerObserver::terminal()` / `terminal_with_writer(writer)` |
| `file` | Interactive dark graph HTML file (SVG, legend, pan/zoom, node details, 1s refresh) | `VisualizerObserver::file(path)` |
| `browser` | Loopback HTTP page with live graph updates over `WebSocket` (`/ws`) | `VisualizerObserver::browser(port)` / `url()` |

Dependencies on `playact2`, `serde_json`, and `tungstenite` are optional and enabled by these features; building with no feature compiles an empty crate.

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

- The observer tracks `TreeSnapshot`, `NodeStateChanged` events, and the tick sequence, and renders on snapshot and at `flush()` (end of each tick).
- The HTML graph shows a status bar (`connected`/`snapshot`, `tick`, node count), legend (Running/Success/Failure/Skipped/Idle), curved edges colored by state, and supports drag-to-pan, wheel zoom, Fit/+/−/Reset controls, and click-a-node details. The file backend preserves the pan/zoom view across its 1 second auto-refresh via `sessionStorage`.
- Terminal/file/browser writing errors are recorded in `last_error()`; browser mode binds only `127.0.0.1`, serves `/` (the interactive page) and upgrades `/ws` with `tungstenite` to stream JSON graph snapshots (`tick`, `root`, `nodes`). Dropping the observer stops the background server.

## Preview examples

```bash
cargo run -p playact2-visualizer --features terminal --example preview
cargo run -p playact2-visualizer --features file --example preview
cargo run -p playact2-visualizer --features browser --example preview
```

The example ticks a 27-node tactical combat showcase tree (`sequence` / `If` / `low_hp` / `Selector` / `WhenAll` / `While` / `After` / `WhenAny`, with `Wait(2.00s)` and `Wait(0.30s)`) for about 18 seconds so Running/Success/Failure states are visible; with multiple features enabled, pass `terminal`, `file`, or `browser` as the first argument.

## Related Documentation and License

See the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) for observer events and the [Blackboard contract](https://github.com/hushink/playact2/blob/main/docs/design/milestone-1-abstractions.md).

Licensed under Apache-2.0; see [LICENSE](LICENSE) and [NOTICE](NOTICE).
