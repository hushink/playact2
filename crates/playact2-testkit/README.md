# playact2-testkit

English | [简体中文](README.zh-CN.md)

Deterministic test harness and scripted nodes for `playact2` behavior trees.

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md)

## Quick Start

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

## Related Documentation and License

See the [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) and [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md).

Licensed under Apache-2.0; see [LICENSE](LICENSE) and [NOTICE](NOTICE).
