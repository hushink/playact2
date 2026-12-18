# Advanced Built-in Nodes (Timeout / Delay / RunOnce / KeepRunningUntilFailure / TryCatch)

English | [简体中文](advanced-nodes.zh-CN.md)

> Commonly used advanced nodes supplementing the 16 v1 core nodes; semantics follow BehaviorTree.CPP 4.11.2,
> adapted deterministically to playact2's synchronous tick + injectable `Clock` model.

## 1. Nodes and Combinators

| Node | Combinator | Category | Ports (manifest) |
|---|---|---|---|
| `Timeout` | `timeout(msec)` | Decorator | `msec`: u64, required |
| `Delay` | `delay(msec)` | Decorator | `delay_msec`: u64, required |
| `RunOnce` | `run_once(then_skip)` | Decorator | `then_skip`: bool, default `"true"` |
| `KeepRunningUntilFailure` | `keep_running_until_failure()` | Decorator | none |
| `TryCatch` | `try_catch(catch_on_halt)` | Control | `catch_on_halt`: bool, default `"false"` |

All register manifests through `Factory::register_builtins()` and support `Factory::instantiate_tree` / XML loading.

## 2. Semantics

### Timeout
- Timing starts on the first tick (using the injected `Clock`); `msec == 0` never times out.
- Checks for timeout at each tick entry and after the child returns `Running`: on timeout, calls `halt_child(0)` and returns `Failure`.
- Child `Success`/`Failure`: returns the corresponding result and resets the timer; `Skipped`: resets the timer and returns `Skipped`.
- `halt()` resets the timer and resets the child.
- Difference from upstream: upstream uses a background TimerQueue to halt the child at the instant of timeout (possibly mid-tick); the synchronous playact2 core only checks timeout at tick boundaries and cannot preempt a synchronously executing child.

### Delay
- Timing starts on the first tick; during the wait it returns `Running` without ticking the child.
- After `delay_msec` is reached, ticks the child; when the child completes, resets the timer so the next activation starts the delay again; while `Running`, keeps ticking the child.
- `msec == 0` ticks the child immediately; `halt()` resets the timer and resets the child.
- Difference from upstream: synchronous timing is checked at tick boundaries; when the child returns `Skipped`, the timer is reset (upstream keeps the completed state).

### RunOnce
- Executes the child for the first time; while the child returns `Running`, keeps ticking until it completes; when the child returns `Skipped`, it is not marked as executed and `Skipped` is returned as-is.
- After completion: when `then_skip == true`, subsequent ticks return `Skipped`; when `then_skip == false`, subsequent ticks directly return the first `Success`/`Failure` (without ticking the child again).
- `halt()` resets the child but preserves the executed state and remembered result.

### KeepRunningUntilFailure
- Child `Success`: resets the child and returns `Running` (keep looping).
- Child `Failure`: resets the child and returns `Failure`.
- Child `Running`: returns `Running`.
- Child `Skipped`: returns `Running` (matching upstream's default branch).

### TryCatch
- At least 2 children: the first N-1 execute as a Sequence, and the last is the catch child.
- A try child returns `Failure`: resets all children and enters catch; ticks the catch child (if `Running`, keeps returning `Running`, and resets and returns `Failure` upon later completion); regardless of the catch result, the overall result is always `Failure`.
- All try children succeed (or are skipped) → returns `Success`; all are skipped → returns `Skipped`.
- When `catch_on_halt == true` and the node is halted during the try phase: first halts all try children, then ticks the catch child once (halting it if it returns `Running`), then resets as usual.
- `halt()` resets all children and clears progress.

## 3. Usage Examples

All examples assume `use playact2::*;`. `ForeverRunning` stands for a leaf node that returns `Running`;
`always_success()` / `always_failure()` can be used as stand-in leaves.

```rust
use std::time::Duration;

// Timeout: uses the injected Clock; halts the child and returns Failure when msec elapses.
let clock = ManualClock::new();
let mut tree = TreeBuilder::new()
    .with_clock(Box::new(clock.clone()))
    .build(timeout(50).named("timeout").child(node(ForeverRunning)))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
clock.advance(Duration::from_millis(50));
assert_eq!(tree.tick_once()?, NodeState::Failure);

// Delay: returns Running until delay_msec elapses, then ticks the child.
let clock = ManualClock::new();
let mut tree = TreeBuilder::new()
    .with_clock(Box::new(clock.clone()))
    .build(delay(30).named("delay").child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
clock.advance(Duration::from_millis(30));
assert_eq!(tree.tick_once()?, NodeState::Success);

// RunOnce: remembers the result after the first completion; then_skip=true returns Skipped afterwards.
let mut tree = TreeBuilder::new().build(run_once(true).child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Success);
assert_eq!(tree.tick_once()?, NodeState::Skipped);

// KeepRunningUntilFailure: resets and retries on Success, keeps Running until the child fails.
let mut tree =
    TreeBuilder::new().build(keep_running_until_failure().child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Running);

// TryCatch: first N-1 children form the try sequence, the last child is catch.
// Any try failure enters catch and the overall result is always Failure.
let mut tree = TreeBuilder::new()
    .build(
        try_catch(false)
            .named("guarded")
            .child(always_success())
            .child(always_failure())
            .child(always_success()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Failure);
```

XML / `NodeDef` equivalents (all nodes are registered by `Factory::register_builtins()`):

```xml
<Timeout msec="50"><ForeverRunning/></Timeout>
<Delay delay_msec="30"><AlwaysSuccess/></Delay>
<RunOnce then_skip="false"><AlwaysSuccess/></RunOnce>
<KeepRunningUntilFailure><AlwaysSuccess/></KeepRunningUntilFailure>
<TryCatch catch_on_halt="true">
  <AlwaysSuccess/>
  <AlwaysFailure/>
  <AlwaysSuccess/>
</TryCatch>
```

```rust
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("TryCatch")
        .with_port("catch_on_halt", "true")
        .with_child(NodeDef::new("AlwaysSuccess"))
        .with_child(NodeDef::new("AlwaysFailure"))
        .with_child(NodeDef::new("AlwaysSuccess")),
);
let mut tree = factory.instantiate_tree(&def)?;
assert_eq!(tree.tick_once()?, NodeState::Failure);
```

Scalar ports support `{key}` blackboard pointers as well, for example
`NodeDef::new("Timeout").with_port("msec", "{timeout_ms}")` or `<Delay delay_msec="{delay_ms}">`.
See the [usage guide](../usage.md#7-decorator-nodes-and-loop-usage-examples) for complete runnable examples.

## 4. Test Coverage

`crates/playact2/tests/builtin_advanced.rs` (23 tests):
- RunOnce: skips by default, `then_skip=false` remembers the result, a `Skipped` child is not marked as executed, halt preserves memory;
- KeepRunningUntilFailure: Success loops / Failure stops / Running keeps running / Skipped keeps running;
- Timeout: timeout halts the child, `msec=0` never times out, completion resets the timer and respects the clock across ticks, halt resets the timer;
- Delay: waits before ticking the child, `msec=0` immediate, halt resets, Running/Skipped child;
- TryCatch: all succeed, failure enters catch and returns Failure, all skipped, try/catch Running resumes, catch skipped still returns Failure, `catch_on_halt` toggle, child count validation;
- Registration/manifest metadata and `TreeDefinition` instantiation (`RunOnce` default ports, `Delay(0)`, missing required port errors).
