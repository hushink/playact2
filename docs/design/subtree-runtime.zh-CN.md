# SubTreeRef 运行时解析

[English](subtree-runtime.md) | 简体中文

补齐 `NodeDefKind::SubTreeRef { tree_id }` 在 `Factory::build_definition` / `Factory::instantiate_tree` 中的运行时解析：
通过工厂注册的子树定义把引用展开为 `SubTree` 包装节点 + 子树根，使配置格式（JSON/YAML/TOML/RON）与手工构造的
格式化 IR 可以直接表达子树复用（XML 加载器仍在加载期展开子树，不受影响）。

## Factory API

```rust
use playact2::{Factory, NodeDef, TreeDefinition};

let mut factory = Factory::new();
factory.register_builtins()?;
factory.register_tree_definition(TreeDefinition::new(
    "Sub",
    NodeDef::new("Sequence").with_child(NodeDef::new("AlwaysSuccess")),
))?;

let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Sequence").with_child(
        NodeDef::subtree_ref("Sub").with_instance_name("call"),
    ),
);
let tree = factory.instantiate_tree(&def)?;
```

- `Factory::register_tree_definition(TreeDefinition) -> Result<(), LoaderError>`：按 `def.id` 注册子树定义；重复 ID 返回错误。
- `Factory::tree_definition(&self, id: &str) -> Option<&TreeDefinition>`：查询已注册定义。
- `Factory::tree_definition_ids(&self) -> Vec<&str>`：按 ID 排序返回所有已注册子树定义 ID。
- `Factory::unregister_tree_definition(&mut self, id: &str) -> bool`：移除子树定义（返回是否存在并被移除）；之后引用该 ID 的 `SubTreeRef` 实例化会报未知子树错误，可重新注册。
- `Factory::registered_names(&self) -> Vec<&str>`：按名称排序返回所有已注册节点名。
- `Factory::unregister(&mut self, name: &str) -> bool`：移除节点注册（返回是否存在并被移除）；之后 `contains` / `manifest` / `node_models` / `build` / 实例化均不再包含该节点，可重新注册。
- `Factory::set_runtime_subtree_remapping(bool)`：启用/禁用运行期 `SubTreeRef` 端口重映射（默认禁用）。
- `Factory::set_strict_subtree_ports(bool)`：启用/禁用运行期 `SubTree` 模型必填端口校验（默认禁用）。
- `build_definition(&NodeDef)` / `instantiate_tree(&TreeDefinition)` 解析 `SubTreeRef`。

## 展开规则

`NodeDef::subtree_ref("Sub").with_instance_name("call")` 展开为与 XML 加载器一致的节点结构：

```text
SubTree(name="call", ports={ID="Sub"})
└── <Sub 定义的根节点及其子树>
```

- 包装节点使用已注册的 `SubTree` 节点（`Factory::register_builtins` 提供；若未注册 `SubTree` 则返回未知节点错误）。
- 包装节点实例名取 `SubTreeRef.instance_name`，缺省为 `tree_id`（与 XML 展开规则一致）。
- 包装节点的子节点为子树定义根节点的递归构建结果；子树内部的 `SubTreeRef`、条件属性、节点端口等全部正常处理。
- 子树定义可在同一棵树中被多次引用（每次引用独立构建包装节点与子树实例）。
- **端口重映射（opt-in）**：调用 `Factory::set_runtime_subtree_remapping(true)` 后，`SubTreeRef` 上的普通端口作为子树内 `{port}` 指针的替换规则：
  - 值为 `{name}` 指针时替换为映射值，其它值为字面量；
  - 嵌套子树的重映射逐层复合（外层先作用于内层 `SubTreeRef` 的端口值）；
  - 重映射只作用于属性端口（`ports`），不影响脚本条件属性脚本文本；
  - `SubTreeRef` 上的条件属性（`_failureIf`、`_onSuccess` 等）保留并编译到 `SubTree` 包装节点上（需要 `Factory::set_condition_compiler`）。
- **子树模型端口默认值/必填校验（opt-in）**：注册的子树定义可在其 `models` 中声明 `SubTree` 模型（`NodeModelKind::SubTree`，ID 等于子树 ID）：
  - 启用运行期重映射时，未显式重映射且带 `default` 的模型端口按默认值参与重映射（默认值中的 `{name}` 与上层重映射复合）；显式重映射优先；
  - 启用 `Factory::set_strict_subtree_ports(true)` 后，未显式重映射且无 `default` 的模型端口返回 `LoaderError`（信息包含子树 ID 与端口名）。
- 默认未启用重映射时，带端口的 `SubTreeRef` 仍返回错误（向后兼容）。

## 错误

| 情况 | `LoaderError` 信息 |
|---|---|
| 未注册的 `tree_id` | `unknown subtree '<id>'; register it with Factory::register_tree_definition` |
| 递归引用（含自引用） | `recursive subtree reference detected: A -> B -> A` |
| 默认禁用重映射时 `SubTreeRef` 携带端口 | `SubTreeRef '<id>' with port remapping is not supported at instantiation; expand/remap it in the loader or enable Factory::set_runtime_subtree_remapping` |
| 严格端口校验下缺少模型必填端口 | `subtree '<id>' is missing mandatory port '<port>' declared in <TreeNodesModel>` |
| 重复注册同一 ID | `tree definition '<id>' is already registered` |

## 与上游/XML 加载器的关系

- XML 加载器在加载期展开 `<SubTree>` 与端口重映射（`{port}` 替换），因此 XML 加载得到的 `TreeDefinition` 不包含 `SubTreeRef`；
  运行时解析主要服务于配置格式与手动构建的 IR（可选启用与 XML 同规则的端口重映射）。
- 上游 `SubTreeNode` 通过独立子树 Blackboard 实现作用域；本项目沿用已批准的共享黑板模型，运行时引用与 XML 展开完全一致。
- 缺少 `SubTree` 节点注册（未调用 `register_builtins` 且未手动注册）会在构建时返回未知节点错误。

## 测试

`crates/playact2/tests/subtree_runtime.rs`（4 个）：注册子树解析为 `SubTree` 包装节点及路径/节点数、嵌套与重复引用执行、
未知子树/重复注册/端口重映射/循环引用（含自引用）错误、根节点为 `SubTreeRef` 与 `build_definition` 直接构建。

`crates/playact2/tests/subtree_runtime_remap.rs`（5 个）：重映射 opt-in 与字面量/指针替换端到端、经嵌套子树复合重映射、
`SubTreeRef` 条件属性保留并编译到包装节点、子树模型默认端口重映射与显式优先、严格模式必填端口报错与放宽模式通过。

`crates/playact2/tests/factory_unregister.rs`（2 个）：`Factory::unregister` 移除节点注册（清单/构建/模型同步更新）并允许重新注册、
`Factory::unregister_tree_definition` 移除子树定义（引用实例化报错）并允许重新注册。

`crates/playact2/tests/factory_introspection.rs`（2 个）：`registered_names` 与 `tree_definition_ids` 的排序及注册/注销变化跟踪。
