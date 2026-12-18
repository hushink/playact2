# Finally 节点

[English](finally.md) | 简体中文

`Finally` 是带清理块的控制节点：子节点 0 为主块，子节点 1 为清理块。已实现 `NodeManifest` / `FromPortValues`，加入
`Factory::register_builtins`（可经 XML 实例化），并提供组合器 `finally()`。

## 端口与结构

| 端口 | 方向 | 类型 | 默认值 | 说明 |
|---|---|---|---|---|
| `halt_timeout_msec` | Input | `u64` | `0` | `halt()` 持续 tick 清理块的最长时间（毫秒）；≤10 时仅 tick 清理块一次（支持字面量或 `{key}` 黑板指针） |

- 必须恰好 2 个子节点（主块 + 清理块），构建期由 `validate_children` 校验。
- `NodeKind::Control`。

## tick 语义

- 主块运行阶段：
  - 主块返回 `Running`：记录“主块已启动”，继续返回 `Running`。
  - 主块首次 tick 即返回 `Skipped`（从未 `Running` 过）：复位子节点，直接返回 `Skipped`，不执行清理块。
  - 主块返回 `Success` / `Failure`，或主块启动后返回 `Skipped`：记录主块结果，进入清理阶段。
  - 主块返回 `Err`：halt 主块，暂存错误，把主块结果视为 `Failure`，进入清理阶段（清理完成后重新抛出该错误）。
- 清理阶段：
  - 每次 tick 推进清理块；清理块返回 `Running` 时继续返回 `Running`（主块不再 tick）。
  - 清理块完成（`Success` / `Failure` / `Skipped`）：复位全部子节点并结束本次执行：
    1. 若主块暂存了错误：优先重新抛出主块错误（即使清理返回 `Failure`）；
    2. 否则若清理返回 `Failure`：整体返回 `Failure`（覆盖主块结果）；
    3. 否则返回主块结果（`Skipped` 如果主块启动后被跳过）。
  - 清理块返回 `Err`：丢弃主块暂存错误，复位子节点与内部状态并返回清理错误（覆盖主块错误）。

## halt 语义

- 主块运行中被 halt：halt 主块 → tick 清理块一次 → 若清理块仍 `Running` 则 halt 它 → 复位所有子节点与内部状态。
- 清理块运行中被 halt：不重复 halt 主块，清理块再 tick 一次 → 若仍 `Running` 则 halt → 复位状态。
- 清理块在 halt 中的错误被忽略（与上游 `haltChildNoThrow` / `finishCleanupDuringHalt` 的容错方向一致），
  `halt` 本身不因清理块失败而返回错误；主块暂存错误在 halt 时丢弃。
- halt 时清理块先 tick 一次；若仍为 `Running` 且 `halt_timeout_msec > 10`，则每 10ms（墙钟）再 tick 一次，直到完成或超时；超时后仍 `Running` 的清理块会被 halt。halt 期间清理块的错误被忽略。

## 与上游差异

- 上游 `halt()` 仅在从 tick 所在线程 halt 时运行超时循环，跨线程 halt 只 tick 一次并打印提示；本实现的 `Tree::halt` 为单线程（`&mut Tree`），因此总是应用超时循环。
- 上游的异常模型（C++ `std::exception_ptr`）对应为 `Result` 中的 `NodeError`：主块错误延迟到清理完成后传播，清理错误优先。
- 上游 halt 后通过 `resetStatus()` 通知观察者；本引擎统一负责节点状态重置与事件。
- 子节点 0 失败后是否继续 tick 其他子节点等由主块自身语义决定，`Finally` 只包裹其最终结果。

## 使用示例

```rust
use playact2::*;

// 子节点 0 为主块，子节点 1 为清理块。主块完成、失败或出错后清理块总会执行；
// 这里主块返回 Failure，清理块成功，因此整体返回 Failure。
let mut tree = TreeBuilder::new()
    .build(
        finally()
            .named("resource_guard")
            .child(always_failure().named("work"))
            .child(always_success().named("cleanup")),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Failure);
```

`halt_timeout_msec` 可通过 `NodeDef`/XML 配置（支持字面量或 `{key}` 指针）：

```rust
let mut factory = Factory::new();
factory.register_builtins()?;
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Finally")
        .with_port("halt_timeout_msec", "50") // 或 "{cleanup_timeout}"
        .with_child(NodeDef::new("DoWork"))
        .with_child(NodeDef::new("ReleaseResource")),
);
let mut tree = factory.instantiate_tree(&def)?;
tree.halt()?; // 清理块先 tick 一次，之后每 10ms 再 tick，直到完成或超过 50ms
```

```xml
<Finally halt_timeout_msec="50">
  <DoWork/>
  <ReleaseResource/>
</Finally>
```

`DoWork` / `ReleaseResource` 为业务自定义动作节点（测试中可用 `always_success()`/`always_failure()` 代替）。

## 测试

`crates/playact2/tests/builtin_finally.rs`（16 个）覆盖：注册与 manifest 端口、子节点数量校验、主块成功/失败后的清理、
清理失败覆盖主块结果（含主块启动后 Skipped）、主块异步等待与清理只执行一次、清理异步等待、未启动即 Skipped 跳过清理、
主块错误后执行清理并重新抛出、主块错误后清理异步续跑并重抛、清理错误覆盖主块错误、清理错误返回并复位状态（可重复执行）、
主块运行中 halt 单次清理并恢复、清理运行中 halt 单次清理、`halt_timeout_msec` 持续 tick 清理直到完成、`halt_timeout_msec` 超时后 halt 未完成的清理。
