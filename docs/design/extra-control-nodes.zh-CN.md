# 扩展控制节点

[English](extra-control-nodes.md) | 简体中文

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
- 字符串比较规则与上游 `CheckStringEquality` 一致：先精确相等，再把两侧的枚举名通过工厂的 `EnumTable` 解析（`Factory::set_enum_table`，或经 `ScriptFactoryExt` 传入 `playact2-script` 枚举表时自动设置）并尝试解析为整数后按整数比较（`"01" == "1"`），再其次按枚举/浮点解析并按 `|a - b| <= f32::EPSILON` 比较（`"5" == "5.0"`）；`"5abc"`、`"5 "` 等带尾随/空白字符的值不会匹配数字 case。Rust 中也可通过 `SwitchN::with_enums(Arc<dyn EnumTable>)` 直接绑定枚举表。
- 每次 tick 重新读取变量并重新选择分支；若上次运行的子节点与本次匹配分支不同，先 `halt_child` 旧分支。
- 匹配分支返回 `Running` 时记录运行中分支；完成（含 `Skipped`）后复位全部子节点并返回该结果。
- `halt` 清除运行中分支并复位全部子节点。

## SequenceWithMemory

- 与 `Sequence` 相同按顺序 tick 子节点，但遇到 `Failure` 时不重置 `current_child_idx`：下次 tick 直接从失败的子节点（或后续索引）继续。
- 失败时 halt 当前索引到末尾的子节点；不重置已完成的索引。
- 全部子节点 `Success` 后复位全部子节点与索引并返回 `Success`；全部 `Skipped` 返回 `Skipped`。
- `halt` 只复位子节点与内部 active 标记，保留 `current_child_idx`（与上游一致）；下次 tick 仍从记忆位置继续。
- 组合器：`sequence_with_memory()`。

## ManualSelector

对应上游 `controls/manual_node.h` 的无头实现（库不依赖 ncurses TUI）；加入 `Factory::register_builtins`，可按 XML/配置实例化。

| 端口 | 方向 | 类型 | 默认值 | 说明 |
|---|---|---|---|---|
| `repeat_last_selection` | Input | `bool` | `false` | 为真且已有上次选择时复用上次选择，不重新读取 `selection`；支持 `{key}` 指针 |
| `selection` | Input | `String` | 可选（缺失时报错） | 子节点索引（非负整数），或 `SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED`；也支持 `{key}` 指针读取黑板中的 `String` 或整数（按非负索引解析） |

- 每次 tick 选定 `Child(index)` 时 tick 对应子节点并返回其结果；尚未完成时选中另一个子节点会先 halt 之前运行中的子节点。
- 选择 `Status` 时直接返回该状态（若之前有运行中子节点会先 halt）。
- `repeat_last_selection=true` 时复用上次选择（首次 tick 读取并记录）；`halt` 中止运行中子节点但保留上次选择。
- 缺失 `selection`、非法文本、负数/越界索引、黑板键缺失或不支持类型返回 `NodeError`。
- 允许 0 个子节点（仅能通过 `Status` 选择返回状态）；Rust 构建器：`manual_selector(repeat_last_selection, selection)` 或 `ManualSelector::new(..).with_selection(..)` / `.with_selection_key(..)`。

## AsyncSequence / AsyncFallback

- 对应上游以 `make_async` 注册的 `SequenceNode`/`FallbackNode`，加入 `register_builtins`，共享 `Sequence`/`Fallback` 的 manifest 端口（无）与节点类型。
- 逐 tick 让出语义与上游一致：
  - `AsyncSequence`：子节点本次 tick 从空闲状态开始并一次性返回 `Success`，若后面还有子节点，则先返回 `Running`（下一次 tick 继续后续子节点）；
  - `AsyncFallback`：子节点本次 tick 从空闲状态开始并一次性返回 `Failure`，若后面还有子节点，则先返回 `Running`；
  - 子节点此前处于 `Running`、本次 tick 才完成（`Success`/`Failure`）时不额外让出，继续处理后续子节点；
  - 让出时节点会发出树级唤醒信号（`NodeContext::emit_wake_up_signal`，可唤醒阻塞在 `Tree::sleep` 的宿主循环）；
  - `Skipped` 不触发让出；`halt` 复位让出状态与子节点。
- Rust 构建器：`Sequence::new().with_async(true)` / `Fallback::new().with_async(true)`。

## 使用示例

以下示例假定已导入 `use playact2::*;` 并创建内置节点工厂：

```rust
let mut factory = Factory::new();
factory.register_builtins()?;
```

### Switch2 .. Switch6

子节点顺序固定为 `case_1`、`case_2`、……、`case_N`、`default`，且必须恰好有 `N + 1` 个子节点。
`switch2()`..`switch6()` 构建器使用默认黑板键 `variable`、`case_1`..`case_N`（均为 `String`）：

```rust
let mut bb = Blackboard::new();
bb.set(&Key::<String>::new("variable"), "auto".to_string())?;
bb.set(&Key::<String>::new("case_1"), "manual".to_string())?;
bb.set(&Key::<String>::new("case_2"), "auto".to_string())?;

let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(
        switch2()
            .named("mode_switch")
            .child(always_failure().named("manual"))
            .child(always_success().named("auto"))
            .child(always_failure().named("default")),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

需要自定义端口时使用 `NodeDef`/`Factory` 或 XML；`variable` 与 `case_N` 均支持字面量或 `{blackboard_key}` 指针：

```rust
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Switch3")
        .with_port("variable", "{mode}")
        .with_port("case_1", "alpha")
        .with_port("case_2", "beta")
        .with_port("case_3", "gamma")
        .with_child(NodeDef::new("AlwaysFailure")) // case_1
        .with_child(NodeDef::new("AlwaysSuccess")) // case_2
        .with_child(NodeDef::new("AlwaysFailure")) // case_3
        .with_child(NodeDef::new("AlwaysFailure")), // default
);
let mut bb = Blackboard::new();
bb.set(&Key::<String>::new("mode"), "beta".to_string())?;
let mut tree = factory.instantiate_tree_with(&def, |b| b.with_blackboard(bb))?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

枚举名通过工厂枚举表解析；使用 `playact2-script` 时 `ScriptEnums` 实现了 `EnumTable`：

```rust
use std::sync::Arc;
use playact2_script::ScriptEnums;

let enums = Arc::new(
    ScriptEnums::new()
        .with_enum("RED", 1)
        .with_enum("BLUE", 2),
);
factory.set_enum_table(Arc::clone(&enums));
// `playact2_script::ScriptFactoryExt::register_script_nodes(Some(enums))` 也会自动设置该枚举表。

let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Switch2")
        .with_port("variable", "BLUE") // 枚举名 -> 2
        .with_port("case_1", "RED")
        .with_port("case_2", "2") // 数字字符串 -> 2
        .with_child(NodeDef::new("AlwaysFailure"))
        .with_child(NodeDef::new("AlwaysSuccess"))
        .with_child(NodeDef::new("AlwaysFailure")),
);
let mut tree = factory.instantiate_tree(&def)?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

等价的 XML（通过 `playact2_xml::XmlLoader` 加载）：

```xml
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Switch2 variable="BLUE" case_1="RED" case_2="2">
      <AlwaysFailure/>
      <AlwaysSuccess/>
      <AlwaysFailure/>
    </Switch2>
  </BehaviorTree>
</root>
```

```rust
let def = playact2_xml::XmlLoader::new().load(xml)?;
let mut tree = factory.instantiate_tree(&def)?;
```

`Switch2`..`Switch6` 也支持直接构造并绑定节点级枚举表：

```rust
let enums: Arc<dyn EnumTable> = Arc::new(
    ScriptEnums::new()
        .with_enum("RED", 1)
        .with_enum("BLUE", 2),
);
let switch = Switch2::from_port_values(&[
    PortValueDef { port: "variable".into(), value: "{mode}".into() },
    PortValueDef { port: "case_1".into(), value: "RED".into() },
    PortValueDef { port: "case_2".into(), value: "2".into() },
])?
.with_enums(Arc::clone(&enums));

let mut bb = Blackboard::new();
bb.set(&Key::<String>::new("mode"), "BLUE".to_string())?;
let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(
        node(switch)
            .named("mode_switch")
            .child(always_failure())
            .child(always_success())
            .child(always_failure()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

不依赖 `playact2-script` 时可直接实现 `EnumTable`：

```rust
struct MyEnums;
impl EnumTable for MyEnums {
    fn lookup(&self, name: &str) -> Option<i64> {
        match name {
            "RED" => Some(1),
            "BLUE" => Some(2),
            _ => None,
        }
    }
}
factory.set_enum_table(Arc::new(MyEnums));
```

### ParallelAll

```rust
// 有 3 个子节点时，max_failures = -1 等价于阈值 3：全部子节点失败才失败。
let mut tree = TreeBuilder::new()
    .build(
        parallel_all(-1)
            .named("load_all")
            .child(always_success())
            .child(always_failure())
            .child(always_success()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

```rust
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("ParallelAll")
        .with_port("max_failures", "1") // 支持字面量或 {key} 指针
        .with_child(NodeDef::new("AlwaysSuccess"))
        .with_child(NodeDef::new("AlwaysFailure")),
);
let mut tree = factory.instantiate_tree(&def)?;
assert_eq!(tree.tick_once()?, NodeState::Failure);
```

```xml
<ParallelAll max_failures="1">
  <AlwaysSuccess/>
  <AlwaysFailure/>
</ParallelAll>
```

### SequenceWithMemory

```rust
let mut tree = TreeBuilder::new()
    .build(
        sequence_with_memory()
            .named("retryable_pipeline")
            .child(always_success())
            .child(always_failure()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Failure);
// 下一次 tick 直接从第 2 个（失败的）子节点继续，不会重新执行第 1 个。
```

`node(SequenceWithMemory::new())` 等价；在 `NodeDef`/XML 中可使用 `SequenceWithMemory` 或与上游兼容的别名 `SequenceStar`：

```xml
<SequenceWithMemory>
  <AlwaysSuccess/>
  <AlwaysFailure/>
</SequenceWithMemory>
```

### ManualSelector

```rust
// 字面量选择：从 0 开始的子节点索引，或 SUCCESS/FAILURE/RUNNING/SKIPPED。
let mut tree = TreeBuilder::new()
    .build(
        manual_selector(false, "1")
            .named("pick")
            .child(always_failure())
            .child(always_success()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// `{key}` 黑板指针与 repeat_last_selection。
let mut bb = Blackboard::new();
bb.set(&Key::<i64>::new("choice"), 1)?;
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("ManualSelector")
        .with_port("selection", "{choice}")
        .with_port("repeat_last_selection", "true")
        .with_child(NodeDef::new("AlwaysFailure"))
        .with_child(NodeDef::new("AlwaysSuccess")),
);
let mut tree = factory.instantiate_tree_with(&def, |b| b.with_blackboard(bb))?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// 直接构造 Rust 节点：通过 with_selection_key 绑定黑板键。
let pick = ManualSelector::new(false).with_selection_key("choice");
```

```xml
<ManualSelector selection="{choice}" repeat_last_selection="false">
  <AlwaysFailure/>
  <AlwaysSuccess/>
</ManualSelector>
```

### AsyncSequence / AsyncFallback

```rust
use std::time::Duration;

let mut tree = TreeBuilder::new()
    .build(
        async_sequence()
            .named("cooperative")
            .child(always_success())
            .child(always_success()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Running); // 在第二个子节点前让出
assert!(tree.sleep(Duration::ZERO)); // 让出时已发出唤醒信号，sleep 立即返回
assert_eq!(tree.tick_once()?, NodeState::Success);

let mut tree = TreeBuilder::new()
    .build(
        async_fallback()
            .named("cooperative_fallback")
            .child(always_failure())
            .child(always_success()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Running);
assert_eq!(tree.tick_once()?, NodeState::Success);
```

`node(Sequence::new().with_async(true))` / `node(Fallback::new().with_async(true))` 等价；XML 使用 `AsyncSequence` / `AsyncFallback`：

```xml
<AsyncSequence>
  <AlwaysSuccess/>
  <AlwaysSuccess/>
</AsyncSequence>
```

## 与上游差异

- `SwitchN` 端口为强类型 `String`；枚举名通过 `EnumTable` 解析（`ScriptEnums` 实现了该 trait），而非上游的无类型 `Any` 端口。
- `ParallelAll` 内部状态与上游同步 tick 行为一致；不涉及异步线程。
- 不新增 `NodeKind` 变体，三者均为 `NodeKind::Control`。

## 测试

`crates/playact2/tests/builtin_extra_controls.rs` 覆盖：注册与 manifest 端口、`ParallelAll` 阈值/负索引/不可达阈值/跳过、`Switch2` 匹配/默认/数值字符串相等/枚举表比较/运行中切换分支/切换时 halt/子节点数校验、`Switch3` 及 `Switch4`..`Switch6` 构造、`SequenceWithMemory` 失败续跑/跳过/跨 halt 记忆。
`crates/playact2/tests/builtin_async_aliases.rs`（3 个）：`AsyncSequence`/`AsyncFallback` 注册与 manifest、`AsyncSequence` 逐个子节点让出、`AsyncFallback` 首个失败子节点后让出、已运行子节点完成时不额外让出。
`crates/playact2/tests/builtin_manual_selector.rs`（4 个）：`ManualSelector` 注册与 manifest 端口、字面量选择子节点、`{key}` 指针选择与 `repeat_last_selection`、状态选择/缺失选择/越界索引错误。
`crates/playact2/tests/builtin_builder_helpers.rs`（4 个）：`manual_selector`、`async_sequence`/`async_fallback`（含唤醒信号发送）、`switch2`/`switch3` 构建器辅助函数。
`crates/playact2/tests/builtin_sequence_star_alias.rs` 覆盖：`SequenceStar` 作为 `SequenceWithMemory` 的兼容别名注册（manifest 与基本实例化执行）。
