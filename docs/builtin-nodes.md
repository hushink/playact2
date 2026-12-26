# Built-in Node Reference

English | [简体中文](builtin-nodes.zh-CN.md)

Complete reference for every built-in node shipped by `playact2`: meaning/semantics, registered name, ports, combinator helper, and a usage example. All node types and combinator functions are re-exported at the crate root (`use playact2::*;`).

- `Factory::register_builtins()` registers every node in Sections 1–4, including the registered aliases `SequenceStar`, `AsyncSequence`, `AsyncFallback`.
- The generic queue nodes in Section 5 are **not** registered by `register_builtins()`; register them on demand with `Factory::register_ports_as::<T>("Name")` or construct them directly.
- A node returns `Status::{Success, Failure, Running, Skipped}` via `Result<Status, NodeError>`. Control nodes return `Skipped` when all of their active children return `Skipped` (noted per node).
- Examples assume `use playact2::*;` and a user-defined leaf node named `Work` where a concrete action is needed; `always_success()` / `always_failure()` / `sleep(..)` work as stand-ins.
- Scalar ports (numbers, bools, strings except where noted) accept literals or `{key}` blackboard pointers in `NodeDef`/XML.
- For behavior differences from upstream BehaviorTree.CPP v4.11.2 and full test inventories, see the linked design documents in each section (`docs/design/`).

## Table of Contents

1. [Control Nodes](#1-control-nodes)
   - [Sequence / Fallback / AsyncSequence / AsyncFallback](#sequence--fallback)
   - [ReactiveSequence / ReactiveFallback](#reactivesequence--reactivefallback)
   - [Parallel / ParallelAll](#parallel--parallelall)
   - [IfThenElse / WhileDoElse](#ifthenelse--whiledoelse)
   - [Switch2 .. Switch6](#switch2--switch6)
   - [ManualSelector](#manualselector)
   - [SequenceWithMemory / SequenceStar](#sequencewithmemory--sequencestar)
   - [TryCatch](#trycatch)
   - [Finally](#finally)
2. [Decorator Nodes](#2-decorator-nodes)
   - [Inverter / ForceSuccess / ForceFailure](#inverter--forcesuccess--forcefailure)
   - [Repeat / RetryUntilSuccessful](#repeat--retryuntilsuccessful)
   - [RunOnce](#runonce)
   - [KeepRunningUntilFailure](#keeprunninguntilfailure)
   - [Timeout / Delay](#timeout--delay)
   - [SkipUnlessUpdated / WaitValueUpdate](#skipunlessupdated--waitvalueupdate)
   - [SubTree](#subtree)
3. [Loop Nodes](#3-loop-nodes)
4. [Action and Blackboard Nodes](#4-action-and-blackboard-nodes)
   - [AlwaysSuccess / AlwaysFailure / Sleep](#alwayssuccess--alwaysfailure--sleep)
   - [SetBlackboard / UnsetBlackboard / WasEntryUpdated](#setblackboard--unsetblackboard--wasentryupdated)
5. [Queue Nodes (SharedQueue)](#5-queue-nodes-sharedqueue)

## 1. Control Nodes

### Sequence / Fallback

| Node | Registered names | Combinator | Ports | Children |
|---|---|---|---|---|
| `Sequence` | `Sequence`, `AsyncSequence` | `seq()`, `async_sequence()`, `Sequence::new().with_async(true)` | none | 1 or more |
| `Fallback` | `Fallback`, `AsyncFallback` | `fallback()`, `async_fallback()`, `Fallback::new().with_async(true)` | none | 1 or more |

**Meaning**

- `Sequence`: ticks children in order. A child returning `Running` suspends the sequence at that index; `Failure` halts/resets children and returns `Failure`; all `Success` returns `Success`; if every child is `Skipped` it returns `Skipped` (mixed `Skipped` + `Success` counts as `Success`).
- `Fallback`: same, but succeeds on the first `Success` and advances on `Failure`; all `Failure` returns `Failure`; all `Skipped` returns `Skipped`.
- `halt()` resets the current child index and all children.
- `AsyncSequence` / `AsyncFallback`: identical to `Sequence` / `Fallback` except that when a child finishes (`Success` for the sequence, `Failure` for the fallback) in the same tick it started (from idle) and more children remain, the node yields: it returns `Running` and emits the tree wake-up signal (`Tree::sleep` wakes up). Use them for cooperative decision/execution yielding.

```rust
let tree = seq()
    .named("deploy")
    .child(node(LoadConfig))
    .child(node(Connect))
    .child(always_success());

let tree = fallback()
    .named("connect")
    .child(node(TryPrimaryServer))
    .child(node(TryBackupServer))
    .child(always_failure());

// Async variant: yields one tick after the first child succeeds
let mut tree = TreeBuilder::new()
    .build(async_sequence().child(always_success()).child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
assert_eq!(tree.tick_once()?, NodeState::Success);
```

```xml
<Sequence name="deploy">
  <LoadConfig/>
  <Connect/>
  <AlwaysSuccess/>
</Sequence>
<Fallback name="connect">
  <TryPrimaryServer/>
  <TryBackupServer/>
  <AlwaysFailure/>
</Fallback>
<AsyncSequence>
  <AlwaysSuccess/>
  <AlwaysSuccess/>
</AsyncSequence>
```

### ReactiveSequence / ReactiveFallback

| Node | Combinator | Ports | Children |
|---|---|---|---|
| `ReactiveSequence` | `reactive_seq()` | none | 1 or more |
| `ReactiveFallback` | `reactive_fallback()` | none | 1 or more |

**Meaning**

- Both restart from child 0 on every tick, so earlier condition children are re-evaluated continuously.
- When a child returns `Running`, all other children are halted and the node returns `Running`.
- `ReactiveSequence`: returns on the first `Failure` (reset children, `Failure`); all children `Success` returns `Success`; all `Skipped` returns `Skipped`.
- `ReactiveFallback`: returns on the first `Success` (reset children, `Success`); all children `Failure` returns `Failure`; all `Skipped` returns `Skipped`.
- Difference from `Sequence`/`Fallback`: previously completed conditions are re-checked on every tick.

```rust
let tree = reactive_seq()
    .named("safe_move")
    .child(node(BatteryOK))   // re-checked every tick
    .child(node(MoveBase));

let tree = reactive_fallback()
    .named("behavior")
    .child(node(EmergencyStop)) // highest priority
    .child(node(AvoidObstacle))
    .child(node(FollowPath));
```

```xml
<ReactiveSequence name="safe_move">
  <BatteryOK/>
  <MoveBase/>
</ReactiveSequence>
<ReactiveFallback name="behavior">
  <EmergencyStop/>
  <AvoidObstacle/>
  <FollowPath/>
</ReactiveFallback>
```

### Parallel / ParallelAll

| Node | Combinator | Ports (Input) |
|---|---|---|
| `Parallel` | `parallel(success_count, failure_count)`; `with_success_count_key(key)`, `with_failure_count_key(key)` | `success_count: i32` (default `-1`), `failure_count: i32` (default `1`) |
| `ParallelAll` | `parallel_all(max_failures)`; `with_max_failures_key(key)` | `max_failures: i32` (default `1`) |

**Meaning**

- Both tick every non-completed child on each tick and remember completed children.
- Thresholds use Python-style negative indexing: `k < 0` becomes `max(children + k + 1, 0)`; `-1` means "all children". If `children < threshold`, tick returns `NodeError` ("can never succeed/fail").
- `Parallel`: returns `Success` when the success threshold is reached and `Failure` when the failure threshold is reached, halting the remaining children and resetting state. When all children complete without crossing either threshold, returns `Failure` (or `Skipped` if all children were skipped). While incomplete, returns `Running`.
- `ParallelAll`: waits until every child has completed, then returns `Failure` if `failure_count >= threshold`, otherwise `Success`; all children skipped returns `Skipped`.

```rust
// Succeeds when 2 children succeed, fails when 2 fail
let tree = parallel(2, 2)
    .named("parallel")
    .child(node(CheckSensorA))
    .child(node(CheckSensorB))
    .child(node(CheckSensorC));

// Wait for all children; fail only when all 3 fail (max_failures = -1 with 3 children)
let mut tree = TreeBuilder::new()
    .build(
        parallel_all(-1)
            .child(always_success())
            .child(always_failure())
            .child(always_success()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

```xml
<Parallel success_count="2" failure_count="2">
  <CheckSensorA/>
  <CheckSensorB/>
  <CheckSensorC/>
</Parallel>
<ParallelAll max_failures="1">
  <AlwaysSuccess/>
  <AlwaysFailure/>
</ParallelAll>
```

### IfThenElse / WhileDoElse

| Node | Combinator | Ports | Children |
|---|---|---|---|
| `IfThenElse` | `if_then_else()` | none | 2 or 3 (condition, then, [else]) |
| `WhileDoElse` | `while_do_else()` | none | 2 or 3 (condition, do, [else]) |

**Meaning**

- `IfThenElse`: ticks the condition child first. `Running` → `Running`; `Skipped` → `Skipped`; `Success` → runs the then branch (child 1); `Failure` → runs the else branch (child 2) if present, otherwise returns `Failure`. The chosen branch's result is returned and children are reset when it completes. The condition is evaluated only once per activation.
- `WhileDoElse`: re-evaluates the condition on every tick, then ticks the matching branch. Switching branches halts the previously active branch. While the selected branch is `Running`, returns `Running`; when it completes, children are reset.

```rust
let tree = if_then_else()
    .named("choose")
    .child(node(IsAuthenticated))
    .child(node(ShowDashboard))
    .child(node(ShowLogin));

let tree = while_do_else()
    .named("loop_guard")
    .child(node(HasWork))
    .child(node(ProcessOne))
    .child(node(GoIdle));
```

```xml
<IfThenElse name="choose">
  <IsAuthenticated/>
  <ShowDashboard/>
  <ShowLogin/>
</IfThenElse>
<WhileDoElse name="loop_guard">
  <HasWork/>
  <ProcessOne/>
  <GoIdle/>
</WhileDoElse>
```

### Switch2 .. Switch6

| Node | Combinator | Ports (all optional `Input<String>`) | Children |
|---|---|---|---|
| `Switch2`..`Switch6` | `switch2()`..`switch6()`; `switch2_with(variable, cases)`..`switch6_with(variable, cases)`; `SwitchN::new(variable, cases)` / `.with_variable(...)` / `.with_cases(...)` | `variable`, `case_1` .. `case_N` | `N + 1` (`case_1`..`case_N` branches + last default) |

**Meaning**

- Ticks the child whose case matches `variable`; if `variable` is missing/unset or matches no case, ticks the last (default) child.
- Comparison: exact string equality first; then enum names are resolved through the factory `EnumTable` (`ScriptEnums` implements it) and compared as integers; then integers are compared, then floats with `f32::EPSILON` tolerance (`"5" == "5.0"`). Values with trailing characters such as `"5abc"` or `"5 "` do not match numerically.
- Each tick re-reads `variable` and re-selects the branch; if the running branch changes, the old branch is halted first. A running branch stays selected until it completes.
- Code-level configuration: `SwitchN::new(variable, cases)`, `.with_variable(...)`, `.with_cases(...)`, and `switchN_with(variable, cases)` use the same literal / `{key}` pointer syntax as the XML ports; `switchN()` keeps the default blackboard keys `variable` / `case_1..N`.

```rust
// Builder helpers read the default blackboard keys: variable, case_1..case_N (all String)
let mut bb = Blackboard::new();
bb.set(&Key::<String>::new("variable"), "auto".to_string())?;
bb.set(&Key::<String>::new("case_1"), "manual".to_string())?;
bb.set(&Key::<String>::new("case_2"), "auto".to_string())?;
let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(
        switch2()
            .named("mode_switch")
            .child(always_failure()) // case_1
            .child(always_success()) // case_2
            .child(always_failure()), // default
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

```rust
// Custom ports via TreeDefinition/NodeDef or XML
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Switch3")
        .with_port("variable", "{mode}")
        .with_port("case_1", "alpha")
        .with_port("case_2", "beta")
        .with_port("case_3", "gamma")
        .with_child(NodeDef::new("AlwaysFailure"))
        .with_child(NodeDef::new("AlwaysSuccess"))
        .with_child(NodeDef::new("AlwaysFailure"))
        .with_child(NodeDef::new("AlwaysFailure")), // default
);
```

```xml
<Switch2 variable="AUTO" case_1="MANUAL" case_2="2">
  <AlwaysFailure/>
  <AlwaysSuccess/>
  <AlwaysFailure/>
</Switch2>
```

Enum comparisons and `Switch4`..`Switch6` examples: [`docs/design/extra-control-nodes.md`](design/extra-control-nodes.md#switch2--switch6).

### ManualSelector

| Node | Combinator | Ports (Input) |
|---|---|---|
| `ManualSelector` | `manual_selector(repeat_last_selection, selection)` | `repeat_last_selection: bool` (default `false`), `selection: String` (optional in manifest, but required at runtime) |

**Meaning**

- Headless replacement for upstream's ncurses manual selector: selection comes from the `selection` port (literal or `{key}` blackboard pointer).
- `selection` is a 0-based child index, or one of `SUCCESS` / `FAILURE` / `RUNNING` / `SKIPPED` (returned directly without ticking a child).
- If a different child is selected while another is `Running`, the previous child is halted first.
- `repeat_last_selection = true` reuses the previously resolved selection instead of re-reading `selection`.
- Code-level configuration: `ManualSelector::new(...)`, `.with_selection(...)`, `.with_selection_key(...)`, and `.with_repeat_last_selection_key(...)`.
- Missing/invalid/out-of-range selection or unsupported blackboard type returns `NodeError`. 0 children are allowed when selecting a status.

```rust
let mut tree = TreeBuilder::new()
    .build(
        manual_selector(false, "1")
            .named("pick")
            .child(always_failure())
            .child(always_success()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// Blackboard pointer: with_selection_key("choice")
let pick = ManualSelector::new(false).with_selection_key("choice");
```

```xml
<ManualSelector selection="{choice}" repeat_last_selection="false">
  <AlwaysFailure/>
  <AlwaysSuccess/>
</ManualSelector>
```

### SequenceWithMemory / SequenceStar

| Node | Registered names | Combinator | Ports | Children |
|---|---|---|---|---|
| `SequenceWithMemory` | `SequenceWithMemory`, alias `SequenceStar` | `sequence_with_memory()` | none | 1 or more |

**Meaning**

- Like `Sequence`, but on a child `Failure` it keeps the current child index: the next tick resumes from the failed child instead of restarting at 0.
- On `Failure`, children from the current index onward are halted; earlier completed children are not reset.
- After all children succeed, children and index reset and it returns `Success`; all `Skipped` returns `Skipped`.
- `halt()` resets children but preserves the remembered index; the next tick continues from it.

```rust
let mut tree = TreeBuilder::new()
    .build(
        sequence_with_memory()
            .named("retryable_pipeline")
            .child(node(Step1))
            .child(node(Step2)),
    )?;
let _ = tree.tick_once()?; // on Failure, the next tick resumes from Step2
```

```xml
<SequenceWithMemory name="retryable_pipeline">
  <Step1/>
  <Step2/>
</SequenceWithMemory>
```

### TryCatch

| Node | Combinator | Port | Children |
|---|---|---|---|
| `TryCatch` | `try_catch(catch_on_halt)` | `catch_on_halt: bool` (default `false`) | at least 2 (last is the catch child) |

**Meaning**

- The first `N - 1` children run as a `Sequence`; the last child is the catch child.
- If any try child returns `Failure`: children are reset, the catch child is ticked (returns `Running` while it runs), and the whole node always returns `Failure` regardless of the catch result.
- All try children succeed (or mixed `Skipped` + `Success`) → `Success`; all try children skipped → `Skipped`.
- `catch_on_halt = true`: when halted during the try phase, try children are halted, the catch child is ticked once (and halted if still `Running`), then state resets.
- Code-level configuration: `TryCatch::new(catch_on_halt)` and `TryCatch::with_catch_on_halt_key(key)`.

```rust
let mut tree = TreeBuilder::new()
    .build(
        try_catch(false)
            .named("guarded")
            .child(always_success()) // try
            .child(always_failure()) // failing try child
            .child(always_success()), // catch runs, overall result is still Failure
    )?;
assert_eq!(tree.tick_once()?, NodeState::Failure);
```

```xml
<TryCatch catch_on_halt="true">
  <ChargeCard/>
  <ShipOrder/>
  <RefundAndNotify/>
</TryCatch>
```

### Finally

| Node | Combinator | Port | Children |
|---|---|---|---|
| `Finally` | `finally()`, `finally_with_timeout(halt_timeout_msec)`; `Finally::with_halt_timeout_msec(msec)` / `.with_halt_timeout_msec_key(key)` | `halt_timeout_msec: u64` (default `0`) | exactly 2 (main block, cleanup block) |

**Meaning**

- Child 0 is the main block, child 1 is the cleanup block. After the main block finishes (`Success`/`Failure`, or `Skipped` after having started), or errors, the cleanup block always runs.
- While the main block is `Running`, returns `Running`. If the main block's first result is `Skipped`, cleanup does not run.
- When cleanup completes: a main-block error is re-thrown first; otherwise cleanup `Failure` overrides the main result to `Failure`; otherwise the main result is returned.
- On `halt()`: the main block is halted, cleanup gets one tick; if it is still `Running` and `halt_timeout_msec > 10`, cleanup is ticked every 10 ms (wall clock) until complete or timeout, then halted unfinished. Cleanup errors during halt are ignored.

```rust
let mut tree = TreeBuilder::new()
    .build(
        finally()
            .named("resource_guard")
            .child(always_failure()) // main block
            .child(always_success()), // cleanup block
    )?;
assert_eq!(tree.tick_once()?, NodeState::Failure);
```

```xml
<Finally halt_timeout_msec="50">
  <DoWork/>
  <ReleaseResource/>
</Finally>
```

Details: [`docs/design/finally.md`](design/finally.md).

## 2. Decorator Nodes

### Inverter / ForceSuccess / ForceFailure

| Node | Combinator | Ports | Children |
|---|---|---|---|
| `Inverter` | `inverter()` | none | exactly 1 |
| `ForceSuccess` | `force_success()` | none | exactly 1 |
| `ForceFailure` | `force_failure()` | none | exactly 1 |

**Meaning**

- `Inverter`: maps child `Success` ↔ `Failure`; `Running` and `Skipped` pass through unchanged. On `Success`/`Failure` the child is halted.
- `ForceSuccess`: any terminal child result (`Success` or `Failure`) becomes `Success`; `Running`/`Skipped` pass through.
- `ForceFailure`: any terminal child result becomes `Failure`; `Running`/`Skipped` pass through.
- All three forward `halt()` to the child.

```rust
let mut tree = TreeBuilder::new().build(inverter().child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Failure);

let mut tree = TreeBuilder::new().build(force_success().child(always_failure()))?;
assert_eq!(tree.tick_once()?, NodeState::Success);

let mut tree = TreeBuilder::new().build(force_failure().child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Failure);
```

```xml
<Inverter><IsBlocked/></Inverter>
<ForceSuccess><BestEffortStep/></ForceSuccess>
<ForceFailure><AlwaysSuccess/></ForceFailure>
```

### Repeat / RetryUntilSuccessful

| Node | Combinator | Port (Input) | Children |
|---|---|---|---|
| `Repeat` | `repeat(num_cycles)`; `with_num_cycles_key(key)` | `num_cycles: i32` (required; `-1` = infinite) | exactly 1 |
| `RetryUntilSuccessful` (legacy alias `RetryUntilSuccesful`) | `retry_until_successful(num_attempts)`; legacy alias `retry_until_succesful`; `with_num_attempts_key(key)` | `num_attempts: i32` (required; `-1` = infinite) | exactly 1 |

**Meaning**

- `Repeat`: ticks the child repeatedly within the same tick until it has returned `Success` `num_cycles` times, then returns `Success`. `Running` suspends the loop until the child completes; child `Failure` resets the count and returns `Failure`; child `Skipped` returns `Skipped`. Progress resets after completion or `halt()`.
- `RetryUntilSuccessful`: ticks the child repeatedly within the same tick until it returns `Success` (returns `Success`) or `num_attempts` failures occur (returns `Failure`). `Running` suspends; `Skipped` returns `Skipped`. Progress resets after completion or `halt()`.

```rust
let mut tree = TreeBuilder::new().build(repeat(3).child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Success);

let mut tree = TreeBuilder::new().build(retry_until_successful(5).child(node(AccessNetwork)))?;
let _ = tree.tick_once()?;
```

```xml
<Repeat num_cycles="3">
  <AlwaysSuccess/>
</Repeat>
<RetryUntilSuccessful num_attempts="5">
  <AccessNetwork/>
</RetryUntilSuccessful>
```

### RunOnce

| Node | Combinator | Port (Input) | Children |
|---|---|---|---|
| `RunOnce` | `run_once(then_skip)`; `with_then_skip_key(key)` | `then_skip: bool` (default `true`) | exactly 1 |

**Meaning**

- Ticks the child until it first completes (`Success` or `Failure`) or is `Skipped`.
- After completion: `then_skip = true` returns `Skipped` on all subsequent ticks; `then_skip = false` returns the remembered first completion status without ticking the child again.
- A child `Skipped` is not counted as executed. `halt()` resets the child but preserves the executed state and remembered result.

```rust
let mut tree = TreeBuilder::new().build(run_once(true).child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Success);
assert_eq!(tree.tick_once()?, NodeState::Skipped);
```

```xml
<RunOnce then_skip="false">
  <AlwaysSuccess/>
</RunOnce>
```

### KeepRunningUntilFailure

| Node | Combinator | Ports | Children |
|---|---|---|---|
| `KeepRunningUntilFailure` | `keep_running_until_failure()` | none | exactly 1 |

**Meaning**

- Keeps ticking the child: child `Success` resets the child and returns `Running` (loops again); child `Failure` returns `Failure`; `Running` and `Skipped` return `Running`.
- Useful for "loop until the child signals stop by failing" patterns.

```rust
let mut tree = TreeBuilder::new()
    .build(keep_running_until_failure().child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
```

```xml
<KeepRunningUntilFailure>
  <AlwaysSuccess/>
</KeepRunningUntilFailure>
```

Details: [`docs/design/advanced-nodes.md`](design/advanced-nodes.md).

### Timeout / Delay

| Node | Combinator | Port (Input) | Children |
|---|---|---|---|
| `Timeout` | `timeout(msec)`; `with_msec_key(key)` | `msec: u64` (required; `0` = never times out) | exactly 1 |
| `Delay` | `delay(msec)`; `with_delay_msec_key(key)` | `delay_msec: u64` (required; `0` = immediate) | exactly 1 |

**Meaning**

- Both measure time with the injected `Clock` (`ManualClock` in tests) and check at tick boundaries.
- `Timeout`: starts timing on the first tick. If the deadline elapses while the child is `Running`, halts the child and returns `Failure`. Child `Success`/`Failure` resets the timer and returns that result; `Skipped` resets and returns `Skipped`. `halt()` resets the timer.
- `Delay`: returns `Running` without ticking the child until `delay_msec` has elapsed; afterward ticks the child and passes through its result, resetting the timer when the child completes. `halt()` resets the timer.
- Because ticks are synchronous, timeout cannot preempt a child in the middle of a single tick.

```rust
let clock = ManualClock::new();
let mut tree = TreeBuilder::new()
    .with_clock(Box::new(clock.clone()))
    .build(timeout(50).child(sleep(1000)))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
clock.advance(Duration::from_millis(50));
assert_eq!(tree.tick_once()?, NodeState::Failure);

let clock = ManualClock::new();
let mut tree = TreeBuilder::new()
    .with_clock(Box::new(clock.clone()))
    .build(delay(30).child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
clock.advance(Duration::from_millis(30));
assert_eq!(tree.tick_once()?, NodeState::Success);
```

```xml
<Timeout msec="50"><Sleep msec="1000"/></Timeout>
<Delay delay_msec="30"><AlwaysSuccess/></Delay>
```

### SkipUnlessUpdated / WaitValueUpdate

| Node | Combinator | Port (Input) | Children |
|---|---|---|---|
| `SkipUnlessUpdated` | `skip_unless_updated(entry)` | `entry: String` (required) | exactly 1 |
| `WaitValueUpdate` | `wait_value_update(entry)` | `entry: String` (required) | exactly 1 |

**Meaning**

- Both track the blackboard write sequence number of `entry` and tick the child only when the entry has been written since the last check.
- When the entry is missing or not updated: `SkipUnlessUpdated` returns `Skipped`; `WaitValueUpdate` returns `Running`.
- While the child is `Running`, subsequent ticks resume it directly without re-checking the entry; once it completes, the next tick checks for new updates again.
- `halt()` clears the resume flag and halts the child.

```rust
let mut tree = TreeBuilder::new()
    .build(skip_unless_updated("config").child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Skipped); // entry not present/updated yet
tree.set_blackboard(&Key::<String>::new("config"), "v2".to_string())?;
assert_eq!(tree.tick_once()?, NodeState::Success);

let mut tree = TreeBuilder::new()
    .build(wait_value_update("job_ready").child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
tree.set_blackboard(&Key::<bool>::new("job_ready"), true)?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

```xml
<SkipUnlessUpdated entry="config">
  <ReloadConfig/>
</SkipUnlessUpdated>
<WaitValueUpdate entry="job_ready">
  <SubmitResult/>
</WaitValueUpdate>
```

Details: [`docs/design/blackboard-actions.md`](design/blackboard-actions.md).

### SubTree

| Node | Combinator | Port | Children |
|---|---|---|---|
| `SubTree` | `subtree(id)` | `ID: String` (required, static ID) | exactly 1 |

**Meaning**

- A decorator boundary marking a named subtree around its expanded child; it ticks the child and passes its status through unchanged.
- In XML/`NodeDef` trees, `SubTree` definitions are expanded at load/instantiation time with optional port remapping; `Network`/`Node` style boundaries are preserved in paths for monitoring and statistics. Runtime `SubTreeRef` resolution is also supported.
- `halt()` forwards to the child.

```rust
// Pure Rust builder: attach the expanded subtree fragment as the child of the boundary
let tree = seq()
    .child(subtree("Init").child(node(RunInit)))
    .child(node(MainTask));

// Or expand a <SubTree> loaded from XML (see the usage guide §11)
```

```xml
<SubTree ID="Recon" target="{mission_target}" report="{recon_report}"/>
```

Full subtree examples: [`docs/usage.md`](usage.md#11-subtree-usage-examples), runtime resolution in [`docs/design/subtree-runtime.md`](design/subtree-runtime.md).

## 3. Loop Nodes

| Node | Registered name | `value` output type | Combinator | Ports |
|---|---|---|---|---|
| `LoopInt` | `LoopInt` | `i32` | `loop_int(queue, value_key)`; `LoopInt::new(queue, value_key)?.with_if_empty(status)` / `.with_if_empty_key(key)` | `queue` (InOut String, required), `value` (Output `{key}`, required), `if_empty` (Input String, default `SUCCESS`) |
| `LoopBool` | `LoopBool` | `bool` | `loop_bool(queue, value_key)`; same constructor/terminal methods | same |
| `LoopDouble` | `LoopDouble` | `f64` | `loop_double(queue, value_key)`; same constructor/terminal methods | same |
| `LoopString` | `LoopString` | `String` | `loop_string(queue, value_key)`; same constructor/terminal methods | same |
| `LoopNode<T>` | `LoopNode` (custom name via `register_ports_as`) | any `T: PortValue` | `loop_node::<T>(queue, value_key)`; `LoopNode::<T>::new(queue, value_key)?` / `.with_if_empty(...)` / `.with_if_empty_key(...)` | same |

**Meaning**

- Iterates over a queue, writing the current element to `value` and ticking the child for each element.
- `queue` can be:
  - a semicolon-separated literal (e.g. `"1;2;3"`, `"true;false"`, `"1.5;2.5"`, `"hello;world"`; empty string = empty queue), or
  - a `{key}` pointer to a blackboard `Vec<T>` (copied into a local working queue per activation; original is unchanged), `SharedQueue<T>` (popped in place), or `String` (parsed as semicolon-separated text).
- Each tick pops one element and ticks the child. Child `Running` resumes without popping a new element; child `Success` returns `Running` and the next tick pops the next element; child `Skipped` also continues with the next element (`Running`); child `Failure` stops the loop and returns `Failure`.
- When the queue is empty and the child is not running, returns `if_empty` (default `Success`; accepts `SUCCESS`/`FAILURE`/`SKIPPED`, including a `{key}` pointer to a `String`).
- After completion or `halt()`, the next activation starts from the beginning (or re-reads the dynamic queue).
- `LoopNode<T>` provides the same ports and behavior for any custom `T: PortValue`; register it under a name such as
  `factory.register_ports_as::<LoopNode<Pose>>("LoopPose")?` and use it from `NodeDef`/XML.

```rust
let mut factory = Factory::new();
factory.register_builtins()?;

let def = TreeDefinition::new(
    "Main",
    NodeDef::new("LoopString")
        .with_port("queue", "hello;world")
        .with_port("value", "{item}")
        .with_port("if_empty", "SUCCESS")
        .with_child(NodeDef::new("AlwaysSuccess")),
);
let mut tree = factory.instantiate_tree(&def)?;
assert_eq!(tree.tick_until_complete()?, NodeState::Success);
```

```rust
// Dynamic Vec<T> queue: iterate 10, 20 without modifying the original
let mut bb = Blackboard::new();
bb.set(&Key::<Vec<i32>>::new("items"), vec![10, 20])?;
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("LoopInt")
        .with_port("queue", "{items}")
        .with_port("value", "{item}")
        .with_child(NodeDef::new("AlwaysSuccess")),
);
let mut tree = factory.instantiate_tree_with(&def, |b| b.with_blackboard(bb))?;
assert_eq!(tree.tick_until_complete()?, NodeState::Success);
```

```xml
<LoopInt queue="1;2;3" value="{val}">
  <OnValue/>
</LoopInt>
<LoopBool queue="true;false" value="{flag}">
  <OnFlag/>
</LoopBool>
<LoopDouble queue="1.5;2.5" value="{x}">
  <OnValue/>
</LoopDouble>
<LoopString queue="{words}" value="{word}">
  <OnWord/>
</LoopString>
```

Details: [`docs/design/loop-nodes.md`](design/loop-nodes.md).

## 4. Action and Blackboard Nodes

### AlwaysSuccess / AlwaysFailure / Sleep

| Node | Combinator | Port (Input) | Children |
|---|---|---|---|
| `AlwaysSuccess` | `always_success()` | none | 0 |
| `AlwaysFailure` | `always_failure()` | none | 0 |
| `Sleep` | `sleep(msec)` | `msec: u64` (required; `0` = immediate) | 0 |

**Meaning**

- `AlwaysSuccess` / `AlwaysFailure`: leaf actions that always return `Success` / `Failure`; useful as default branches, placeholders, and tests.
- `Sleep`: returns `Running` until `msec` has elapsed on the injected `Clock`, then returns `Success` (`msec == 0` succeeds immediately). `halt()` resets the timer.

```rust
let mut tree = TreeBuilder::new().build(always_success())?;
assert_eq!(tree.tick_once()?, NodeState::Success);

let clock = ManualClock::new();
let mut tree = TreeBuilder::new()
    .with_clock(Box::new(clock.clone()))
    .build(sleep(50))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
clock.advance(Duration::from_millis(50));
assert_eq!(tree.tick_once()?, NodeState::Success);
```

```xml
<AlwaysSuccess/>
<AlwaysFailure/>
<Sleep msec="50"/>
```

### SetBlackboard / UnsetBlackboard / WasEntryUpdated

| Node | Combinator | Ports | Children |
|---|---|---|---|
| `SetBlackboard` | `set_blackboard(output_key, value)` | `value: String` (Input, required), `output_key: String` (InOut, required) | 0 |
| `UnsetBlackboard` | `unset_blackboard(key)` | `key: String` (Input, required) | 0 |
| `WasEntryUpdated` | `was_entry_updated(entry)` | `entry: String` (Input, required) | 0 |

**Meaning**

- `SetBlackboard`: writes `value` to the target entry named by `output_key` (which can itself be a `{key}` pointer to a string entry holding the target name).
  - `value = "{source_key}"` copies the source entry's value and type (any custom type works; missing source or type conflict returns `NodeError`).
  - A literal `value`: if the target does not exist, creates a `String` entry; if it exists, parses the literal according to the target's current type (`bool`, integer widths, `f32`/`f64`, `String`). Parse failure or custom-typed target returns `NodeError` without modifying the target.
  - Always returns `Success` on a successful write; emits `BlackboardChanged`.
- `UnsetBlackboard`: removes the entry named by `key` (literal or `{key}` pointer); returns `Success` even if the entry does not exist (emits `BlackboardChanged(Removed)` only if it existed).
- `WasEntryUpdated`: a leaf action (no children). Returns `Success` if `entry` exists and its write sequence number changed since this node's previous tick; returns `Failure` if the entry does not exist or was not updated. The initial sequence number is 0, so an entry that already exists before the first tick returns `Success` on the first tick.

```rust
let mut tree = TreeBuilder::new()
    .build(
        seq()
            .child(set_blackboard("status", "running"))
            .child(was_entry_updated("status"))
            .child(unset_blackboard("status")),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);
assert!(tree.blackboard().get(&Key::<String>::new("status"))?.is_none());
```

```xml
<SetBlackboard value="running" output_key="status"/>
<SetBlackboard value="{source}" output_key="target"/>
<UnsetBlackboard key="status"/>
<WasEntryUpdated entry="status"/>
```

Details: [`docs/design/blackboard-actions.md`](design/blackboard-actions.md).

## 5. Queue Nodes (SharedQueue)

`SharedQueue<T>` is the core re-exported alias `Arc<Mutex<VecDeque<T>>>`.

| Node | Kind | Ports | Registration |
|---|---|---|---|
| `PopFromQueue<T>` | Action | `queue` (`{key}` Input → `SharedQueue<T>`), `popped_item` (`{key}` Output → `T`) | not in `register_builtins`; use `register_ports_as` or construct directly |
| `QueueSize<T>` | Action | `queue` (`{key}` Input), `size` (`{key}` Output → `i32`) | same |
| `ConsumeQueue<T>` | Decorator (1 child) | `queue` (`{key}` Input), `popped_item` (`{key}` Output → `T`) | same |

**Meaning**

- `PopFromQueue<T>`: pops the front element and writes it to `popped_item`; returns `Success`. Returns `Failure` if the queue is missing or empty. A poisoned mutex returns `NodeError`.
- `QueueSize<T>`: writes the queue length to `size` and returns `Success` when the queue is non-empty; returns `Failure` if missing or empty (`NodeError` if the length exceeds `i32::MAX`).
- `ConsumeQueue<T>`: repeatedly pops items, writes them to `popped_item`, and ticks its child until the queue is exhausted. While the child is `Running`, returns `Running` and resumes it on the next tick without popping; child `Failure` returns `Failure` immediately leaving the remaining queue intact; child `Success`/`Skipped` continues consuming; when the queue is missing/empty, returns the child's last result (default `Success`).
- Queue ports only accept `{key}` pointers (literal values report `LiteralNotAllowed`).

```rust
use std::collections::VecDeque;

fn int_queue(items: Vec<i32>) -> SharedQueue<i32> {
    Arc::new(Mutex::new(VecDeque::from(items)))
}

let mut bb = Blackboard::new();
bb.set(&Key::<SharedQueue<i32>>::new("q"), int_queue(vec![10, 20, 30]))?;
let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(node(PopFromQueue::<i32>::new("q", "item")))?;
assert_eq!(tree.tick_once()?, NodeState::Success);
assert_eq!(tree.blackboard().get(&Key::<i32>::new("item"))?, Some(10));

let mut bb = Blackboard::new();
bb.set(&Key::<SharedQueue<i32>>::new("q"), int_queue(vec![10, 20, 30]))?;
let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(node(QueueSize::<i32>::new("q", "n")))?;
assert_eq!(tree.tick_once()?, NodeState::Success);
assert_eq!(tree.blackboard().get(&Key::<i32>::new("n"))?, Some(3));

// ConsumeQueue drains the queue, ticking the child once per item
let mut bb = Blackboard::new();
bb.set(&Key::<SharedQueue<i32>>::new("q"), int_queue(vec![10, 20]))?;
let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(node(ConsumeQueue::<i32>::new("q", "item")).child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

Register under custom names for XML/`NodeDef` ("PopFromQueue"/"QueueSize"/"ConsumeQueue" are not in `register_builtins`):

```rust
let mut factory = Factory::new();
factory.register_builtins()?;
factory.register_ports_as::<PopFromQueue<i32>>("PopIntQueue")?;
factory.register_ports_as::<QueueSize<i32>>("SizeIntQueue")?;
factory.register_ports_as::<ConsumeQueue<String>>("ConsumeStrings")?;
```

```xml
<PopIntQueue queue="{q}" popped_item="{item}"/>
<SizeIntQueue queue="{q}" size="{n}"/>
<ConsumeStrings queue="{q}" popped_item="{item}">
  <HandleString/>
</ConsumeStrings>
```

Details: [`docs/design/queue-nodes.md`](design/queue-nodes.md).
