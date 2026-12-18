# Finally Node

English | [简体中文](finally.zh-CN.md)

`Finally` is a control node with a cleanup block: child 0 is the main block and child 1 is the cleanup block. It implements `NodeManifest` / `FromPortValues`, is added to
`Factory::register_builtins` (instantiable via XML), and provides the combinator `finally()`.

## Ports and Structure

| Port | Direction | Type | Default | Description |
|---|---|---|---|---|
| `halt_timeout_msec` | Input | `u64` | `0` | How long `halt()` keeps ticking cleanup before halting it unfinished (ms); 10 or less ticks cleanup once (supports literal or `{key}` blackboard pointer) |

- Must have exactly 2 children (main block + cleanup block), validated at build time by `validate_children`.
- `NodeKind::Control`.

## Tick Semantics

- Main block execution phase:
  - Main block returns `Running`: records "main block started" and continues returning `Running`.
  - Main block returns `Skipped` on its first tick (never was `Running`): resets children, returns `Skipped` directly, does not execute the cleanup block.
  - Main block returns `Success` / `Failure`, or returns `Skipped` after having started: records the main block result, enters the cleanup phase.
  - Main block returns `Err`: halts the main block, stashes the error, treats the main block result as `Failure`, and enters the cleanup phase (re-throws the error after cleanup completes).
- Cleanup phase:
  - Each tick advances the cleanup block; while it returns `Running`, continues returning `Running` (the main block is no longer ticked).
  - Cleanup block completes (`Success` / `Failure` / `Skipped`): resets all children and ends this execution:
    1. If the main block stashed an error: re-throw the main block error first (even if cleanup returned `Failure`);
    2. Otherwise, if cleanup returned `Failure`: return `Failure` overall (overriding the main block result);
    3. Otherwise, return the main block result (`Skipped` if the main block was skipped after starting).
  - Cleanup block returns `Err`: discards the main block's stashed error, resets children and internal state, and returns the cleanup error (overriding the main block error).

## halt Semantics

- Halted while the main block is running: halt main block → tick cleanup block once → if the cleanup block is still `Running`, halt it → reset all children and internal state.
- Halted while the cleanup block is running: do not halt the main block again, tick the cleanup block once more → if still `Running`, halt it → reset state.
- Errors from the cleanup block during halt are ignored (consistent with the upstream fault-tolerance direction of `haltChildNoThrow` / `finishCleanupDuringHalt`),
  `halt` itself does not return an error due to cleanup failure; the main block's stashed error is discarded on halt.
- Cleanup gets one tick on halt; if it is still `Running` and `halt_timeout_msec > 10`, it is ticked again every 10ms (wall clock) until it completes or the timeout expires; an unfinished cleanup block is then halted. Cleanup errors during halt are ignored.

## Differences from Upstream

- Upstream `halt()` only runs the timeout loop when halted from the ticking thread and prints a note for cross-thread halts; `Tree::halt` is single-threaded (`&mut Tree`) here, so the timeout loop always applies.
- Upstream's exception model (C++ `std::exception_ptr`) maps to `NodeError` in `Result`: the main block error propagates after cleanup completes, and cleanup errors take precedence.
- Upstream notifies observers via `resetStatus()` after halt; this engine uniformly handles node state reset and events.
- Decisions such as whether to continue ticking other children after child 0 fails are governed by the main block's own semantics; `Finally` only wraps its final result.

## Usage Examples

```rust
use playact2::*;

// Child 0 is the main block, child 1 is cleanup. Cleanup always runs after the main block
// completes, fails or errors; here the main block returns Failure and cleanup preserves it.
let mut tree = TreeBuilder::new()
    .build(
        finally()
            .named("resource_guard")
            .child(always_failure().named("work"))
            .child(always_success().named("cleanup")),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Failure);
```

`halt_timeout_msec` can be configured with `NodeDef`/XML (literal or `{key}` pointer):

```rust
let mut factory = Factory::new();
factory.register_builtins()?;
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Finally")
        .with_port("halt_timeout_msec", "50") // or "{cleanup_timeout}"
        .with_child(NodeDef::new("DoWork"))
        .with_child(NodeDef::new("ReleaseResource")),
);
let mut tree = factory.instantiate_tree(&def)?;
tree.halt()?; // cleanup is ticked once, then every 10 ms until it finishes or 50 ms elapse
```

```xml
<Finally halt_timeout_msec="50">
  <DoWork/>
  <ReleaseResource/>
</Finally>
```

`DoWork` / `ReleaseResource` stand for your own action nodes (or `always_success()`/`always_failure()` in tests).

## Tests

`crates/playact2/tests/builtin_finally.rs` (16) covers: registration and manifest ports, child count validation, cleanup after main block success/failure,
cleanup failure overriding the main block result (including Skipped after the main block started), main block async wait with cleanup executing only once, cleanup async wait, first-tick Skipped skipping cleanup,
cleanup execution and re-throw after main block error, cleanup async resume and re-throw after main block error, cleanup error overriding main block error, cleanup error returned with state reset (repeatable execution),
single cleanup on halt during main block and recovery, single cleanup on halt during cleanup,
`halt_timeout_msec` continuing cleanup ticks until completion, and `halt_timeout_msec` halting cleanup after the deadline.
