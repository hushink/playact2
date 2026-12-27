# playact2-runtime-xml

`playact2` 运行时树实时 XML 观察者：把静态结构（注册名、原始端口值、层级）与运行态节点状态映射成 XML 节点，并可基于捕获的元数据构建可加载的 `TreeDefinition` XML。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2-runtime-xml.svg)](https://crates.io/crates/playact2-runtime-xml)
[![docs.rs](https://docs.rs/playact2-runtime-xml/badge.svg)](https://docs.rs/playact2-runtime-xml)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2-runtime-xml/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [XML crate](https://github.com/hushink/playact2/blob/main/crates/playact2-xml/README.zh-CN.md)

## 安装

前置条件：Rust 1.95 或更新版本（edition 2024）。

```bash
cargo add playact2 playact2-runtime-xml
```

## 快速开始

```rust
use std::time::Duration;

use playact2::*;
use playact2_runtime_xml::RuntimeXmlObserver;

let clock = ManualClock::new();
let observer = RuntimeXmlObserver::new();
let handle = observer.clone(); // 与 GUI/监控线程共享实时状态

let mut tree = TreeBuilder::new()
    .named("Main")
    .with_clock(Box::new(clock.clone()))
    .with_observer(Box::new(observer))
    .build(seq().named("root").child(sleep(50).named("wait")))?;

tree.tick_once()?;
println!("{}", handle.render_xml().unwrap());
// <root PLAYACT_format="1" main_tree_to_execute="Main" tick_seq="1" root_state="running">
//   <BehaviorTree ID="Main">
//     <Sequence name="root" _id="0" _state="running">
//       <Sleep name="wait" msec="50" _id="1" _state="running"/>
//     </Sequence>
//   </BehaviorTree>
// </root>

let definition_xml = handle.render_definition_xml()?; // 可被 playact2-xml 加载
```

观察者在建树、运行时添加观察者以及调用 `Tree::broadcast_tree_snapshot` 时收到 `Observer::on_tree_structure(&TreeMetadataSnapshot)`；运行态来自 `on_tree_snapshot` 与事件（`NodeStateChanged`、`TickStarted/Finished`）。

## 能力概览

- **实时运行态 XML（`render_xml`）**：使用真实节点注册标签（`Sequence`、`Sleep` 等）；无注册名时回退到节点类别标签（`Control`、`Decorator`、`Action`、`Condition`）。节点属性包含 `name`、端口值、`_id`（`NodeId`）与 `_state`（`idle`/`running`/`success`/`failure`/`skipped`）；存在树 ID 时 `<root>` 携带 `tick_seq`、`root_state` 与 `main_tree_to_execute`。属性值均做 XML 转义。
- **可加载定义导出（`tree_definition`、`render_definition_xml`）**：从捕获的结构元数据重建 `TreeDefinition`，并通过 `playact2-xml` 序列化为标准 `<root PLAYACT_format="1">` XML（含 `<SubTree>` 提取）。要求非空树 ID 与每个节点的注册名，否则返回 `RuntimeXmlError::{NotReady, MissingTreeId, MissingRegistrationName, InvalidStructure, Serialization}`。
- **廉价共享句柄**：`RuntimeXmlObserver` 实现 `Clone`，克隆共享同一个 `Arc<Mutex<...>>` 状态，GUI/监控线程可在 tick 线程驱动被装箱观察者的同时读取 `render_xml()`/`render_definition_xml()`。
- **核心不引入 XML 依赖**：XML 渲染/导出逻辑位于本 crate；`playact2` 仅新增 `TreeMetadataSnapshot` / `Observer::on_tree_structure` 扩展点。

说明：

- 实时 XML 是展示/监控视图：运行态属性 `_state`/`_id` 与根节点 `tick_seq`/`root_state` 不能被 `XmlLoader` 接受；可加载定义请用 `render_definition_xml()`。
- 定义 XML 不包含 `<TreeNodesModel>` 模型；需要模型段时配合 `XmlWriter`/`Factory` 使用。
- 未命名树仍可渲染实时 XML（无 `BehaviorTree ID` / `main_tree_to_execute`），但定义导出需要 `TreeBuilder::named`（或 `Factory::instantiate_tree`）。

## 相关文档与许可

参见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)第 5.2/9 节与 [XML 设计文档](https://github.com/hushink/playact2/blob/main/docs/design/xml-loader.zh-CN.md)。

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
