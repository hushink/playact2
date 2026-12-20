# 与 BehaviorTree.CPP v4.11.2 官方示例交叉验证

[English](upstream-examples-cross-validation.md) | 简体中文

对照上游 tag [`4.11.2`](https://github.com/BehaviorTree/BehaviorTree.CPP/tree/4a4d1ca18c2fba690e950ec2ef0a883c49162346/examples)
的 `examples/t*.cpp`，在 `crates/playact2-xml/tests/upstream_examples.rs` 中复现了 11 个代表性使用案例的
XML、节点行为与预期输出；所有测试可离线重复运行：

```bash
cargo test -p playact2-xml --test upstream_examples
```

## 1. 用例结果总览

| 上游示例 | playact2 测试 | 结果 | XML/语义适配 |
|---|---|---|---|
| `t01_build_your_first_tree.cpp` | `upstream_t01_build_your_first_tree` | ✅ 通过 | XML 结构不变（根属性使用 `PLAYACT_format`）；自定义动作/条件用闭包注册；校验完整执行顺序与日志 |
| `t02_basic_ports.cpp` | `upstream_t02_basic_ports` | ✅ 通过 | XML 结构不变（根属性使用 `PLAYACT_format`）；`SaySomething`/`SaySomething2`/`ThinkWhatToSay` 输出端口写入与 `{the_answer}` 指针 |
| `t03_generic_ports.cpp` | `upstream_t03_generic_ports` | ✅ 通过（适配） | 自定义 `Position2D` 输出/输入指针与 Script 写入；字符串到自定义类型转换由 `PrintTarget` 适配器完成；脚本改用 Rhai 语法（`let`） |
| `t04_reactive_sequence.cpp` | `upstream_t04_reactive_sequence` | ✅ 通过 | XML 结构不变（根属性使用 `PLAYACT_format`）；验证 `Sequence` 只执行一次 `BatteryOK`，`ReactiveSequence` 每个 tick 都执行，日志顺序一致 |
| `t06_subtree_port_remapping.cpp` | `upstream_t06_subtree_port_remapping` | ✅ 通过（适配） | SubTree 端口 `target`/`result` 重映射通过；Script 直接写子树键改为带 Output 端口的 `SetResult`；脚本改用 Rhai 语法（`let`） |
| `t07_load_multiple_xml.cpp` | `upstream_t07_load_multiple_xml` | ✅ 通过（opt-in） | 三个 XML 结构不变（根属性使用 `PLAYACT_format`）；`XmlLoader::with_runtime_subtrees()` + `Factory::register_tree_definition` 实现分文件注册与按 ID 实例化 |
| `t09_scripting.cpp` | `upstream_t09_scripting` | ✅ 通过（opt-in + XML 转义） | `XmlLoader::with_anonymous_trees()` 支持无 ID `<BehaviorTree>`；`&&` 按 XML 规范转义为 `&amp;&amp;`；Script/Precondition 表达式改写为 Rhai 语法（`let`、双引号字符串）；枚举/Precondition/输出与上游 4 行一致 |
| `t10_observer.cpp` | `upstream_t10_observer` | ✅ 通过（opt-in） | `with_main_tree("MainTree")`；`StatisticsObserver` 统计路径/UID 查询、`apply_visitor` 与预期一致（按 playact2 完整路径查询） |
| `t15_nodes_mocking.cpp` | `upstream_t15_nodes_mocking` | ✅ 通过（适配） | `with_main_tree("MainTree")`；JSON 替换规则、`TestNode` 异步延迟/后置脚本、ManualClock 确定性推进；路径通配与 Rhai 语法适配见下 |
| `t16_global_blackboard.cpp` | `upstream_t16_global_blackboard` | ✅ 通过（Rhai 语法） | `@key` 根/全局前缀在共享黑板上解析为普通键（`{@value}` 端口指针与 `@value` 脚本标识符）；Script 改用 Rhai `let` |
| `t17_blackboard_backup.cpp` | `upstream_t17_blackboard_backup` | ✅ 通过（opt-in） | `with_main_tree("MainTree")`；`blackboard_backup`/`restore_blackboard` 两次 tick 日志完全一致；`playact2-config` 另提供上游格式的 `export_blackboard_json_compat` / `import_blackboard_json_compat` / `export_tree_json_compat` / `import_tree_json_compat` |

## 2. 交叉验证过程中补齐的 XML 兼容选项

为在不破坏既有默认严格语义的前提下对齐上游用法，`XmlLoader` 新增三个 opt-in 开关：

- `with_anonymous_trees()`：`<BehaviorTree>` 省略 `ID` 时按上游规则自动命名 `BehaviorTree_0`、`BehaviorTree_1`…；
- `with_main_tree(id)`：XML 未声明 `main_tree_to_execute` 时指定默认主树，便于 `load_document` 加载含多棵树但无主树属性的示例；
- `with_runtime_subtrees()`：`<SubTree>` 引用未在当前文档定义时保留为 `NodeDefKind::SubTreeRef`，配合
  `Factory::register_tree_definition` + `instantiate_tree` 在实例化期解析，对应上游分文件注册多棵树的写法。

默认行为保持不变：无 ID、多树缺主树、未定义子树仍分别报错（现有测试约束）。

## 3. 发现的差异与已知边界

以下差异已在交叉验证测试中显式适配；如需与上游行为逐字节兼容，可在后续作为独立设计决策处理：

1. **脚本方言**：上游使用 BehaviorTree.CPP 脚本方言（`=` 可创建新变量）；playact2-script 基于 Rhai 实现，
   新变量使用 `let`、字符串使用双引号、条件表达式使用 `if`。交叉验证把上游脚本片段改写为 Rhai 语法；
   上游 `@key` 根黑板前缀已支持（共享黑板上 `@key` 解析为 `key`），其余方言差异（`:=`、`..`、单引号字符串、`?:`）仍按 Rhai 语法处理。
2. **子树黑板模型与 Script 直接键**：上游每个子树独立黑板 + 端口映射覆盖子树内 Script 裸键写入；playact2
   采用单一共享黑板，XML 加载期展开 `<SubTree>` 并替换端口值中的 `{port}` 指针。`t06` 中把子树内
   Script 写 `result` 改为带 `Output<String>` 端口的 `SetResult` 节点，验证端口重映射链路；后续已补齐
   子树脚本裸键重写（条件属性与 `Script`/`ScriptCondition`/`Precondition` 中的裸键按 `{port}` 指针重映射
   改写，字面量重映射不重写；共享黑板架构保持不变）。
3. **泛型端口字符串转换**：上游 `getInput<CustomType>` 可在节点读取时把黑板字符串通过
   `convertFromString<CustomType>` 转换；playact2 `Input<T>` 已支持从字符串黑板条目转换（内置数值/`bool`
   自动转换，自定义类型通过 `PortValue::from_port_str`/`from_port_json` 或 `Input::with_parser`）。
   上游 `json:` 字面量前缀已支持：`parse_port_text`/端口解析把 `json:` 负载交给 `PortValue::from_port_json`
   （默认回退到 `from_port_str`）。`t03` 仍使用 `PrintTarget` 适配器，
   同时验证 `Output<Position2D>` → `{GoalPosition}` → `Input` 指针的强类型链路。
   上游多态端口（`registerPolymorphicCast`，`t19`）、`AnyTypeAllowed` 泛型端口与锁定端口内容
   （`getLockedPortContent`，`t13`）在 Rust 类型模型下无等价物，明确不覆盖。
4. **完整路径命名**：playact2 的 `fullPath()` 包含所有祖先节点（含匿名控制节点注册名），例如
   `Sequence/mysub/Sequence/action_subA`；上游 `t15` 示例规则 `mysub/action_*` 与 `t10` 的
   `getStatistics("last_action")` 依赖更短的路径表示。交叉验证中 `t10` 通过树快照按节点名取完整路径后查询
   `get_statistics_by_path`，`t15` 使用等价通配 `*mysub*/action_*`，并保留对 `with_main_tree` 等的验证。
5. **XML 严格性**：上游 `t09` 源码中 `if="A>-B && color != BLUE"` 含未转义 `&`；playact2 使用严格的
   `roxmltree` 解析器，交叉验证 XML 按规范写作 `&amp;&amp;`。
6. **未纳入本次交叉验证的上游 API**：`t12` 的 `AnyTypeAllowed`/`JsonExporter` 自定义类型注册表
   （`json:` 前缀已通过 `PortValue::from_port_json` 支持，但自定义类型需 Rust 实现）、`t13` 锁定端口内容、
   `t19` 多态端口、动态插件加载、Groot2/ZeroMQ 示例（按既定架构由自有 WebSocket 协议替代）、自定义
   `LoopPose` 模板注册（`t18`，核心 Loop/Queue 已由既有测试覆盖）。
   `ExportTreeToJSON`/`ImportTreeFromJSON` 与 `ExportBlackboardToJSON`/`ImportBlackboardFromJSON` 已由
   `playact2-config` 的上游格式辅助函数（`*_json_compat`，普通 JSON 值；已存在的强类型黑板条目会把数字/数组
   归一化回原类型）覆盖；`BlackboardJsonCodec` 仍提供带类型信封与自定义转换器的格式。由于 playact2 使用单一共享
   黑板而非上游每子树独立黑板，树 JSON 只有根节点一个条目。XML 校验/XSD 对齐也已补齐错误行号、
   `include/@ros_pkg`、上游 `BehaviorTree` XSD 形状，以及 SubTree 链按两层计入嵌套深度（与 4.11.2 一致）。
7. **根属性前缀**：playact2 XML 的根格式/版本属性使用 `PLAYACT_` 前缀（`PLAYACT_format`、`PLAYACT_version`），
   而非上游前缀；交叉验证 XML 仅在该属性名上不同。

## 4. 结论

- 11 个上游官方示例的树结构与核心行为语义（顺序/反应式组合、黑板指针、根/全局 `@` 键、SubTree 端口重映射、多文件注册、
  脚本枚举/Precondition、TreeObserver 统计、TestNode 替换、黑板备份恢复）均通过交叉验证。
- 需要适配的部分集中在：XML 解析严格性、Rhai 脚本方言、共享黑板模型、强类型端口转换与完整路径约定；
  这些均在测试注释与本报告中显式标注。
