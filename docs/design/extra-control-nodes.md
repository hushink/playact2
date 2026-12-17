# 扩展控制节点

补充 BehaviorTree.CPP v4 中常用的三个控制节点族，全部实现 `NodeManifest` / `FromPortValues` 并加入
`Factory::register_builtins`（可通过 XML 直接实例化）：

| 节点 | 注册名 | 端口 | 说明 |
|---|---|---|---|
| `ParallelAll` | `ParallelAll` | `max_failures: i32`（默认 `1`） | 等待全部子节点完成后再判定成功/失败 |
| `Switch2`..`Switch6` | `Switch2`..`Switch6` | `variable: String`、`case_1`..`case_N: String`（均可选） | 按变量值选择 `N` 个 case 子节点之一，最后一个子节点为 default |
| `SequenceWithMemory` | `SequenceWithMemory`（别名 `SequenceStar`） | 无 | 失败后保留当前子节点索引的顺序节点 |

## ParallelAll

- 每次 tick 只推进尚未完成的子节点；`Success`/`Failure` 记入已完成集合，`Failure` 额外累计失败数。
- 当所有子节点本轮均返回 `Skipped` 时返回 `Skipped`。
- 当 `本轮 skipped 子节点数 + 已完成数 >= 子节点数`：清零内部状态、`reset_children`，失败数达到阈值返回 `Failure`，否则 `Success`。
- `max_failures` 支持 Python 风格负索引：负值 `k` 等价于阈值 `max(children + k + 1, 0)`（`-1` 表示全部子节点都失败才失败）。
- 子节点数小于阈值时 tick 返回 `NodeError`（与上游 “Can never fail” 语义一致）。
- `halt` 清零状态并复位全部子节点。
- 组合器：`parallel_all(max_failures)`。

## Switch2 .. Switch6

- 子节点数量必须为 `N + 1`（`N` 个 case + 1 个 default），构建期由 `validate_children` 校验。
- 端口均为可选的 `Input<String>`（带文本转换器，`required = false`）：
  - `variable`：与各 case 比较的变量；支持 `{blackboard_key}` 指针或字面量默认值。缺省/未设置时走 default 子节点。
  - `case_1` .. `case_N`：各分支的匹配值（同样支持指针或字面量）。
  - 类型安全取舍：只接受字符串值（`Blackboard` 中应存 `String`）；不会像上游 `Any` 那样把任意黑板块目静默转成字符串。
- 字符串比较规则与上游 `CheckStringEquality` 一致：先精确相等，其次双方均能完整解析为整数时按整数比较（`"01" == "1"`），再其次双方均能完整解析为浮点时按 `|a - b| <= f32::EPSILON` 比较（`"5" == "5.0"`）；`"5abc"`、`"5 "` 等带尾随/空白字符的值不会匹配数字 case。
- 每次 tick 重新读取变量并重新选择分支；若上次运行的子节点与本次匹配分支不同，先 `halt_child` 旧分支。
- 匹配分支返回 `Running` 时记录运行中分支；完成（含 `Skipped`）后复位全部子节点并返回该结果。
- `halt` 清除运行中分支并复位全部子节点。

## SequenceWithMemory

- 与 `Sequence` 相同按顺序 tick 子节点，但遇到 `Failure` 时不重置 `current_child_idx`：下次 tick 直接从失败的子节点（或后续索引）继续。
- 失败时 halt 当前索引到末尾的子节点；不重置已完成的索引。
- 全部子节点 `Success` 后复位全部子节点与索引并返回 `Success`；全部 `Skipped` 返回 `Skipped`。
- `halt` 只复位子节点与内部 active 标记，保留 `current_child_idx`（与上游一致）；下次 tick 仍从记忆位置继续。
- 组合器：`sequence_with_memory()`。

## AsyncSequence / AsyncFallback

- 对应上游以 `make_async` 注册的 `SequenceNode`/`FallbackNode`，加入 `register_builtins`，共享 `Sequence`/`Fallback` 的 manifest 端口（无）与节点类型。
- 逐 tick 让出语义与上游一致：
  - `AsyncSequence`：子节点本次 tick 从空闲状态开始并一次性返回 `Success`，若后面还有子节点，则先返回 `Running`（下一次 tick 继续后续子节点）；
  - `AsyncFallback`：子节点本次 tick 从空闲状态开始并一次性返回 `Failure`，若后面还有子节点，则先返回 `Running`；
  - 子节点此前处于 `Running`、本次 tick 才完成（`Success`/`Failure`）时不额外让出，继续处理后续子节点；
  - `Skipped` 不触发让出；`halt` 复位让出状态与子节点。
- Rust 构建器：`Sequence::new().with_async(true)` / `Fallback::new().with_async(true)`。

## 与上游差异

- `SwitchN` 端口为强类型 `String`，不引入 `ScriptingEnumsRegistry` 枚举表；因此 case 值不解析枚举名。
- `ParallelAll` 内部状态与上游同步 tick 行为一致；不涉及异步线程。
- 不新增 `NodeKind` 变体，三者均为 `NodeKind::Control`。

## 测试

`crates/playact2/tests/builtin_extra_controls.rs` 覆盖：注册与 manifest 端口、`ParallelAll` 阈值/负索引/不可达阈值/跳过、`Switch2` 匹配/默认/数值字符串相等/运行中切换分支/切换时 halt/子节点数校验、`Switch3` 及 `Switch4`..`Switch6` 构造、`SequenceWithMemory` 失败续跑/跳过/跨 halt 记忆。
`crates/playact2/tests/builtin_async_aliases.rs`（3 个）：`AsyncSequence`/`AsyncFallback` 注册与 manifest、`AsyncSequence` 逐个子节点让出、`AsyncFallback` 首个失败子节点后让出、已运行子节点完成时不额外让出。
`crates/playact2/tests/builtin_sequence_star_alias.rs` 覆盖：`SequenceStar` 作为 `SequenceWithMemory` 的兼容别名注册（manifest 与基本实例化执行）。
