# playact2-watch

Polling file watcher and hot-reload helper for `playact2` XML/config tree definitions. Uses only the standard library, with initial content delivery, duplicate-change suppression, error deduplication, and a background thread handle that stops and joins on drop.

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2-watch.svg)](https://crates.io/crates/playact2-watch)
[![docs.rs](https://docs.rs/playact2-watch/badge.svg)](https://docs.rs/playact2-watch)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

English | [简体中文](https://github.com/hushink/playact2/blob/main/crates/playact2-watch/README.zh-CN.md)

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Monitor Crate](https://github.com/hushink/playact2/blob/main/crates/playact2-monitor/README.md) · [XML Crate](https://github.com/hushink/playact2/blob/main/crates/playact2-xml/README.md)

## Installation

Prerequisites: Rust 1.95 or newer (edition 2024).

```bash
cargo add playact2-watch
```

For the monitor hot-reload example, add [`playact2-monitor`](https://crates.io/crates/playact2-monitor) as well.

## Quick start

Poll manually:

```rust
use playact2_watch::{FileWatcher, PollResult};

fn main() {
    let mut watcher = FileWatcher::new("tree.xml");
    match watcher.poll() {
        PollResult::Changed(bytes) => println!("loaded {} bytes", bytes.len()),
        PollResult::Unchanged => {}
        PollResult::Error(error) => eprintln!("watch error: {error}"),
    }
}
```

Watch in the background and feed monitor online tree replacement:

```rust
use std::time::Duration;

use playact2_monitor::Monitor;
use playact2_watch::{FileWatcher, WatchEvent};

fn start_hot_reload(monitor: Monitor) -> std::io::Result<playact2_watch::WatchHandle> {
    FileWatcher::new("tree.xml").spawn(Duration::from_millis(250), move |event| {
        match event {
            WatchEvent::Changed { content, .. } => {
                let xml = String::from_utf8_lossy(&content).into_owned();
                monitor.queue_replace_tree(Some("hot-reload".to_string()), xml, true);
            }
            WatchEvent::Error { error, .. } => eprintln!("watch error: {error}"),
        }
    })
}
```

The host tree must have a monitor tree rebuilder registered (`Monitor::set_tree_rebuilder`) so queued replacements can be applied at the next tick boundary. The same callback pattern works with `ConfigLoader` / `ConfigWriter` for JSON, YAML, TOML, or RON definitions.

## Behavior

- First successful poll emits `Changed` with existing bytes; identical bytes afterwards return `Unchanged`.
- A read error is emitted once; repeated identical errors are deduplicated until the file changes or recovers.
- `spawn(interval, callback)` runs the initial poll immediately, then polls every interval; zero intervals are treated as 1 ms.
- Dropping or calling `stop()` on `WatchHandle` signals the thread and joins it.

## Related documentation and license

See the [Monitor Crate](https://github.com/hushink/playact2/blob/main/crates/playact2-monitor/README.md), [XML Crate](https://github.com/hushink/playact2/blob/main/crates/playact2-xml/README.md), and [Config Crate](https://github.com/hushink/playact2/blob/main/crates/playact2-config/README.md).

Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
