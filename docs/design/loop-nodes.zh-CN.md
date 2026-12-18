# Loop 节点（LoopInt / LoopBool / LoopDouble / LoopString）

[English](loop-nodes.md) | 简体中文

按队列逐元素 tick 子节点的装饰器节点族，实现 `NodeManifest` / `FromPortValues`，加入 `Factory::register_builtins`（可经 XML 实例化）。

| 节点 | 注册名 | `value` 类型（Output 端口） |
|---|---|---|
| `LoopInt` | `LoopInt` | `i32`（对应上游 `int`） |
| `LoopBool` | `LoopBool` | `bool` |
| `LoopDouble` | `LoopDouble` | `f64` |
| `LoopString` | `LoopString` | `String` |

## 端口

| 端口 | 方向 | 类型 | 默认值 | 说明 |
|---|---|---|---|---|
| `queue` | InOut | `String`（manifest 标称；运行时按原始字符串/指针解析） | 必填 | 分号分隔的字面量队列，或 `{key}` 指针指向黑板中的动态队列 |
| `value` | Output | 对应元素类型 `T` | 必填（仅接受 `{key}` / `=` 指针） | 每轮弹出元素后写入的黑板条目 |
| `if_empty` | Input | `String` | `SUCCESS` | 队列为空且子节点未运行时返回的状态：`SUCCESS` / `FAILURE` / `SKIPPED` |

- 字面量队列：`"1;2;3"`、`"true;false"`、`"1.5;2.5"`、`"hello;world"`；空字符串 `""` 表示空队列（不会解析出一个空元素）。
- 每个元素用对应类型的 `PortValue::from_port_str` 解析；解析失败在构建期返回 `PortError::ParseFailed`。
- `value` 使用输出端口规则：字面量报 `PortError::LiteralNotAllowed`。

## 动态队列（黑板指针）

`queue="{key}"` 时在每次激活开始时读取该黑板条目，支持三种类型：

| 黑板条目类型 | 行为 |
|---|---|
| `Vec<T>` | 复制为本次激活的本地工作队列；原条目保持不变；完成后下次激活重新读取并复制（若未改动则再次完整迭代） |
| `SharedQueue<T>`（`Arc<Mutex<VecDeque<T>>>`，核心 re-export 为 `playact2::SharedQueue`） | 直接在该共享队列上 `pop_front`（原地消费）；完成后下次激活重新读取同一队列 |
| `String` | 按分号分隔文本解析为本次激活的本地工作队列 |

- 条目不存在视作空队列 → 返回 `if_empty`。
- 其他类型（含解析失败）返回 `NodeError`，不 tick 子节点。

## tick 语义

- 每次激活开始时重置续跑标记并准备工作队列。
- 子节点未在续跑时：从队列弹出一个元素写入 `value` 并 tick 子节点；队列为空则结束本次激活并返回 `if_empty`。
- 子节点返回 `Running`：记录续跑状态；后续 tick 不再弹出新元素（`value` 保持当前元素），直接继续 tick 子节点。
- 子节点返回 `Success`：复位子节点状态，返回 `Running`，下一次 tick 继续弹出下一个元素。
- 子节点返回 `Skipped`：不中止循环，返回 `Running`，下一次 tick 弹出下一个元素。
- 子节点返回 `Failure`：停止循环、复位子节点与激活状态并返回 `Failure`。
- 队列耗尽且子节点已完成：返回 `if_empty`（默认 `SUCCESS`），结束本次激活；静态队列与 `Vec<T>` 动态队列在下次激活时从头重新迭代。
- `halt` 复位激活状态与工作队列并 halt 子节点；下次 tick 从头开始新的激活。

## 与上游差异

- 不再使用 `BT::Any`/`SharedQueue` 类型擦除：黑板条目必须是强类型 `Vec<T>`、`SharedQueue<T>` 或 `String`；`SharedQueue<T>` 为 `Arc<Mutex<VecDeque<T>>>`（线程安全）。
- 子节点 `Failure`/`halt` 后本实现会显式复位激活状态，下次 tick 重新从头迭代；上游对 `Failure` 后的内部状态复用较隐晦。
- `LoopInt` 使用 `i32` 与上游 `int` 对应；不提供 `LoopAny`（上游也未在默认工厂注册）。
- 上游 `if_empty` 通过 `InputPort<NodeStatus>` 解析；本实现以 `String` 端口承载（字面量在构建期解析为 `Status`，仅接受 `SUCCESS`/`FAILURE`/`SKIPPED`；`{key}` 指针在 tick 队列为空时读取黑板 `String` 并解析）。

## 测试

`crates/playact2/tests/builtin_loop.rs`（11 个）覆盖：注册与 manifest 端口、`LoopInt/Bool/Double/String` 静态队列迭代与 `tick_until_complete`、空队列与 `if_empty` 三种状态、缺失动态键、子节点失败停止、子节点 Running 续跑不重复弹出、子节点 Skipped 继续循环、
静态队列完成后重启与 halt 后重启、`Vec<T>` 动态队列按激活复制且保留原件、`SharedQueue<T>` 原地弹出与追加、`String` 动态队列以及不支持的队列类型报错。
