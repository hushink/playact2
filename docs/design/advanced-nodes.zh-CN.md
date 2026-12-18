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
- 子节点 `Skipped`：返回 `Skipped`（与上游默认分支返回自身 `RUNNING` 不同，按本项目跳过传播约定统一）。

### TryCatch
- 至少 2 个子节点：前 N-1 个按 Sequence 执行，最后一个是 catch 子节点。
- try 子节点 `Failure`：复位全部子节点并进入 catch；tick catch 子节点（`Running` 则继续返回 `Running`，后续完成时复位并返回 `Failure`）；无论 catch 结果如何，整体最终返回 `Failure`。
- 所有 try 子节点成功（或跳过）返回 `Success`；全部被跳过返回 `Skipped`。
- `catch_on_halt == true` 且节点在 try 阶段被 halt 时：先 halt 所有 try 子节点，再 tick 一次 catch 子节点（若 `Running` 则 halt 它），然后按常规复位。
- `halt()` 复位所有子节点并清空进度。

## 3. 测试覆盖

`crates/playact2/tests/builtin_advanced.rs`（23 个测试）：
- RunOnce：默认跳过、`then_skip=false` 记忆结果、跳过子节点不标记、halt 保留记忆；
- KeepRunningUntilFailure：Success 循环 / Failure 停止 / Running 透传 / Skipped 透传；
- Timeout：超时 halt 子节点、`msec=0` 不超时、完成后重置计时器跨时钟、halt 重置计时器；
- Delay：等待期间不 tick 子节点完成、`msec=0` 立即、halt 重置、Running/Skipped 子节点；
- TryCatch：全部成功、失败进入 catch 返回 Failure、全跳过、try/catch Running 续跑、catch 跳过仍 Failure、`catch_on_halt` 开关、子节点数校验；
- 注册/manifest 元数据与 `TreeDefinition` 实例化（`RunOnce` 默认端口、`Delay(0)`、缺必填端口报错）。
