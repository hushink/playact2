# 内置节点参考

[English](builtin-nodes.md) | 简体中文

`playact2` 随库提供的全部内置节点参考：含义/语义、注册名、端口、组合器辅助函数与用法示例。所有节点类型和组合器函数均已在 crate 根重导出（`use playact2::*;`）。

- `Factory::register_builtins()` 注册第 1–4 节列出的全部节点，包括已注册的别名 `SequenceStar`、`AsyncSequence`、`AsyncFallback`。
- 第 5 节的泛型队列节点**不会**被 `register_builtins()` 注册；需要时通过 `Factory::register_ports_as::<T>("Name")` 按需注册，或直接构造使用。
- 节点通过 `Result<Status, NodeError>` 返回 `Status::{Success, Failure, Running, Skipped}`。组合节点在所有活动子节点都返回 `Skipped` 时返回 `Skipped`（各节点单独说明）。
- 示例默认已 `use playact2::*;`；需要具体动作时使用名为 `Work` 的用户自定义叶子节点，也可用 `always_success()` / `always_failure()` / `sleep(..)` 作为替身。
- 标量端口（数值、布尔、字符串，特别注明者除外）在 `NodeDef`/XML 中均支持字面量或 `{key}` 黑板指针。
- 与上游 BehaviorTree.CPP v4.11.2 的行为差异与完整测试清单见各节链接的设计文档（`docs/design/`）。

## 目录

1. [组合节点（Control）](#1-组合节点control)
   - [Sequence / Fallback / AsyncSequence / AsyncFallback](#sequence--fallback)
   - [ReactiveSequence / ReactiveFallback](#reactivesequence--reactivefallback)
   - [Parallel / ParallelAll](#parallel--parallelall)
   - [IfThenElse / WhileDoElse](#ifthenelse--whiledoelse)
   - [Switch2 .. Switch6](#switch2--switch6)
   - [ManualSelector](#manualselector)
   - [SequenceWithMemory / SequenceStar](#sequencewithmemory--sequencestar)
   - [TryCatch](#trycatch)
   - [Finally](#finally)
2. [装饰节点（Decorator）](#2-装饰节点decorator)
   - [Inverter / ForceSuccess / ForceFailure](#inverter--forcesuccess--forcefailure)
   - [Repeat / RetryUntilSuccessful](#repeat--retryuntilsuccessful)
   - [RunOnce](#runonce)
   - [KeepRunningUntilFailure](#keeprunninguntilfailure)
   - [Timeout / Delay](#timeout--delay)
   - [SkipUnlessUpdated / WaitValueUpdate](#skipunlessupdated--waitvalueupdate)
   - [SubTree](#subtree)
3. [循环节点（Loop）](#3-循环节点loop)
4. [动作与黑板节点](#4-动作与黑板节点)
   - [AlwaysSuccess / AlwaysFailure / Sleep](#alwayssuccess--alwaysfailure--sleep)
   - [SetBlackboard / UnsetBlackboard / WasEntryUpdated](#setblackboard--unsetblackboard--wasentryupdated)
5. [队列节点（SharedQueue）](#5-队列节点sharedqueue)

## 1. 组合节点（Control）

### Sequence / Fallback

| 节点 | 注册名 | 组合器 | 端口 | 子节点数 |
|---|---|---|---|---|
| `Sequence` | `Sequence`、`AsyncSequence` | `seq()`、`async_sequence()`、`Sequence::new().with_async(true)` | 无 | 1 个及以上 |
| `Fallback` | `Fallback`、`AsyncFallback` | `fallback()`、`async_fallback()`、`Fallback::new().with_async(true)` | 无 | 1 个及以上 |

**含义**

- `Sequence`：按顺序 tick 子节点。某个子节点返回 `Running` 时停在该索引；`Failure` 时 halt/重置子节点并返回 `Failure`；全部 `Success` 返回 `Success`；全部 `Skipped` 返回 `Skipped`（`Skipped` 与 `Success` 混合按 `Success` 处理）。
- `Fallback`：同样按顺序执行，但首个 `Success` 即成功返回，`Failure` 时继续下一个；全部 `Failure` 返回 `Failure`；全部 `Skipped` 返回 `Skipped`。
- `halt()` 重置当前子节点索引并重置所有子节点。
- `AsyncSequence` / `AsyncFallback`：语义同 `Sequence` / `Fallback`，区别在于：若某个子节点在本次 tick 从空闲状态开始并一次性完成（Sequence 为 `Success`，Fallback 为 `Failure`），且后面还有子节点，则让出一次——返回 `Running` 并发出树唤醒信号（会唤醒阻塞在 `Tree::sleep` 中的宿主）。适合做协作式决策/执行让出。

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

// 异步变体：第一个子节点成功后让出一个 tick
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

| 节点 | 组合器 | 端口 | 子节点数 |
|---|---|---|---|
| `ReactiveSequence` | `reactive_seq()` | 无 | 1 个及以上 |
| `ReactiveFallback` | `reactive_fallback()` | 无 | 1 个及以上 |

**含义**

- 两者每次 tick 都从第 0 个子节点重新开始，前面的条件子节点会被持续重新求值。
- 某个子节点返回 `Running` 时，会 halt 其余所有子节点并返回 `Running`。
- `ReactiveSequence`：遇到首个 `Failure` 就重置子节点并返回 `Failure`；全部 `Success` 返回 `Success`；全部 `Skipped` 返回 `Skipped`。
- `ReactiveFallback`：遇到首个 `Success` 就重置子节点并返回 `Success`；全部 `Failure` 返回 `Failure`；全部 `Skipped` 返回 `Skipped`。
- 与 `Sequence`/`Fallback` 的区别：已完成的条件每次 tick 都会重新检查。

```rust
let tree = reactive_seq()
    .named("safe_move")
    .child(node(BatteryOK))   // 每个 tick 都重新检查
    .child(node(MoveBase));

let tree = reactive_fallback()
    .named("behavior")
    .child(node(EmergencyStop)) // 最高优先级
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

| 节点 | 组合器 | 端口（Input） |
|---|---|---|
| `Parallel` | `parallel(success_count, failure_count)`；`with_success_count_key(key)`、`with_failure_count_key(key)` | `success_count: i32`（默认 `-1`）、`failure_count: i32`（默认 `1`） |
| `ParallelAll` | `parallel_all(max_failures)`；`with_max_failures_key(key)` | `max_failures: i32`（默认 `1`） |

**含义**

- 两者每个 tick 都会 tick 尚未完成的子节点，并记录已完成子节点。
- 阈值支持 Python 风格负索引：`k < 0` 等价于 `max(children + k + 1, 0)`；`-1` 表示“全部子节点”。若 `children < threshold`，tick 返回 `NodeError`（“永远不可能成功/失败”）。
- `Parallel`：达到成功阈值时返回 `Success`，达到失败阈值时返回 `Failure`，并 halt 其余子节点、清理状态。所有子节点都完成但都未越过阈值时返回 `Failure`（所有子节点都 `Skipped` 则返回 `Skipped`）；尚未完成时返回 `Running`。
- `ParallelAll`：等待所有子节点完成，然后若 `failure_count >= threshold` 返回 `Failure`，否则返回 `Success`；全部子节点 `Skipped` 返回 `Skipped`。

```rust
// 2 个子节点成功即成功，2 个失败即失败
let tree = parallel(2, 2)
    .named("parallel")
    .child(node(CheckSensorA))
    .child(node(CheckSensorB))
    .child(node(CheckSensorC));

// 等待全部子节点完成；3 个子节点时 max_failures = -1 表示全部失败才失败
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

| 节点 | 组合器 | 端口 | 子节点数 |
|---|---|---|---|
| `IfThenElse` | `if_then_else()` | 无 | 2 或 3（条件、then、[else]） |
| `WhileDoElse` | `while_do_else()` | 无 | 2 或 3（条件、do、[else]） |

**含义**

- `IfThenElse`：先 tick 条件子节点。`Running` → `Running`；`Skipped` → `Skipped`；`Success` → 执行 then 分支（子节点 1）；`Failure` → 若存在 else 分支（子节点 2）则执行，否则返回 `Failure`。返回所选分支的结果，分支完成后重置子节点。每次激活只求值一次条件。
- `WhileDoElse`：每个 tick 都重新求值条件，再 tick 对应分支。切换分支时先 halt 之前活动的分支。所选分支返回 `Running` 时保持 `Running`；完成后重置子节点。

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

| 节点 | 组合器 | 端口（均为可选 `Input<String>`） | 子节点数 |
|---|---|---|---|
| `Switch2`..`Switch6` | `switch2()`..`switch6()`；`switch2_with(variable, cases)`..`switch6_with(variable, cases)`；`SwitchN::new(variable, cases)` / `.with_variable(...)` / `.with_cases(...)` | `variable`、`case_1` .. `case_N` | `N + 1`（`case_1`..`case_N` 分支 + 最后一个默认分支） |

**含义**

- tick `variable` 匹配到的分支；若 `variable` 缺失/未设置或未匹配任何 case，则 tick 最后一个（默认）子节点。
- 比较规则：先做字符串完全相等；再通过工厂 `EnumTable`（`ScriptEnums` 实现了它）解析枚举名按整数比较；再按整数比较；再按浮点数以 `f32::EPSILON` 容差比较（`"5" == "5.0"`）。带尾随字符的值（如 `"5abc"`、`"5 "`）不会按数值匹配。
- 每个 tick 重新读取 `variable` 并重新选择分支；运行中的分支变化时先 halt 旧分支。运行中的分支在其完成前保持选中。
- 代码层配置：`SwitchN::new(variable, cases)`、`.with_variable(...)`、`.with_cases(...)` 与 `switchN_with(variable, cases)` 使用与 XML 端口一致的字面量 / `{key}` 指针语法；`switchN()` 保留默认黑板键 `variable` / `case_1..N`。

```rust
// builder 默认读取黑板键：variable、case_1..case_N（均为 String）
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
            .child(always_failure()), // 默认
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

```rust
// 通过 TreeDefinition/NodeDef 或 XML 自定义端口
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
        .with_child(NodeDef::new("AlwaysFailure")), // 默认
);
```

```xml
<Switch2 variable="AUTO" case_1="MANUAL" case_2="2">
  <AlwaysFailure/>
  <AlwaysSuccess/>
  <AlwaysFailure/>
</Switch2>
```

枚举比较与 `Switch4`..`Switch6` 示例见 [`docs/design/extra-control-nodes.zh-CN.md`](design/extra-control-nodes.zh-CN.md#switch2--switch6)。

### ManualSelector

| 节点 | 组合器 | 端口（Input） |
|---|---|---|
| `ManualSelector` | `manual_selector(repeat_last_selection, selection)`；`ManualSelector::new(...)` / `.with_selection(...)` / `.with_selection_key(...)` / `.with_repeat_last_selection_key(...)` | `repeat_last_selection: bool`（默认 `false`）、`selection: String`（manifest 可选，但运行期必需） |

**含义**

- 上游 ncurses 手动选择器的无头实现：选择来自 `selection` 端口（字面量或 `{key}` 黑板指针）。
- `selection` 为从 0 开始的子节点索引，或 `SUCCESS` / `FAILURE` / `RUNNING` / `SKIPPED`（直接返回该状态，不 tick 子节点）。
- 若选择切换到另一个子节点且之前有子节点处于 `Running`，先 halt 旧子节点。
- `repeat_last_selection = true` 时复用上次解析出的选择，不再重新读取 `selection`。
- 缺失/非法/越界的选择或不支持的黑板类型返回 `NodeError`。仅选择状态时允许 0 个子节点。

```rust
let mut tree = TreeBuilder::new()
    .build(
        manual_selector(false, "1")
            .named("pick")
            .child(always_failure())
            .child(always_success()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// 黑板指针：with_selection_key("choice")
let pick = ManualSelector::new(false).with_selection_key("choice");
```

```xml
<ManualSelector selection="{choice}" repeat_last_selection="false">
  <AlwaysFailure/>
  <AlwaysSuccess/>
</ManualSelector>
```

### SequenceWithMemory / SequenceStar

| 节点 | 注册名 | 组合器 | 端口 | 子节点数 |
|---|---|---|---|---|
| `SequenceWithMemory` | `SequenceWithMemory`，别名 `SequenceStar` | `sequence_with_memory()` | 无 | 1 个及以上 |

**含义**

- 类似 `Sequence`，但子节点 `Failure` 时保留当前子节点索引：下一次 tick 从失败的那个子节点继续，而不是从 0 重新开始。
- `Failure` 时 halt 从当前索引到末尾的子节点；此前已完成的子节点不重置。
- 全部子节点成功后重置子节点和索引并返回 `Success`；全部 `Skipped` 返回 `Skipped`。
- `halt()` 重置子节点但保留记住的索引；下一次 tick 继续从该位置开始。

```rust
let mut tree = TreeBuilder::new()
    .build(
        sequence_with_memory()
            .named("retryable_pipeline")
            .child(node(Step1))
            .child(node(Step2)),
    )?;
let _ = tree.tick_once()?; // 若返回 Failure，下一次 tick 从 Step2 继续
```

```xml
<SequenceWithMemory name="retryable_pipeline">
  <Step1/>
  <Step2/>
</SequenceWithMemory>
```

### TryCatch

| 节点 | 组合器 | 端口 | 子节点数 |
|---|---|---|---|
| `TryCatch` | `try_catch(catch_on_halt)`；`TryCatch::new(catch_on_halt)` / `.with_catch_on_halt_key(key)` | `catch_on_halt: bool`（默认 `false`） | 至少 2（最后一个是 catch 子节点） |

**含义**

- 前 `N - 1` 个子节点按 `Sequence` 顺序执行；最后一个子节点是 catch 子节点。
- 任一 try 子节点返回 `Failure` 时：重置子节点，tick catch 子节点（运行中则持续返回 `Running`），无论 catch 结果如何，整个节点最终总是返回 `Failure`。
- 所有 try 子节点成功（或 `Skipped` 与 `Success` 混合）→ `Success`；所有 try 子节点都跳过 → `Skipped`。
- `catch_on_halt = true`：在 try 阶段被 halt 时，先 halt try 子节点，再 tick catch 子节点一次（若仍为 `Running` 则 halt 它），然后重置状态。

```rust
let mut tree = TreeBuilder::new()
    .build(
        try_catch(false)
            .named("guarded")
            .child(always_success()) // try
            .child(always_failure()) // 失败的 try 子节点
            .child(always_success()), // 执行 catch，但整体结果仍为 Failure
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

| 节点 | 组合器 | 端口 | 子节点数 |
|---|---|---|---|
| `Finally` | `finally()`、`finally_with_timeout(halt_timeout_msec)`；`Finally::with_halt_timeout_msec(msec)` / `.with_halt_timeout_msec_key(key)` | `halt_timeout_msec: u64`（默认 `0`） | 恰好 2（主块、清理块） |

**含义**

- 子节点 0 是主块，子节点 1 是清理块。主块完成（`Success`/`Failure`，或启动后返回 `Skipped`）或出错后，清理块总会执行。
- 主块返回 `Running` 时整体返回 `Running`。主块首次 tick 即返回 `Skipped` 时不执行清理块。
- 清理块完成时：若主块有错误，优先重新抛出主块错误；否则清理块 `Failure` 覆盖主块结果为 `Failure`；否则返回主块结果。
- `halt()` 时：halt 主块，清理块获得一次 tick；若仍 `Running` 且 `halt_timeout_msec > 10`，则每 10ms（墙钟时间）再 tick 清理块直到完成或超时，超时后 halt 未完成的清理块。halt 期间清理块的错误会被忽略。

```rust
let mut tree = TreeBuilder::new()
    .build(
        finally()
            .named("resource_guard")
            .child(always_failure()) // 主块
            .child(always_success()), // 清理块
    )?;
assert_eq!(tree.tick_once()?, NodeState::Failure);
```

```xml
<Finally halt_timeout_msec="50">
  <DoWork/>
  <ReleaseResource/>
</Finally>
```

细节见 [`docs/design/finally.zh-CN.md`](design/finally.zh-CN.md)。

## 2. 装饰节点（Decorator）

### Inverter / ForceSuccess / ForceFailure

| 节点 | 组合器 | 端口 | 子节点数 |
|---|---|---|---|
| `Inverter` | `inverter()` | 无 | 恰好 1 |
| `ForceSuccess` | `force_success()` | 无 | 恰好 1 |
| `ForceFailure` | `force_failure()` | 无 | 恰好 1 |

**含义**

- `Inverter`：把子节点 `Success` ↔ `Failure` 互换；`Running` 和 `Skipped` 原样透传。子节点终态时 halt 子节点。
- `ForceSuccess`：子节点任意终态（`Success` 或 `Failure`）都变为 `Success`；`Running`/`Skipped` 透传。
- `ForceFailure`：子节点任意终态都变为 `Failure`；`Running`/`Skipped` 透传。
- 三者的 `halt()` 都转发给子节点。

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

| 节点 | 组合器 | 端口（Input） | 子节点数 |
|---|---|---|---|
| `Repeat` | `repeat(num_cycles)`；`with_num_cycles_key(key)` | `num_cycles: i32`（必填；`-1` 表示无限） | 恰好 1 |
| `RetryUntilSuccessful`（遗留别名 `RetryUntilSuccesful`） | `retry_until_successful(num_attempts)`；遗留别名 `retry_until_succesful`；`with_num_attempts_key(key)` | `num_attempts: i32`（必填；`-1` 表示无限） | 恰好 1 |

**含义**

- `Repeat`：在同一次 tick 内反复 tick 子节点，直到子节点返回 `Success` 累计 `num_cycles` 次，然后返回 `Success`。子节点 `Running` 会挂起循环直到其完成；子节点 `Failure` 清零计数并返回 `Failure`；子节点 `Skipped` 返回 `Skipped`。完成或 `halt()` 后进度清零。
- `RetryUntilSuccessful`：在同一次 tick 内反复 tick 子节点，直到返回 `Success`（返回 `Success`）或累计 `num_attempts` 次失败（返回 `Failure`）。`Running` 挂起；`Skipped` 返回 `Skipped`。完成或 `halt()` 后进度清零。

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

| 节点 | 组合器 | 端口（Input） | 子节点数 |
|---|---|---|---|
| `RunOnce` | `run_once(then_skip)`；`with_then_skip_key(key)` | `then_skip: bool`（默认 `true`） | 恰好 1 |

**含义**

- 持续 tick 子节点直到其首次完成（`Success` 或 `Failure`）或返回 `Skipped`。
- 完成后：`then_skip = true` 后续 tick 返回 `Skipped`；`then_skip = false` 后续 tick 直接返回记住的首次终态结果，不再 tick 子节点。
- 子节点 `Skipped` 不算已执行。`halt()` 重置子节点，但保留已执行状态与记住的结果。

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

| 节点 | 组合器 | 端口 | 子节点数 |
|---|---|---|---|
| `KeepRunningUntilFailure` | `keep_running_until_failure()` | 无 | 恰好 1 |

**含义**

- 持续 tick 子节点：子节点 `Success` 时重置子节点并返回 `Running`（继续循环）；子节点 `Failure` 时返回 `Failure`；`Running` 和 `Skipped` 均返回 `Running`。
- 适用于“循环直到子节点以失败表示停止”的模式。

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

细节见 [`docs/design/advanced-nodes.zh-CN.md`](design/advanced-nodes.zh-CN.md)。

### Timeout / Delay

| 节点 | 组合器 | 端口（Input） | 子节点数 |
|---|---|---|---|
| `Timeout` | `timeout(msec)`；`with_msec_key(key)` | `msec: u64`（必填；`0` 表示永不超时） | 恰好 1 |
| `Delay` | `delay(msec)`；`with_delay_msec_key(key)` | `delay_msec: u64`（必填；`0` 表示立即） | 恰好 1 |

**含义**

- 两者都用注入的 `Clock`（测试中用 `ManualClock`）计时，并在 tick 边界检查。
- `Timeout`：首次 tick 开始计时。子节点 `Running` 期间到期则 halt 子节点并返回 `Failure`。子节点 `Success`/`Failure` 时重置计时器并返回对应结果；`Skipped` 时重置并返回 `Skipped`。`halt()` 重置计时器。
- `Delay`：在 `delay_msec` 到达前不 tick 子节点、直接返回 `Running`；到达后 tick 子节点并透传其结果，子节点完成时重置计时器。`halt()` 重置计时器。
- 由于 tick 是同步的，超时无法在单次 tick 中途抢占子节点。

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

| 节点 | 组合器 | 端口（Input） | 子节点数 |
|---|---|---|---|
| `SkipUnlessUpdated` | `skip_unless_updated(entry)` | `entry: String`（必填） | 恰好 1 |
| `WaitValueUpdate` | `wait_value_update(entry)` | `entry: String`（必填） | 恰好 1 |

**含义**

- 两者跟踪 `entry` 的黑板写入序号，只有自上次检查后条目被写入时才 tick 子节点。
- 条目缺失或未更新时的返回：`SkipUnlessUpdated` 返回 `Skipped`；`WaitValueUpdate` 返回 `Running`。
- 子节点处于 `Running` 期间，后续 tick 直接恢复子节点，不重新检查条目；子节点完成后，下一次 tick 再检查是否有新更新。
- `halt()` 清除恢复标志并 halt 子节点。

```rust
let mut tree = TreeBuilder::new()
    .build(skip_unless_updated("config").child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Skipped); // 条目尚不存在/未更新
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

细节见 [`docs/design/blackboard-actions.zh-CN.md`](design/blackboard-actions.zh-CN.md)。

### SubTree

| 节点 | 组合器 | 端口 | 子节点数 |
|---|---|---|---|
| `SubTree` | `subtree(id)` | `ID: String`（必填，静态 ID） | 恰好 1 |

**含义**

- 一个装饰器边界，在展开后的子节点外标记具名子树；tick 子节点并原样透传其状态。
- XML/`NodeDef` 树中的 `SubTree` 定义在加载/实例化时展开，并可选做端口重映射；路径中保留子树边界（如 `Sequence/Recon/Scout`），便于监控与统计。同时支持运行期 `SubTreeRef` 解析。
- `halt()` 转发给子节点。

```rust
// 纯 Rust builder：把展开后的子树片段作为边界的子节点挂上
let tree = seq()
    .child(subtree("Init").child(node(RunInit)))
    .child(node(MainTask));

// 或展开从 XML 加载的 <SubTree>（见使用指南 §11）
```

```xml
<SubTree ID="Recon" target="{mission_target}" report="{recon_report}"/>
```

完整子树示例见 [`docs/usage.zh-CN.md`](usage.zh-CN.md#11-子树subtree使用示例)，运行期解析见 [`docs/design/subtree-runtime.zh-CN.md`](design/subtree-runtime.zh-CN.md)。

## 3. 循环节点（Loop）

| 节点 | 注册名 | `value` 输出类型 | 组合器 | 端口 |
|---|---|---|---|---|
| `LoopInt` | `LoopInt` | `i32` | `loop_int(queue, value_key)`；`LoopInt::new(queue, value_key)?.with_if_empty(status)` / `.with_if_empty_key(key)` | `queue`（InOut String，必填）、`value`（Output `{key}`，必填）、`if_empty`（Input String，默认 `SUCCESS`） |
| `LoopBool` | `LoopBool` | `bool` | `loop_bool(queue, value_key)`；同样的构造器与 if_empty 方法 | 同上 |
| `LoopDouble` | `LoopDouble` | `f64` | `loop_double(queue, value_key)`；同样的构造器与 if_empty 方法 | 同上 |
| `LoopString` | `LoopString` | `String` | `loop_string(queue, value_key)`；同样的构造器与 if_empty 方法 | 同上 |
| `LoopNode<T>` | `LoopNode`（可用 `register_ports_as` 自定义名称） | 任意 `T: PortValue` | `loop_node::<T>(queue, value_key)`；`LoopNode::<T>::new(queue, value_key)?` / `.with_if_empty(...)` / `.with_if_empty_key(...)` | 同上 |

**含义**

- 遍历一个队列，把当前元素写入 `value` 并对每个元素 tick 子节点。
- `queue` 可以是：
  - 分号分隔的字面量（如 `"1;2;3"`、`"true;false"`、`"1.5;2.5"`、`"hello;world"`；空字符串表示空队列），或
  - `{key}` 指向黑板 `Vec<T>`（每次激活复制到本地工作队列，不修改原条目）、`SharedQueue<T>`（就地弹出消费）或 `String`（按分号分隔文本解析）。
- 每个 tick 弹出一个元素并 tick 子节点。子节点 `Running` 时直接恢复、不弹新元素；子节点 `Success` 返回 `Running`，下一 tick 弹出下一个元素；子节点 `Skipped` 也继续处理下一元素（返回 `Running`）；子节点 `Failure` 停止循环并返回 `Failure`。
- 队列为空且子节点未运行时，返回 `if_empty`（默认 `Success`；只接受 `SUCCESS`/`FAILURE`/`SKIPPED`，也支持 `{key}` 指向 `String` 黑板条目）。
- 完成后或 `halt()` 后，下一次激活从头开始（或重新读取动态队列）。
- `LoopNode<T>` 对任意自定义 `T: PortValue` 提供相同端口与语义；用
  `factory.register_ports_as::<LoopNode<Pose>>("LoopPose")?` 注册后即可在 `NodeDef`/XML 中使用。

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
// 动态 Vec<T> 队列：依次遍历 10、20，不修改原条目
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

细节见 [`docs/design/loop-nodes.zh-CN.md`](design/loop-nodes.zh-CN.md)。

## 4. 动作与黑板节点

### AlwaysSuccess / AlwaysFailure / Sleep

| 节点 | 组合器 | 端口（Input） | 子节点数 |
|---|---|---|---|
| `AlwaysSuccess` | `always_success()` | 无 | 0 |
| `AlwaysFailure` | `always_failure()` | 无 | 0 |
| `Sleep` | `sleep(msec)` | `msec: u64`（必填；`0` 立即完成） | 0 |

**含义**

- `AlwaysSuccess` / `AlwaysFailure`：永远返回 `Success` / `Failure` 的叶子动作；适用于默认分支、占位和测试。
- `Sleep`：使用注入的 `Clock` 等待 `msec` 毫秒，期间返回 `Running`，到期返回 `Success`（`msec == 0` 立即成功）。`halt()` 重置计时器。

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

| 节点 | 组合器 | 端口 | 子节点数 |
|---|---|---|---|
| `SetBlackboard` | `set_blackboard(output_key, value)` | `value: String`（Input，必填）、`output_key: String`（InOut，必填） | 0 |
| `UnsetBlackboard` | `unset_blackboard(key)` | `key: String`（Input，必填） | 0 |
| `WasEntryUpdated` | `was_entry_updated(entry)` | `entry: String`（Input，必填） | 0 |

**含义**

- `SetBlackboard`：把 `value` 写入 `output_key` 指定的条目（`output_key` 本身也可以是 `{key}` 指针，指向存放目标条目名的字符串条目）。
  - `value = "{source_key}"`：连同类型一起复制源条目（支持任意自定义类型；源不存在或目标类型冲突返回 `NodeError`）。
  - 字面量 `value`：目标不存在时创建 `String` 条目；目标已存在时按目标当前类型解析字面量（`bool`、各宽度整数、`f32`/`f64`、`String`）。解析失败或目标为自定义类型则返回 `NodeError`，不修改目标。
  - 写入成功返回 `Success`，并发出 `BlackboardChanged`。
- `UnsetBlackboard`：删除 `key` 指定的条目（字面量或 `{key}` 指针）；条目不存在也返回 `Success`（只有存在时才发出 `BlackboardChanged(Removed)`）。
- `WasEntryUpdated`：叶子动作（无子节点）。若 `entry` 存在且其写入序号相对本节点上一次 tick 发生变化则返回 `Success`；条目不存在或未更新返回 `Failure`。初始记录序号为 0，因此首次 tick 前已存在的条目在第一次 tick 会返回 `Success`。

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

细节见 [`docs/design/blackboard-actions.zh-CN.md`](design/blackboard-actions.zh-CN.md)。

## 5. 队列节点（SharedQueue）

`SharedQueue<T>` 是核心重导出的类型别名 `Arc<Mutex<VecDeque<T>>>`。

| 节点 | 类型 | 端口 | 注册方式 |
|---|---|---|---|
| `PopFromQueue<T>` | Action | `queue`（`{key}` Input → `SharedQueue<T>`）、`popped_item`（`{key}` Output → `T`） | 不在 `register_builtins`；用 `register_ports_as` 或直接构造 |
| `QueueSize<T>` | Action | `queue`（`{key}` Input）、`size`（`{key}` Output → `i32`） | 同上 |
| `ConsumeQueue<T>` | Decorator（1 个子节点） | `queue`（`{key}` Input）、`popped_item`（`{key}` Output → `T`） | 同上 |

**含义**

- `PopFromQueue<T>`：弹出队首元素写入 `popped_item` 并返回 `Success`；队列缺失或为空返回 `Failure`；互斥锁中毒返回 `NodeError`。
- `QueueSize<T>`：队列非空时把长度写入 `size` 并返回 `Success`；缺失或为空返回 `Failure`（长度超过 `i32::MAX` 返回 `NodeError`）。
- `ConsumeQueue<T>`：循环弹出元素写入 `popped_item` 并 tick 子节点直到队列耗尽。子节点 `Running` 时返回 `Running`，下一 tick 直接恢复子节点而不弹新元素；子节点 `Failure` 立即返回 `Failure`，剩余队列保留；子节点 `Success`/`Skipped` 继续消费；队列缺失/为空时返回子节点最后一次结果（默认 `Success`）。
- 队列端口只接受 `{key}` 指针（字面量会报 `LiteralNotAllowed`）。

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

// ConsumeQueue 清空队列，每个元素 tick 一次子节点
let mut bb = Blackboard::new();
bb.set(&Key::<SharedQueue<i32>>::new("q"), int_queue(vec![10, 20]))?;
let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(node(ConsumeQueue::<i32>::new("q", "item")).child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

在 XML/`NodeDef` 中使用时，需要以自定义名称注册（"PopFromQueue"/"QueueSize"/"ConsumeQueue" 不在 `register_builtins` 中）：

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

细节见 [`docs/design/queue-nodes.zh-CN.md`](design/queue-nodes.zh-CN.md)。
