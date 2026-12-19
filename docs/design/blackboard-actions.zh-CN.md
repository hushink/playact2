# 黑板操作与更新检测节点

[English](blackboard-actions.md) | 简体中文

补齐 BehaviorTree.CPP v4 的黑板读写与条目更新追踪能力，全部加入 `Factory::register_builtins`：

| 节点 | 注册名 | 类型 | 端口 |
|---|---|---|---|
| `SetBlackboard` | `SetBlackboard` | Action | `value: String`（必填）、`output_key: String`（InOut，必填） |
| `UnsetBlackboard` | `UnsetBlackboard` | Action | `key: String`（必填） |
| `WasEntryUpdated` | `WasEntryUpdated` | Action | `entry: String`（必填） |
| `SkipUnlessUpdated` | `SkipUnlessUpdated` | Decorator | `entry: String`（必填） |
| `WaitValueUpdate` | `WaitValueUpdate` | Decorator | `entry: String`（必填） |

## 核心黑板增强（`playact2::Blackboard`）

- **写入序号**：黑板为每个条目记录 `sequence_id: u64`，`Blackboard::set` 每次成功写入都会递增全局序号
  （类型不匹配失败时不变）。`Blackboard::sequence_id(&str) -> Option<u64>` 查询当前序号，条目不存在返回 `None`。
- **复制条目**：`Blackboard::copy_entry(source, target) -> Result<bool, BlackboardError>`：
  - 源不存在返回 `Ok(false)`；
  - 目标已存在但类型不同返回 `TypeMismatch` 且不修改目标；
  - 成功时保留源条目的完整 Rust 类型与值（值视图内部不可变，共享 `Arc` 安全），并分配新的 `sequence_id`。
- **删除任意条目**：`Blackboard::unset(key) -> bool`，不关心类型；返回条目此前是否存在。
- `Blackboard` 新增 `Clone`（条目值不可变，克隆后各自独立演进序号）。
- 现有 `get`/`set`/`remove`/`snapshot` 行为不变；`snapshot` 不暴露序号。
- **根/全局前缀 `@`**：所有以 `@` 开头的键名（`Key::new("@key")`、`set`/`get`/`unset`/`copy_entry`/`subscribe_key`、`SetBlackboard`/`UnsetBlackboard` 与端口 `{@key}` 指针）在共享黑板上等价于 `key`。
- **订阅生命周期**：`subscribe_key`（及 `Input::subscribe`/`InOut::subscribe`）绑定到条目本身：`unset`/`remove`/`clear` 在通知 `None` 后丢弃该键订阅，同名条目重建后不再回调；`subscribe_entry`（黑板级监听）不受删除影响。

## 节点语义

### SetBlackboard

- `output_key` 支持字面量条目名或 `{key}` 指针（指针指向保存“目标条目名”的字符串黑板块目）。
- `value`：
  - `{source_key}`：把源条目连同类型复制到目标（任意自定义类型均可）；源不存在返回 `NodeError`；
    目标类型冲突返回 `NodeError`（来源 `BlackboardError::TypeMismatch`）。
  - 字面量：
    - 目标不存在：创建 `String` 条目写入字面量；
    - 目标已存在：按目标当前类型解析字面量（支持 `bool`、各宽度整数、`f32`/`f64`、`String` 的 `PortValue` 转换规则）；
      解析失败或目标为自定义类型时返回 `NodeError` 且不修改目标。
- 成功写入后发出 `ObserverEvent::BlackboardChanged(BlackboardChangeKind::Written)`。
- 组合器：`set_blackboard(output_key, value)`。

### UnsetBlackboard

- `key` 支持字面量条目名或 `{key_var}` 指针。
- 条目存在时删除并发出 `BlackboardChanged(Removed)`；不存在也返回 `Success`（不发事件）。
- 组合器：`unset_blackboard(key)`。

### WasEntryUpdated

- `entry` 为条目名（`{key}` / `=` 指针会去掉包装后作为条目名解析，与上游 `entry_str` 处理一致）。
- tick 行为：
  - 条目不存在 → `Failure`（保留上次序号）；
  - 条目存在且当前序号 != 上次记录序号 → 更新记录并返回 `Success`；
  - 序号相同 → `Failure`。
- 初始记录序号为 0，因此条目在首次 tick 前已存在时，首次 tick 返回 `Success`（与上游 `sequence_id` 语义一致）。
- 组合器：`was_entry_updated(entry)`。

### SkipUnlessUpdated / WaitValueUpdate

共享 `EntryUpdatedDecorator` 逻辑，区别仅是“条目未更新/不存在”时的返回值：

| 节点 | 未更新时返回 |
|---|---|
| `SkipUnlessUpdated` | `Skipped` |
| `WaitValueUpdate` | `Running` |

- 条目更新时 tick 子节点并返回其结果，同时记录当前序号。
- 若子节点返回 `Running`，后续 tick 直接续跑子节点（`still_executing_child`），期间不再检查条目；
  子节点完成后，下一次 tick 才重新检查条目更新（运行期间发生的更新会在此时被消费）。
- `halt` 清除续跑标记并 halt 子节点。
- 组合器：`skip_unless_updated(entry)`、`wait_value_update(entry)`。

## 与上游差异

- `SetBlackboard` 的 `value`/`output_key` 在类型化模型下按字符串解析；字面量只支持内建 `PortValue` 类型，
  自定义类型请使用 `{source_key}` 指针复制。
- 不依赖 `BT::Any` 的动态转换；写入仍受黑板类型锁约束。
- `sequence_id` 是黑板级全局递增计数器（不暴露给 API 之外的底层条目信息）。
- 本实现额外向观察者发送 `BlackboardChanged` 事件（上游无对应观察者事件模型）；两个节点都通过受控的 `BlackboardMut` 路径写入。

## 测试

- `crates/playact2/tests/blackboard_dynamic.rs`（5 个）：序号递增/类型错误不递增、自定义类型复制、缺失源/类型冲突、自复制刷新序号、任意类型 unset。
- `crates/playact2/tests/builtin_blackboard_actions.rs`（14 个）：注册与 manifest、SetBlackboard 指针复制/缺失/类型冲突/字面量创建与类型转换/解析错误/自定义类型/指针 output_key/观察者事件、
  UnsetBlackboard 字面量与指针删除/事件、WasEntryUpdated 首更新与后续变化/删除重建/指针 entry、SkipUnlessUpdated 跳过/更新/续跑/运行中更新消费/halt、WaitValueUpdate 等待/更新/续跑。
