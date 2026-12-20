# BT.CPP v4 兼容 XML 加载器与写出器（playact2-xml）

[English](xml-loader.md) | 简体中文

> 独立可选 crate：`crates/playact2-xml`，依赖 `roxmltree`；核心库保持零第三方依赖。
> 目标：读取/写出 BehaviorTree.CPP v4 格式 XML ↔ 格式无关的 `TreeDefinition` ↔
> `Factory::instantiate_tree` 按已注册节点 manifest 做严格端口校验并实例化 `Tree`。

## 1. API

```rust
use playact2::TreeLoader;
use playact2_xml::{XmlLoader, XmlWriter, write_nodes_model_xml, write_xml};

let loader = XmlLoader::new();
let def = loader.load(xml_text)?;               // 文本（include 需基准目录）
let custom = XmlLoader::new().with_include_resolver(MyResolver); // 自定义 <include> 解析
let validated = XmlLoader::new().with_validator(MyValidator); // 自定义文档校验（根与每个 include 解析前调用）
let strict = XmlLoader::new().with_strict_subtree_ports(); // 模型必填端口缺失报错（默认关闭）
let def = XmlLoader::with_base_dir(dir).load(xml_text)?;
let def = loader.load_file("path/to/tree.xml")?; // 文件（include 相对各自文件所在目录解析）
let doc = loader.load_document(xml_text)?;       // 多树文档：main + 其余 BehaviorTree 定义（子树展开）
let doc = loader.load_document_file("path/to/tree.xml")?; // 从文件加载多树文档
// TreeDocument { main, subtrees } 由 playact2 核心提供，playact2_config 亦 re-export；doc.register_subtrees(&mut factory)
let models = loader.load_models(xml_text)?;      // 仅提取 TreeNodesModel（支持完整树文档或无树模型文档）
let models = loader.load_models_file("models.xml")?; // 从文件加载模型（include 相对文件目录解析）

let xml = XmlWriter::new().write(&def)?;          // 写回 BT.CPP v4 XML 文本
let xml = write_xml(&def)?;                       // 便捷函数
XmlWriter::new().write_file(&def, "out.xml")?;    // 写文件
let models_xml = XmlWriter::new().write_node_models(&models)?; // 写模型文档
let models_xml = write_nodes_model_xml(&factory)?;             // 由 Factory 已注册清单生成

let factory = /* 已注册节点（register_builtins / register_ports 等） */;
let tree = factory.instantiate_tree(&def)?;
```

`XmlLoader` 实现 `TreeLoader<Source = str>`。

自定义 include 解析通过实现 `IncludeResolver` 提供：

```rust
use playact2::LoaderError;
use playact2_xml::{IncludeResolver, ResolvedInclude, XmlLoader};

struct MyResolver;
impl IncludeResolver for MyResolver {
    fn resolve(&self, path: &str, base_dir: Option<&std::path::Path>) -> Result<ResolvedInclude, LoaderError> {
        Ok(ResolvedInclude {
            canonical_id: format!("mem://{path}"),
            xml: String::new(),                       // 被包含文档文本
            base_dir: base_dir.map(std::path::Path::to_path_buf),
        })
    }
}
```

## 2. 支持的 XML 特性

- XML 命名空间：支持默认命名空间与带前缀的元素/属性（按 local name 匹配 `PLAYACT_format`、`ID`、端口等）；
  `xmlns`/`xmlns:*` 声明不会泄漏为端口或元数据。提供 `verify_xml` 根格式（`PLAYACT_format="1"`）/结构/名称/端口校验（错误带 1 起始的 `Error at line N:` 行号，与上游 `VerifyXML` 一致）与 `write_tree_xsd` / `write_tree_schematron` 生成器（XSD 含 `include/@ros_pkg`、上游 `BehaviorTree` 形状、模型/端口 `description` 属性与 `MetadataFields`），也可通过 `XmlValidator` 接入外部校验。
- `<root PLAYACT_format="1" main_tree_to_execute="...">`：
  - `PLAYACT_format` 必须为 `"1"`，否则报错；
  - `main_tree_to_execute` 缺省时，若只定义了一个 `<BehaviorTree>` 则取它，否则报错；
  - main 树 ID 不存在时报错。
- `<BehaviorTree ID="...">`：必须含 ID 与恰好一个根节点元素；重复 ID 报错（被循环/重复 include 跳过的文件不会触发重复）。
- 普通节点：元素标签名 → `NodeDefKind::Node.registration_name`；属性 → 端口（`name` 属性作为实例名，不进入 ports）；子元素 → `children`。
- 显式节点语法：`<Action ID="...">`、`<Condition ID="...">`、`<Control ID="...">`、`<Decorator ID="...">` 以 `ID` 属性作为注册名（必须非空，且不作为端口），与上游显式写法兼容；`<SubTree ID="...">` 保持原有语义。
- 可选名称校验：`XmlLoader::with_name_validation()` 启用上游名称规则（模型/树/子树 ID、端口名、实例名；允许 Unicode，拒绝禁止字符、`Root`/`root`、保留端口属性与非法控制字符），默认保持宽松以兼容旧行为。
- 子树脚本裸键重写：展开 `<SubTree>` 时，节点脚本端口（`Script`/`ScriptCondition` 的 `code`、`Precondition` 的 `if`）与条件属性中的裸标识符按 `{port}` 指针重映射改写（字面量重映射不重写，字符串/注释/成员访问/函数调用/关键字不改写）。
- 内置校验与 Schema 生成：`verify_xml(xml, &factory)` 检查根/行为树结构、节点注册、节点类型子节点数（含 `TryCatch`/`Finally`/`ReactiveSequence` 异步子节点限制）、端口存在性、模型段与名称；`write_tree_xsd(&factory, generic)`、`write_tree_schematron(&factory)` 输出 XSD/Schematron 文本。
- 上游元数据属性 `_description`、`_fullpath`、`_uid` 在节点与 `<SubTree>` 上被接受并忽略（不进入 `ports`、不保存/写出）；`<BehaviorTree _description="...">` 同样忽略。
- 条件属性（`_failureIf` 等）默认仍报错，需 `with_script_conditions()` 启用；其它未知 `_` 属性（如 `_bogus`）仍报错。
- `<TreeNodesModel>`：解析为 `TreeDefinition.models: Vec<NodeModel>`（Groot2 元数据），支持
  `Action` / `Condition` / `Control` / `Decorator` / `SubTree` 模型及
  `input_port` / `output_port` / `inout_port` 声明：
  - 模型 `ID` 与端口 `name` 必须非空；模型 `ID` 重复（含 include 合并后）或同模型内端口名重复报错；
  - 模型 `description` 支持属性或 `<description>` 子元素（两者同时出现报错）；端口描述支持
    `description` 属性或元素文本（两者同时出现报错）；
  - 端口 `type` / `default` 原样保存；
  - `<MetadataFields>` 中的 `<Metadata attr="value" .../>` 属性按出现顺序扁平保存为
    `TreeDefinition.model_metadata: Vec<ModelMetadata { model_id, fields: Vec<(String, String)> }>`（每个模型最多一条记录，空字段不记录）；未知 `<MetadataFields>` 子元素或 `<Metadata>` 带子元素报错；
  - 写出时按模型 ID 查找 `model_metadata`，在模型末尾输出 `<MetadataFields>`（每个字段一个 `<Metadata key="value" />`，字段名为合法 XML 名称，值转义）；
  - 同一文档内只允许一个 `<TreeNodesModel>`，多个 `<include>` 文件中的模型合并；
  - 模型默认端口重映射：展开非 `_autoremap` 的 `<SubTree>` 时，模型端口中未显式重映射且有 `default` 的端口按默认值参与重映射；显式属性优先；`default=""` 视为已声明默认值（替换为空字符串）；`inout_port` 同输入端处理；默认值中的 `{name}` 会与上层重映射复合；
  - `_autoremap="true"`（或非 `false`/`0`）保持恒等映射并跳过模型默认端口；`_autoremap="false"`/`0` 照常应用默认值；
  - 默认加载（宽松）不检查无 `default` 端口是否重映射，未重映射的 `{port}` 保持原样；调用 `XmlLoader::with_strict_subtree_ports()` 后，非 `_autoremap` 子树中缺少 `default` 且未显式重映射的模型端口（input/output/inout）报错（错误信息包含子树 ID 与端口名）；`default=""` 与 `_autoremap="true"` 不报错。
- 与上游官方示例交叉验证相关的 opt-in 选项（默认保持严格报错行为）：
  - `XmlLoader::with_anonymous_trees()`：`<BehaviorTree>` 省略 `ID` 时自动命名 `BehaviorTree_0`、`BehaviorTree_1`…；
  - `XmlLoader::with_main_tree(id)`：XML 未设置 `main_tree_to_execute` 时指定默认主树；
  - `XmlLoader::with_runtime_subtrees()`：当前文档未定义的 `<SubTree>` 保留为 `NodeDefKind::SubTreeRef`，由 `Factory::register_tree_definition` 在实例化期解析。
  详见 [upstream-examples-cross-validation.md](upstream-examples-cross-validation.zh-CN.md)。
- `<include path="..."/>`：
  - 默认解析相对**包含它的文件所在目录**；
  - 用规范化路径去重，支持循环/自包含与重复 include（静默跳过已访问文件）；
  - 文本加载（`TreeLoader::load`）需要 `XmlLoader::with_base_dir` 或 `load_file`，否则报错；
  - `XmlLoader::with_include_resolver` 可替换为自定义 `IncludeResolver`（虚拟路径/远程加载等）：解析器返回
    `canonical_id`（去重键）、`xml` 与嵌套 include 的 `base_dir`；其错误原样传播，且同样适用于 `load_models`。
- `<SubTree ID="..." .../>`：
  - 引用同文档/include 中的 `<BehaviorTree ID="...">`；
  - 其他属性为端口重映射：`port="{name}"` 在子树内替换 `{port}` 指针；`port="literal"` 替换为字面量；嵌套子树的重映射会被外层重映射复合；上游根/全局指针 `{@key}` 在共享黑板上解析为普通键 `key`（脚本与 `Blackboard` API 中的 `@key` 同理）；
  - `_autoremap` 在 playact2 共享黑板模型下保持恒等映射，并跳过模型默认端口重映射；
  - 展开结果为一个 `SubTree` 节点（`NodeDefKind::Node { registration_name: "SubTree" }`，端口 `ID=<tree_id>`，实例名取 `name` 属性，缺省为被引用树 ID），其唯一子节点为展开后的子树根——保留子树边界以便路径/快照/监控可见；
  - 未定义子树 ID → 报错；递归子树引用（A → B → A）→ 报错。

## 3. 写出规则（`XmlWriter`）

- 生成 `<root PLAYACT_format="1" main_tree_to_execute="<def.id>">`，包含主树 `<BehaviorTree ID="<def.id>">`；`XmlWriter::with_default_namespace(uri)` 可在 `<root>` 上写出 `xmlns="<uri>"`（元素自身仍按 local name 输出，`write_node_models` 同样适用）；`with_playact_version(version)` 写出 `PLAYACT_version`，`with_sorted_ports()` 按名称排序 `TreeNodesModel` 端口，`with_name_validation()` 启用上游名称校验；`Factory::add_metadata_to_manifest` 附加的模型元数据由 `write_nodes_model_xml` 输出为 `<MetadataFields>`；`write_tree_xml(&tree, &factory, add_metadata, add_builtin_models)` 将运行期树（需由 `Factory::instantiate_tree` 构建）写出为 XML，`add_metadata` 增加 `_uid`/`_fullpath`，`add_builtin_models` 控制是否在模型中包含内置节点。
- 普通节点写为 `<RegistrationName name="实例名" port="value" ...>`（`name` 仅在 `instance_name` 存在时写出；无子节点用自闭合标签）。
- 展开后的 `SubTree` 边界节点（`registration_name == "SubTree"`，端口 `ID`，恰一个子节点）会被**提取**为独立
  `<BehaviorTree ID="...">` 定义，原位置写为 `<SubTree ID="..." name="..." />`：
  - 相同的子树内容复用同一个树 ID（去重）；
  - 同一 `ID` 对应不同子树内容时自动改名为 `<ID>_1`、`<ID>_2`…（并避开主树 ID）；
  - 嵌套子树同样递归提取；
  - 因此加载 → 写出 → 再加载在常见情形下一次往返结构完全相等；同 ID 不同重映射的子树往返后引用 ID 可能被重命名，但语义等价。
- 属性值与 ID 会做 XML 转义（`& < > " '`）；元素名/端口名必须是合法 XML 名称（`[A-Za-z_][A-Za-z0-9_.-]*`），否则返回 `LoaderError`。
- 若 `models` 非空，在所有 `<BehaviorTree>` 之后写出 `<TreeNodesModel>`：模型标签为
  `Action`/`Condition`/`Control`/`Decorator`/`SubTree`，端口描述写为元素文本，模型描述写为 `<description>` 子元素；空描述/空 `type` 省略，`default=""` 保留。
- `XmlWriter::write_node_models(models)` 生成仅含 `<TreeNodesModel>` 的 `<root PLAYACT_format="1">` 文档（空列表省略 `TreeNodesModel`）；
  `write_nodes_model_xml(&factory)` 等价于用 `factory.node_models()` 调用它：
  - 包含 Factory 中**所有**已注册节点（含内置节点），按注册名排序，端口按 manifest 声明顺序；
  - 端口 `type` 为 Rust 的 `std::any::type_name::<T>()` 文本（如 `f64`、`alloc::string::String`）；
  - 仅映射 manifest 的 `name`/`kind`/`description`/端口 direction/default/description；不表达 `required` 标志，也不包含子树定义模型。
- `XmlLoader::load_models(xml)` 复用树加载的根/格式/include 校验与模型校验，但不要求定义 `BehaviorTree`。
- 未展开的 `SubTreeRef` 节点、缺 `ID` 端口或子节点数不为 1 的 `SubTree` 包装节点返回 `LoaderError`。
- 输出不包含 XML 声明与注释。
- 写出校验：属性/文本中的 `& < > " '` 以及 `\t`/`\n`/`\r` 会转义为实体/数字字符引用以保持往返一致；
  XML 1.0 非法字符（如 NUL）报错；保留端口名（`name`、`xmlns`、未知 `_` 前缀）与空/重复模型 ID 报错；
  树嵌套深度上限 256。
- 加载安全上限：`<include>` 默认文件解析被限制在初始基准目录内（不允许 `..`/绝对路径逃逸）；
  包含深度上限 64、包含文件数上限 1024、单个包含文件大小上限 16 MiB；忽略 `xml:*` 命名空间属性，
  重复本地属性名报错；XML 节点深度上限 256；子树展开深度上限 256，其中每层 `SubTree` 按两层嵌套计入
  （与上游 4.11.2 一致；运行期 `SubTreeRef` 展开同样按两层计数）、展开节点总数上限 100000；
  `roxmltree` 禁止 DTD 并限制节点数上限 1000000。

## 4. 明确不支持（v1）

- 前置/后置条件脚本属性（`_failureIf`/`_successIf`/`_skipIf`/`_while`/`_onlyIf`/`_onStart`/`_onHalted`/`_onFailure`/`_onSuccess`/`_post`）：默认加载返回 `LoaderError`（向后兼容）；
  调用 `XmlLoader::with_script_conditions()` 后已知条件属性被接受并按规范顺序存入节点 `ports`（配合 `Factory::set_condition_compiler` 编译），未知 `_` 属性仍报错，详见 [前后置条件](conditions.zh-CN.md)。
  已知元数据属性 `_description` / `_fullpath` / `_uid` 始终被接受但忽略（不保留）。
- 内置远程加载器（可自行实现 `IncludeResolver` 接入）未实现；内置结构校验与 XSD/Schematron 生成已提供（`verify_xml` / `write_tree_xsd` / `write_tree_schematron`），也可通过 `XmlLoader::with_validator` 注入 `XmlValidator`（`validate(&self, xml: &str) -> Result<(), LoaderError>`），在解析前对根文档与每个被包含文档调用，返回错误时中止加载（对 `load` / `load_file` / `load_models` / `load_models_file` 均生效）。
- `TreeNodesModel` 应用 `SubTree` 模型默认端口重映射；必填端口（无 `default`）缺失校验默认关闭（共享黑板下未重映射端口直接指向同名键），可通过 `XmlLoader::with_strict_subtree_ports()` 显式启用。
- 配置加载器（`playact2-config`）通过可选的 `models` 字段同样承载 `TreeDefinition.models` 与 `model_metadata`（模型条目上的 `metadata` 映射，字段名与枚举大小写见 `config-loaders.md`）；重复 metadata key 无法在配置 map 中表达（写出报错）。
- 端口值类型检查交给 `Factory::instantiate_tree`：按已注册节点 manifest 校验端口名/必填/文本转换器（自定义类型需实现 `PortValue`，否则只能用 `{key}` 指针）。

## 5. 与上游差异说明

| 项 | BehaviorTree.CPP 4.11.2 | playact2 XML 加载器 |
|---|---|---|
| 子树黑板块 | 每棵子树独立黑板 + 端口重映射/`_autoremap` | 单一共享黑板；重映射在加载期展开为端口指针替换；`_autoremap` 视为恒等 |
| 根/全局 `@` 键 | `@key` 解析到根黑板 | 单一共享黑板即根，故 `{@key}` 指针、脚本 `@key` 与 `Blackboard` API 键（`Key::new("@key")`、`unset`、`copy_entry`、订阅）都解析为 `key` |
| `_autoremap` 与模型默认端口 | 未显式重映射且有字面量默认值的模型输入端口，在创建时父黑板无同名条目则应用默认值 | `_autoremap="true"` 保持恒等映射并完全跳过模型默认端口（加载期确定性行为） |
| 子树嵌套深度 | 每层 `SubTree` 按两层计入 256 上限 | 展开与运行期 `SubTreeRef` 同样每层加 2；XML 节点深度与子树链深度分别以 256 为上限 |
| 节点实例名 | 未显式命名时自动生成 | 取 `name` 属性；缺省交由 `Factory` 用注册名（子树缺省用树 ID） |
| 前后置条件 | 字符串脚本属性 | 默认拒绝；opt-in 加载为保留属性并由 `ScriptConditionCompiler` 编译为 Guard/Hook |
| 校验 / XSD | `VerifyXML` 报 `Error at line N`；XSD 允许 `include/@ros_pkg`、要求 `BehaviorTree/@ID` 与单个根节点 | `verify_xml` 带行号并额外校验端口存在性/名称；XSD 对齐 `ros_pkg` 与 `BehaviorTree` 形状，同时在 `treeNodesModelNodeGroup` 保留 `SubTree`（模型化子树所需） |
| 根格式/版本属性 | 上游 `BTCPP` 属性前缀 | `PLAYACT_` 前缀（`PLAYACT_format`、`PLAYACT_version`） |
| XML 写出布局 | 总写 `name`、`<TreeNodesModel>`（含空模型）与 `<BehaviorTree _fullpath>`；版本属性为库 major.minor | 仅在设置时写 `name`、省略空 `<TreeNodesModel>`、不写 `<BehaviorTree _fullpath>`；`write_tree_xml` 的 `PLAYACT_version` 写 playact2 crate 版本 |
| 校验时机 | 运行时 getInput/XML 校验 | 加载期结构错误 + 实例化期 manifest 端口校验 |

## 6. 测试覆盖

`crates/playact2-xml/tests/xml_loader.rs`（9 个测试）：
- 基础文档解析、实例名与端口提取、单树默认 main；
- XML → `Factory::instantiate_tree` 端到端运行（含宏节点 `MoveTo` 与黑板输入输出）；
- 子树展开的重映射（指针替换、字面量、嵌套复合）与 `SubTree` 边界保留、端到端运行；
- include 相对路径解析、`with_base_dir`、自包含循环；
- 未定义/递归子树错误；
- 各类非法文档（XML 语法、格式版本、未知根元素、缺 ID、空树、多树缺 main、未知 main、保留 `_` 属性、多根节点）；
- 无基准目录时的 include 报错。

`crates/playact2-xml/tests/xml_writer.rs`（7 个测试）：
- 简单树往返相等；子树提取/往返相等；嵌套子树往返相等；
- 相同子树去重、同 ID 不同内容自动改名（含端到端运行验证语义）；
- 属性转义往返；非法 `SubTree` 包装/未展开引用/非法名称报错；
- 写文件后通过 `load_file` 读回。

`crates/playact2-xml/tests/xml_models.rs`（4 个测试）：
- 五类模型、三种端口方向、属性/文本描述与 `MetadataFields` 忽略解析；
- 非法模型/端口/重复 ID/重复端口/冲突描述/未知元素/多 `TreeNodesModel` 报错；
- 模型写出与往返相等（含描述文本与属性转义、从零构造模型）；
- 子树模型在子树提取往返后保持不变。

`crates/playact2-xml/tests/xml_subtree_defaults.rs`（3 个测试）：
- 模型默认端口填充缺失重映射、显式重映射优先、`default=""` 与 `inout_port` 默认值；
- `_autoremap="true"` 跳过默认值保持恒等映射、`_autoremap="false"` 应用默认值且包装节点不泄漏 `_autoremap`；
- 空 `default=""` 在模型解析与写出往返中保留。

`crates/playact2-xml/tests/xml_nodes_model.rs`（3 个测试）：
- `Factory::node_models()` 从自定义/内置节点 manifest 生成模型（排序、四类 kind 映射、type/default/description）；
- `write_nodes_model_xml` 与 `XmlWriter::write_node_models` 输出转义正确并经 `XmlLoader::load_models` 往返相等；
- `load_models` 支持完整树文档、拒绝非法根/格式/多 `TreeNodesModel`/未知元素。

`crates/playact2-xml/tests/xml_models_file.rs`（1 个测试）：`load_models_file` 读取模型文档并解析相对 include，缺失文件返回 `LoaderError`。

`crates/playact2-xml/tests/xml_strict_model.rs`（3 个测试）：
- 默认宽松加载不要求模型端口重映射；
- 严格模式下缺失必填 input/output/inout 端口报错（含子树 ID 与端口名）；
- 严格模式接受显式重映射、非空/空默认值以及 `_autoremap="true"`。

`crates/playact2-xml/tests/xml_reserved_attrs.rs`（2 个测试）：
- `_description`/`_fullpath`/`_uid` 在节点与子树/BehaviorTree 上被接受且不进入端口（含实例化运行）；
- 条件属性默认仍报错、启用后仅保留条件属性并忽略 `_description`。

`crates/playact2-xml/tests/xml_model_metadata.rs`（3 个测试）：
- `MetadataFields` 解析为按模型归属的扁平字段并保留 `models` 原值；
- `MetadataFields` 写出往返、值转义与非法字段名报错；
- 未知 `MetadataFields` 子元素与带子元素的 `Metadata` 报错。

`crates/playact2-xml/tests/xml_include_resolver.rs`（3 个测试）：
- 自定义 `IncludeResolver` 解析嵌套 include（传入 `base_dir`）并按 `canonical_id` 跳过循环包含；
- 解析器错误原样传播；
- `load_models` 同样通过自定义解析器合并被包含文档的模型。

`crates/playact2-xml/tests/xml_namespaces.rs`（2 个测试）：
- 默认命名空间文档加载、模型解析与实例化运行；
- 带前缀元素/属性（`PLAYACT_format`/`ID`/`name`/模型与端口属性）加载，且命名空间声明不进入端口。

`crates/playact2-xml/tests/xml_validator.rs`（2 个测试）：
- 自定义 `XmlValidator` 对根文档与每个被包含文档各调用一次（解析前）；
- 被包含文档校验失败时错误中止加载，`load_models` 同样经过校验。

`crates/playact2-xml/tests/xml_document.rs`（2 个测试）：
- `load_document` 返回主树与其余 `BehaviorTree` 定义（子树展开、模型/元数据附带，可 `register_subtrees` 注册）；
- `load_document_file` 解析相对 `<include>` 并包含被包含文件中的子树定义。

`crates/playact2-xml/tests/xml_writer_namespaces.rs`（2 个测试）：
- `XmlWriter::with_default_namespace` 写出 `xmlns` 并可被 `XmlLoader` 读回；
- `write_node_models` 同样写出默认命名空间声明。
