# 配置格式加载器与写出器（JSON / YAML / TOML / RON）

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

## API

```rust
use playact2::TreeLoader;
use playact2_config::{ConfigFormat, ConfigLoader, ConfigWriter, load_tree_file, write_tree_file};

let loader = ConfigLoader::new(ConfigFormat::Yaml);
let def = loader.load(yaml_text)?;          // 或 loader.load_text(..) / loader.load_file(path)
let json = ConfigWriter::new(ConfigFormat::Json).write(&def)?;

// 按扩展名（json / yaml / yml / toml / ron）自动推断：
let def = load_tree_file("tree.toml")?;
write_tree_file(&def, "tree.ron")?;
```

- `ConfigFormat::{Json, Yaml, Toml, Ron}` 与 `from_extension(&str)`。
- `ConfigLoader::new(format)`、`format()`、`load_text(&str)`、`load_file(path)`，并实现 `TreeLoader<Source = str>`。
- `ConfigWriter::new(format)`、`format()`、`write(&TreeDefinition)`、`write_file(&TreeDefinition, path)`。
- 自由函数 `load_tree_file(path)` / `write_tree_file(def, path)` 按扩展名推断格式；不支持或缺失扩展名返回 `LoaderError`。

## 校验与错误

- 顶层与节点结构均启用 `deny_unknown_fields`，未知字段报解析错误（如 JSON 的 `unknown field 'bogus'`）。
- 格式解析错误带格式名前缀：`JSON parse error: ...` / `YAML parse error: ...` / `TOML parse error: ...` / `RON parse error: ...`。
- 结构转换错误（`LoaderError`）：
  - 同时出现 `type` 与 `subtree`：`define either 'type' or 'subtree', not both`；
  - 两者都缺失/为空：`node must define 'type' or 'subtree'`；
  - `subtree` 节点带 `children`：`subtree '<id>' must not have children`。
- `ports` 的键与值都必须是字符串（自定义反序列化拒绝数字/布尔等非字符串值）。
- 写出时 `NodeDefKind::SubTreeRef` 若带子节点返回 `LoaderError`；其余字段按配置模型完整写出，四种格式往返相等（含端口顺序与空字段省略）。
- 配置中的 `subtree` 引用的 `TreeDefinition` 可通过 `Factory::register_tree_definition` 注册后在实例化时解析（展开为 `SubTree` 包装节点 + 子树根，详见 [SubTreeRef 运行时解析](subtree-runtime.md)）；运行时引用不支持端口重映射（重映射请使用 XML 加载期展开）。

## 与上游差异

- BehaviorTree.CPP 官方仅支持 XML；本配置格式是 playact2 基于格式无关 IR（`TreeDefinition`/`NodeDef`）的扩展，
  不追求与任何第三方 JSON/YAML 树格式兼容。
- 端口值严格为字符串（不做 YAML/TOML 标量到字符串的隐式转换），避免跨格式歧义。

## 测试

`crates/playact2-config/tests/config.rs`（6 个）：四种格式加载出同一 `TreeDefinition`、端口顺序保留与 `subtree` 引用节点解析、
非法节点/未知字段/非字符串端口/格式语法错误、四格式写出往返、扩展名推断与文件读写、加载结果经 `Factory` 实例化并 tick。
