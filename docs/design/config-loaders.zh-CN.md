# 配置格式加载器与写出器（JSON / YAML / TOML / RON）

[English](config-loaders.md) | 简体中文

`playact2-config` 为 `TreeDefinition` 提供 XML 之外的四种文本配置格式：
JSON、YAML、TOML、RON。实现核心 `TreeLoader` 抽象（`Source = str`），并与 `Factory::build_definition` /
`instantiate_tree` 无缝配合。除核心 `playact2` 外依赖 `serde`、`serde_json`、`serde_yaml_ng`、`toml`、`ron`。

## 统一配置结构

四种格式共享同一字段模型：

```json
{
  "id": "Main",
  "root": {
    "type": "Sequence",
    "name": "root",
    "ports": { "foo": "bar", "_failureIf": "x > 1" },
    "children": [
      { "type": "AlwaysSuccess" },
      {
        "type": "SetBlackboard",
        "ports": { "value": "42", "output_key": "x" }
      }
    ]
  }
}
```

| 字段 | 必填 | 说明 |
|---|---|---|
| `id` | 是 | 树 ID（`TreeDefinition::id`） |
| `root` | 是 | 根节点配置 |
| `type` | 与 `subtree` 二选一 | 节点注册名（`NodeDefKind::Node { registration_name }`） |
| `subtree` | 与 `type` 二选一 | 子树引用 ID（`NodeDefKind::SubTreeRef { tree_id }`） |
| `name` | 否 | 实例名（`NodeDef::instance_name`）；省略/空串视为 `None` |
| `ports` | 否 | `端口名 -> 字符串值` 映射，**保留书写顺序**；值必须是字符串 |
| `children` | 否 | 子节点配置数组；`subtree` 节点不允许有 `children` |
| `models` | 否 | `TreeNodesModel` 节点/端口元数据数组（`TreeDefinition.models`，同 XML） |

- 保留的前后置条件属性（`_failureIf`、`_onSuccess` 等）直接作为 `ports` 的键书写，由 `Factory::set_condition_compiler`
  在实例化时剥离并编译，与 XML 一致。
- 各格式示例（YAML / TOML / RON）：

```yaml
id: Main
root:
  type: Sequence
  children:
    - type: AlwaysSuccess
```

```toml
id = "Main"

[root]
type = "Sequence"
ports = { foo = "bar" }

[[root.children]]
type = "AlwaysSuccess"
```

```ron
(
  id: "Main",
  root: (
    type: "Sequence",
    ports: {"foo": "bar"},
    children: [(type: "AlwaysSuccess")],
  ),
)
```

### 多树文档（`subtrees`）

顶层可选的 `subtrees` 数组可在同一文件中声明主树引用的子树定义：

```json
{
  "id": "Main",
  "root": {
    "type": "Sequence",
    "children": [ { "subtree": "Sub", "name": "call" } ]
  },
  "subtrees": [
    { "id": "Sub", "root": { "type": "AlwaysSuccess" } }
  ]
}
```

- `ConfigLoader::load_document(text)` / `load_document_file(path)` 返回 `TreeDocument { main, subtrees }`；
- `TreeDocument::register_subtrees(&mut Factory)` 将 `subtrees` 逐个注册为 `Factory::register_tree_definition`，随后即可
  `factory.instantiate_tree(&document.main)` 解析 `subtree` 引用（见 [SubTreeRef 运行时解析](subtree-runtime.zh-CN.md)）；
- `ConfigWriter::write_document` / `write_document_file` 写出多树文档，四格式往返相等；
- 校验：主树与子树 ID 必须唯一且非空；子树条目不允许嵌套 `subtrees`（所有子树列在顶层）；
- `ConfigLoader::load` / `load_text` / `load_file`（`TreeLoader` 单树接口）遇到含 `subtrees` 的文档会返回错误并提示使用
  `load_document`，不会静默丢弃子树；
- 自由函数 `load_tree_document_file` / `write_tree_document_file` 按扩展名推断格式。

### 节点模型（`models`）

主树与 `subtrees` 条目均可带可选 `models` 数组，对应 `TreeDefinition.models`（与 XML `<TreeNodesModel>` 元数据一致）：

```json
{
  "id": "Main",
  "root": { "type": "AlwaysSuccess" },
  "models": [
    {
      "kind": "action",
      "id": "MoveTo",
      "description": "moves a robot",
      "ports": [
        { "direction": "input", "name": "target", "type": "u32", "default": "3", "description": "goal" },
        { "direction": "output", "name": "result" },
        { "direction": "inout", "name": "shared", "default": "" }
      ],
      "metadata": { "category": "nav", "icon": "move" }
    }
  ]
}
```

- `kind`：`action` / `condition` / `control` / `decorator` / `subtree`；
- `ports[].direction`：`input` / `output` / `inout`；
- `models[].description`、`ports[].type`、`ports[].description` 省略或空串等价于 `None`；`ports[].default` 区分省略与空串（`default: ""` 保留为 `Some("")`）；
- 模型 `id` 与端口 `name` 必须非空且在同一树内不重复；非法模型在加载与写出时返回 `LoaderError`；
- `metadata` 为保序字符串映射，对应 `TreeDefinition.model_metadata` 中该模型的字段（XML `<MetadataFields>` 扁平化结果）；写出时若同一模型存在重复 metadata key 返回 `LoaderError`（配置 map 无法表达重复键）；非字符串值由 serde 拒绝。
- 四格式写出往返保持模型顺序与字段；`TreeDocument` 主树与各子树各自的 `models` 分别往返。

## API

```rust
use playact2::TreeLoader;
use playact2_config::{
    ConfigFormat, ConfigLoader, ConfigWriter, TreeDocument, load_tree_file,
    load_tree_document_file, write_tree_file, write_tree_document_file,
};

let loader = ConfigLoader::new(ConfigFormat::Yaml);
let validated = ConfigLoader::new(ConfigFormat::Json).with_validator(MyValidator); // 自定义文本校验
let def = loader.load(yaml_text)?;          // 或 loader.load_text(..) / loader.load_file(path)
let json = ConfigWriter::new(ConfigFormat::Json).write(&def)?;

let document: TreeDocument = loader.load_document(document_text)?;
document.register_subtrees(&mut factory)?;
let mut tree = factory.instantiate_tree(&document.main)?;

// 按扩展名（json / yaml / yml / toml / ron）自动推断：
let def = load_tree_file("tree.toml")?;
write_tree_file(&def, "tree.ron")?;
let doc = load_tree_document_file("trees.json")?;
write_tree_document_file(&doc, "trees.yaml")?;
```

- `ConfigFormat::{Json, Yaml, Toml, Ron}` 与 `from_extension(&str)`。
- `ConfigLoader::new(format)`、`format()`、`load_text(&str)`、`load_file(path)`、`load_document(&str)`、`load_document_file(path)`，并实现 `TreeLoader<Source = str>`。
- `ConfigLoader::with_validator` 可注入 `ConfigValidator`（`validate(&self, text: &str) -> Result<(), LoaderError>`）：
  在解析前对原始配置文本调用一次，返回错误时中止加载（对 `load_text` / `load_file` / `load_document` / `load_document_file` 与 `TreeLoader::load` 均生效）。
- `ConfigWriter::new(format)`、`format()`、`write(&TreeDefinition)`、`write_file(&TreeDefinition, path)`、`write_document(&TreeDocument)`、`write_document_file(&TreeDocument, path)`。
- `TreeDocument { main, subtrees }`：`new`、`with_subtree`、`register_subtrees(&mut Factory)`。
- 自由函数 `load_tree_file` / `write_tree_file` / `load_tree_document_file` / `write_tree_document_file` 按扩展名推断格式；不支持或缺失扩展名返回 `LoaderError`。

## 校验与错误

- 顶层与节点结构均启用 `deny_unknown_fields`，未知字段报解析错误（如 JSON 的 `unknown field 'bogus'`）。
- 格式解析错误带格式名前缀：`JSON parse error: ...` / `YAML parse error: ...` / `TOML parse error: ...` / `RON parse error: ...`。
- 结构转换错误（`LoaderError`）：
  - 同时出现 `type` 与 `subtree`：`define either 'type' or 'subtree', not both`；
  - 两者都缺失/为空：`node must define 'type' or 'subtree'`；
  - `subtree` 节点带 `children`：`subtree '<id>' must not have children`。
- `ports` 的键与值都必须是字符串（自定义反序列化拒绝数字/布尔等非字符串值）。
- 写出时 `NodeDefKind::SubTreeRef` 若带子节点返回 `LoaderError`；其余字段按配置模型完整写出，四种格式往返相等（含端口顺序与空字段省略）。
- 配置中的 `subtree` 引用的 `TreeDefinition` 可通过 `Factory::register_tree_definition` 注册后在实例化时解析（展开为 `SubTree` 包装节点 + 子树根，详见 [SubTreeRef 运行时解析](subtree-runtime.zh-CN.md)）；运行时引用默认拒绝端口重映射，启用 `Factory::set_runtime_subtree_remapping(true)` 后支持 `{port}`/字面量重映射。

## 与上游差异

- BehaviorTree.CPP 官方仅支持 XML；本配置格式是 playact2 基于格式无关 IR（`TreeDefinition`/`NodeDef`）的扩展，
  不追求与任何第三方 JSON/YAML 树格式兼容。
- 端口值严格为字符串（不做 YAML/TOML 标量到字符串的隐式转换），避免跨格式歧义。

## 黑板 / 树 JSON 导出导入

- `BlackboardJsonCodec` 与 `export_blackboard_json` / `import_blackboard_json` / `export_tree_json` / `import_tree_json`：类型信封格式（每个条目 `{"__type": "...", "value": ...}`），可通过 `with_type::<T>(name)` 注册自定义转换器；导入先整体校验再写入。
- BehaviorTree.CPP 兼容辅助函数（上游普通 JSON 线格式）：`export_blackboard_json_compat` / `import_blackboard_json_compat` / `export_tree_json_compat` / `import_tree_json_compat`，对应上游 `ExportBlackboardToJSON` / `ImportBlackboardFromJSON` / `ExportTreeToJSON` / `ImportTreeFromJSON`。内置标量与同构向量输出为普通 JSON 值（无信封）；全新导入时小整数映射为 `i32`、超出范围的整数映射为 `i64`/`u64`、浮点为 `f64`、字符串/布尔原样、同构数组按首元素类型（`Vec<i32>`/`Vec<f64>`/`Vec<bool>`/`Vec<String>`）、`null` 映射为 `()`。已存在的强类型黑板条目会把 JSON 数字/数组无损归一化回原类型。空数组与自定义 `__type` 对象/数组会被拒绝（自定义类型请使用类型信封 codec）。由于 playact2 使用单一共享黑板而非上游每子树独立黑板，树 JSON 只有一个以树 ID（无树 ID 时为根节点名）为键的条目。

## 测试

`crates/playact2-config/tests/config.rs`（6 个）：四种格式加载出同一 `TreeDefinition`、端口顺序保留与 `subtree` 引用节点解析、
非法节点/未知字段/非字符串端口/格式语法错误、四格式写出往返、扩展名推断与文件读写、加载结果经 `Factory` 实例化并 tick。
`crates/playact2-config/tests/document.rs`（3 个）：多树文档加载与 `register_subtrees` + `Factory::instantiate_tree` 端到端、
重复/嵌套/空 ID 校验与单树 `TreeLoader::load` 拒绝含子树文档、四格式 `write_document` 往返与文档文件读写。
`crates/playact2-config/tests/models.rs`（3 个）：JSON 模型解析（五类 kind/三种方向/默认值/描述）、
四格式单树与多树文档模型往返、空 ID/重复模型/空端口/重复端口/未知字段与非法枚举值校验。
`crates/playact2-config/tests/model_metadata.rs`（2 个）：模型 `metadata` 解析与四格式单树/多树文档往返、
非字符串 metadata 值拒绝与写出重复 metadata key 报错。

`crates/playact2-config/tests/validator.rs`（2 个）：自定义 `ConfigValidator` 在解析前收到原始文本且加载成功；
校验失败错误在 `load_text` / `load_document` 中原样传播。
