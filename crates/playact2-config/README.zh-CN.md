# playact2-config

为 `playact2` 提供 JSON、YAML、TOML 与 RON 格式的行为树定义加载器和写出器，以及黑板/运行期树的 JSON 导出导入。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2-config.svg)](https://crates.io/crates/playact2-config)
[![docs.rs](https://docs.rs/playact2-config/badge.svg)](https://docs.rs/playact2-config)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2-config/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [配置格式设计文档](https://github.com/hushink/playact2/blob/main/docs/design/config-loaders.zh-CN.md)

## 安装与快速开始

前置条件：Rust 1.95 或更新版本（edition 2024）。

从 crates.io 引入：

```bash
cargo add playact2 playact2-config
```

需要 JSON Schema 导出时启用可选 `schema` 特性：

```bash
cargo add playact2-config --features schema
```

加载 JSON 多树文档、注册子树、实例化并 tick，再写出为 YAML：

```rust
use playact2::{Factory, Key, NodeState};
use playact2_config::{ConfigFormat, ConfigLoader, ConfigWriter};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let json = r#"{
      "id": "Main",
      "root": {
        "type": "Sequence",
        "children": [
          { "subtree": "Init", "name": "init" },
          { "type": "AlwaysSuccess" }
        ]
      },
      "subtrees": [
        {
          "id": "Init",
          "root": {
            "type": "SetBlackboard",
            "ports": { "value": "7", "output_key": "count" }
          }
        }
      ]
    }"#;

    let loader = ConfigLoader::new(ConfigFormat::Json);
    let document = loader.load_document(json)?;

    let mut factory = Factory::new();
    factory.register_builtins()?;
    document.register_subtrees(&mut factory)?;
    let mut tree = factory.instantiate_tree(&document.main)?;
    assert_eq!(tree.tick_once()?, NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("count"))?,
        Some("7".to_string())
    );

    let yaml = ConfigWriter::new(ConfigFormat::Yaml).write_document(&document)?;
    assert!(yaml.contains("Main"));
    Ok(())
}
```

在仓库根目录运行示例：

```bash
cargo run -p playact2-config --example load_config
```

## 能力概览

- `ConfigLoader` 实现 `TreeLoader`，支持 `ConfigFormat::{Json, Yaml, Toml, Ron}`；`ConfigFormat::from_extension` 可按扩展名推断格式。
- 支持端口顺序保留、`subtree` 引用节点、多树文档 `TreeDocument`（`subtrees` 列表与 `register_subtrees`）。
- `models` 与 `metadata`（`TreeNodesModel` 等价信息）可在加载与写出之间往返。
- `ConfigWriter` 支持跨格式写出文档；`ConfigValidator` 提供可插拔的文本校验入口。
- `ConfigLoader::with_name_validation()` / `ConfigWriter::with_name_validation()` 启用上游名称校验。
- 黑板/树 JSON 导出导入：`BlackboardJsonCodec`（内置标量与 `Vec<T>`，可通过 `with_type::<T>(name)` 注册自定义类型及向量）与便捷函数 `export_blackboard_json` / `import_blackboard_json` / `export_tree_json` / `import_tree_json`；条目使用 `{"__type": "...", "value": ...}` 类型信封以精确往返，导入先整体校验再写入；树导入通过 `BlackboardMut` 守卫写入，每个条目发出一次 `BlackboardChanged` 观察者事件（独立 `Blackboard` 导入则通知条目订阅者）。另提供上游 BehaviorTree.CPP 线格式辅助函数 `export_blackboard_json_compat` / `import_blackboard_json_compat` / `export_tree_json_compat` / `import_tree_json_compat`（普通 JSON 标量/向量；已存在的强类型条目会把数字/数组归一化回原类型；由于单一共享黑板，树 JSON 只有一个以树 ID 为键的条目）。
- 启用 `schema` feature 可导出 JSON Schema：`tree_config_schema()` / `blackboard_json_schema()` 返回 Draft 2020-12 JSON Schema 值；`write_tree_config_schema(path)` / `write_blackboard_json_schema(path)` 写出格式化 JSON 文件，供编辑器补全与 CI 校验使用。

## 相关文档与许可

使用方式见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)第 10 节，在战斗/子树等综合案例中的组合使用见第 11、15、16 节。

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
