# playact2-testkit

Deterministic test harness and scripted nodes for `playact2` behavior trees.

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2-testkit.svg)](https://crates.io/crates/playact2-testkit)
[![docs.rs](https://docs.rs/playact2-testkit/badge.svg)](https://docs.rs/playact2-testkit)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

English | [简体中文](https://github.com/hushink/playact2/blob/main/crates/playact2-testkit/README.zh-CN.md)

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md)

## Installation

Prerequisites: Rust 1.95 or newer (edition 2024).

```bash
cargo add --dev playact2 playact2-testkit
```

## Quick start

```rust
use playact2::*;
use playact2_testkit::{TestTree, running_then};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut tree = TestTree::new(
        seq()
            .named("root")
            .child(running_then(2, Status::Success).named("work")),
    )?;

    tree.tick_until_state("root", NodeState::Success, 5)?;
    tree.assert_state("root", NodeState::Success)?;
    Ok(())
}
```

## Capabilities

- `TestTree` injects `ManualClock` and `ManualExecutor`, records observer events, and dereferences to `Tree` so all tree and blackboard APIs stay available.
- `TestTree::builder()` supports tree IDs (`named`) and additional observers (`with_observer`); `clock()` / `executor()` expose the manual handles.
- Tick helpers: `tick`, `tick_n`, `tick_until`, `tick_until_state` (with typed `TestKitError` timeouts / missing-node diagnostics), and `run_executor`.
- Assertions and history: `state_at`, `assert_state`, `assert_blackboard`, `events`, `state_changes`, `clear_events`.
- Scripted nodes: `running_then(ticks, final_status)` (repeating pattern), `succeed_after`, `fail_after`, and `status_sequence` (repeats the last status).

## Related documentation and license

See the [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) and [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md).

Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
