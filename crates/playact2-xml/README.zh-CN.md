# playact2-xml

BT.CPP v4 兼容的 XML 加载器与写出器，用于读取、校验和生成 `playact2` 行为树定义。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2-xml.svg)](https://crates.io/crates/playact2-xml)
[![docs.rs](https://docs.rs/playact2-xml/badge.svg)](https://docs.rs/playact2-xml)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2-xml/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [XML 设计文档](https://github.com/hushink/playact2/blob/main/docs/design/xml-loader.zh-CN.md) · [上游示例交叉验证](https://github.com/hushink/playact2/blob/main/docs/design/upstream-examples-cross-validation.zh-CN.md)

## 安装与快速开始

前置条件：Rust 1.95 或更新版本（edition 2024）。

从 crates.io 引入：

```bash
cargo add playact2 playact2-xml
```

加载多树 XML、注册子树、实例化并 tick，然后带默认命名空间写出：

```rust
use playact2::{Factory, Key, NodeState};
use playact2_xml::{XmlLoader, XmlWriter};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence>
      <SubTree ID="Init"/>
      <AlwaysSuccess/>
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="Init">
    <SetBlackboard value="42" output_key="answer"/>
  </BehaviorTree>
</root>"#;

    let document = XmlLoader::new().load_document(xml)?;
    let mut factory = Factory::new();
    factory.register_builtins()?;
    document.register_subtrees(&mut factory)?;

    let mut tree = factory.instantiate_tree(&document.main)?;
    assert_eq!(tree.tick_once()?, NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("answer"))?,
        Some("42".to_string())
    );

    let written = XmlWriter::new()
        .with_default_namespace("urn:playact2:example")
        .write(&document.main)?;
    assert!(written.contains("urn:playact2:example"));
    Ok(())
}
```

在仓库根目录运行示例：

```bash
cargo run -p playact2-xml --example load_tree
cargo run -p playact2-xml --example subtree_usage
cargo run -p playact2-xml --example nested_subtree_usage
```

## 能力概览

- **`XmlLoader`**：读取 `PLAYACT_format="1"` XML，支持默认与带前缀的命名空间、`<include>` 与自定义 `IncludeResolver`、显式节点语法（`<Action ID="...">` 等）、`@key` 根/全局黑板指针（`{@key}` 在共享黑板上解析为 `key`）、可插拔文档校验 `XmlValidator`、`with_name_validation()` 上游名称校验、忽略 `_description`/`_fullpath`/`_uid` 等元数据属性。
- **子树**：`<SubTree>` 端口重映射、嵌套子树递归展开与复合重映射、循环引用检测、严格必填端口校验与子树默认端口重映射、子树内脚本裸键按 `{port}` 指针重写；每层 `SubTree` 按两层计入 256 嵌套深度上限（与上游 4.11.2 一致）。
- **模型与元数据**：解析 `<TreeNodesModel>` 的节点、端口与 `MetadataFields`；提供 `load_models`/`load_models_file`、多树文档 `load_document`/`load_document_file`。
- **上游兼容 opt-in**：`with_anonymous_trees()`（无 ID 行为树自动命名）、`with_main_tree(id)`、`with_runtime_subtrees()`（未定义子树保留为运行期 `SubTreeRef`）。默认行为保持严格。
- **脚本条件 opt-in**：`with_script_conditions()` 配合 `playact2-script` 的 `ScriptConditionCompiler`，把 `_failureIf`/`_successIf`/`_skipIf`/`_while`/`_onlyIf`/`_onStart`/`_onSuccess`/`_onFailure`/`_onHalted`/`_post` 编译为 Guard/Hook。
- **校验与 Schema**：`verify_xml(xml, &factory)` 校验树结构/节点/端口/名称并输出 `Error at line N:` 行号错误；`write_tree_xsd(&factory, generic)`（对齐上游 `include/@ros_pkg` 与 `BehaviorTree` 形状）与 `write_tree_schematron(&factory)` 生成 XSD/Schematron。
- **`XmlWriter`**：`write_xml`、`XmlWriter`、`write_nodes_model_xml` 与 `write_tree_xml(&tree, &factory, add_metadata, add_builtin_models)`；支持子树边界提取/去重/改名、`TreeNodesModel` 与 `MetadataFields` 写出、可选默认 `xmlns`、`PLAYACT_version`、端口排序、名称校验与 `_uid`/`_fullpath` 元数据。

## 相关文档与许可

使用方式见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)第 9、11 节；与上游 v4.11.2 官方示例的行为差异见[交叉验证报告](https://github.com/hushink/playact2/blob/main/docs/design/upstream-examples-cross-validation.zh-CN.md)。

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
