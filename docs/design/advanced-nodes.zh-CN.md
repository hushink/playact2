# 高级内置节点（Timeout / Delay / RunOnce / KeepRunningUntilFailure / TryCatch）

[English](advanced-nodes.md) | 简体中文

> 在 v1 核心 16 个节点之上补充的常用高级节点；语义参考 BehaviorTree.CPP 4.11.2，
> 按 playact2 的同步 tick + 可注入 `Clock` 模型做确定性适配。

## 1. 节点与组合器

| 节点 | 组合器 | 分类 | 端口（manifest） |
|---|---|---|---|
| `Timeout` | `timeout(msec)` | Decorator | `msec`: u64，必填 |
| `Delay` | `delay(msec)` | Decorator | `delay_msec`: u64，必填 |
| `RunOnce` | `run_once(then_skip)` | Decorator | `then_skip`: bool，默认 `"true"` |
| `KeepRunningUntilFailure` | `keep_running_until_failure()` | Decorator | 无 |
| `TryCatch` | `try_catch(catch_on_halt)` | Control | `catch_on_halt`: bool，默认 `"false"` |

全部通过 `Factory::register_builtins()` 注册 manifest，支持 `Factory::instantiate_tree` / XML 加载。

## 2. 语义

### Timeout
- 首次 tick 开始计时（使用注入的 `Clock`）；`msec == 0` 永不超时。
- 每次 tick 入口与子节点返回 `Running` 后检查是否已超时：超时则 `halt_child(0)` 并返回 `Failure`。
- 子节点 `Success`/`Failure`：返回对应结果并复位计时器；`Skipped`：复位计时器并返回 `Skipped`。
- `halt()` 复位计时器并复位子节点。
- 与上游差异：上游用后台 TimerQueue 在超时瞬间（可能是 tick 中途）halt 子节点；playact2 同步核心只在 tick 边界检查超时，无法抢占正在执行的同步子节点。

### Delay
- 首次 tick 开始计时；等待期间返回 `Running` 且不 tick 子节点。
- 到达 `delay_msec` 后 tick 子节点；子节点完成时复位计时器，下次重新开始延迟；`Running` 时持续 tick 子节点。
- `msec == 0` 立即 tick 子节点；`halt()` 复位计时器并复位子节点。
- 与上游差异：同步计时在 tick 边界检查；子节点 `Skipped` 时复位计时器（上游客保持已完成状态）。

### RunOnce
- 首次执行子节点；子节点 `Running` 时继续 tick 直到完成；子节点 `Skipped` 时不标记已执行，原样返回 `Skipped`。
- 完成后：`then_skip == true` 时后续 tick 返回 `Skipped`；`then_skip == false` 时后续 tick 直接返回首次的 `Success`/`Failure`（不再 tick 子节点）。
- `halt()` 复位子节点，但保留已执行状态与记忆结果。

### KeepRunningUntilFailure
- 子节点 `Success`：复位子节点并返回 `Running`（继续循环）。
- 子节点 `Failure`：复位子节点并返回 `Failure`。
- 子节点 `Running`：返回 `Running`。
- 子节点 `Skipped`：返回 `Running`（与上游默认分支一致）。

### TryCatch
- 至少 2 个子节点：前 N-1 个按 Sequence 执行，最后一个是 catch 子节点。
- try 子节点 `Failure`：复位全部子节点并进入 catch；tick catch 子节点（`Running` 则继续返回 `Running`，后续完成时复位并返回 `Failure`）；无论 catch 结果如何，整体最终返回 `Failure`。
- 所有 try 子节点成功（或跳过）返回 `Success`；全部被跳过返回 `Skipped`。
- `catch_on_halt == true` 且节点在 try 阶段被 halt 时：先 halt 所有 try 子节点，再 tick 一次 catch 子节点（若 `Running` 则 halt 它），然后按常规复位。
- `halt()` 复位所有子节点并清空进度。

## 3. 使用示例

以下示例假定已导入 `use playact2::*;`。`ForeverRunning` 表示始终返回 `Running` 的叶子节点；
可用 `always_success()` / `always_failure()` 作为占位叶子节点。

```rust
use std::time::Duration;

// Timeout：使用注入的 Clock；到达 msec 后 halt 子节点并返回 Failure。
let clock = ManualClock::new();
let mut tree = TreeBuilder::new()
    .with_clock(Box::new(clock.clone()))
    .build(timeout(50).named("timeout").child(node(ForeverRunning)))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
clock.advance(Duration::from_millis(50));
assert_eq!(tree.tick_once()?, NodeState::Failure);

// Delay：等待 delay_msec 期间返回 Running，到达后再 tick 子节点。
let clock = ManualClock::new();
let mut tree = TreeBuilder::new()
    .with_clock(Box::new(clock.clone()))
    .build(delay(30).named("delay").child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
clock.advance(Duration::from_millis(30));
assert_eq!(tree.tick_once()?, NodeState::Success);

// RunOnce：首次完成后记住结果；then_skip=true 时后续 tick 返回 Skipped。
let mut tree = TreeBuilder::new().build(run_once(true).child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Success);
assert_eq!(tree.tick_once()?, NodeState::Skipped);

// KeepRunningUntilFailure：子节点 Success 时复位重试并返回 Running，直到子节点 Failure。
let mut tree =
    TreeBuilder::new().build(keep_running_until_failure().child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Running);

// TryCatch：前 N-1 个子节点组成 try 序列，最后一个子节点为 catch。
// 任一 try 子节点失败会进入 catch，整体最终总是返回 Failure。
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

等价的 XML / `NodeDef` 写法（所有节点均由 `Factory::register_builtins()` 注册）：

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

标量端口同样支持 `{key}` 黑板指针，例如
`NodeDef::new("Timeout").with_port("msec", "{timeout_ms}")` 或 `<Delay delay_msec="{delay_ms}">`。
完整可运行示例见[使用指南](../usage.zh-CN.md#7-装饰节点decorator与-loop-使用示例)。

## 4. 测试覆盖

`crates/playact2/tests/builtin_advanced.rs`（23 个测试）：
- RunOnce：默认跳过、`then_skip=false` 记忆结果、跳过子节点不标记、halt 保留记忆；
- KeepRunningUntilFailure：Success 循环 / Failure 停止 / Running 保持运行 / Skipped 保持运行；
- Timeout：超时 halt 子节点、`msec=0` 不超时、完成后重置计时器跨时钟、halt 重置计时器；
- Delay：等待期间不 tick 子节点完成、`msec=0` 立即、halt 重置、Running/Skipped 子节点；
- TryCatch：全部成功、失败进入 catch 返回 Failure、全跳过、try/catch Running 续跑、catch 跳过仍 Failure、`catch_on_halt` 开关、子节点数校验；
- 注册/manifest 元数据与 `TreeDefinition` 实例化（`RunOnce` 默认端口、`Delay(0)`、缺必填端口报错）。
