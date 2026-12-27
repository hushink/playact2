# playact2-visualizer-multi

面向 `playact2` 多棵树、多个树实例的纯浏览器实时可视化观察者。一个 loopback HTTP/WebSocket 服务提供统一页面和实例选择器，每个命名实例拥有自己的 observer 并绑定到对应树。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2-visualizer-multi.svg)](https://crates.io/crates/playact2-visualizer-multi)
[![docs.rs](https://docs.rs/playact2-visualizer-multi/badge.svg)](https://docs.rs/playact2-visualizer-multi)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2-visualizer-multi/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [单树可视化](https://github.com/hushink/playact2/blob/main/crates/playact2-visualizer/README.zh-CN.md)

## 安装

前置条件：Rust 1.95 或更新版本（edition 2024）。

```bash
cargo add playact2 playact2-visualizer-multi
```

## 快速开始

```rust
use playact2::*;
use playact2_visualizer_multi::MultiTreeVisualizer;

let visualizer = MultiTreeVisualizer::browser(0)?; // 端口 0 自动分配空闲端口
println!("open {}", visualizer.url().unwrap());

let observer_a = visualizer.observer("agent-a")?;
let observer_b = visualizer.observer("agent-b")?;

let mut tree_a = TreeBuilder::new()
    .with_observer(Box::new(observer_a))
    .build(seq().named("root-a").child(always_success().named("leaf-a")))?;
let mut tree_b = TreeBuilder::new()
    .with_observer(Box::new(observer_b))
    .build(seq().named("root-b").child(always_success().named("leaf-b")))?;

tree_a.tick_once()?;
tree_b.tick_once()?;
```

打开输出的 URL 后，在实例列表中切换 `agent-a` / `agent-b` 即可查看对应树。

## 复杂示例

在仓库根目录运行多智能体展示示例：

```bash
cargo run -p playact2-visualizer-multi --example multi_agents
# 可选：指定 tick 次数（默认 160，约 24 秒）
cargo run -p playact2-visualizer-multi --example multi_agents -- 40
```

[`examples/multi_agents.rs`](https://github.com/hushink/playact2/blob/main/crates/playact2-visualizer-multi/examples/multi_agents.rs) 在同一个页面上运行三个实例：27 节点的战术 `commander` 树，以及由同一份 20 节点巡逻定义构建、带不同相位偏移的 `scout-1` / `scout-2`。运行到一半时 `scout-2` 完成巡逻并被释放，展示运行期实例移除时其余树继续 tick。

## 能力

- **单一浏览器服务**：`MultiTreeVisualizer::browser(port)` 绑定 `127.0.0.1:port`，提供 `/`（交互式页面）与 `/ws`（WebSocket 更新）。
- **多树多实例**：每次 `observer(id)` 返回绑定单个树实例的 `MultiTreeObserver`；快照按实例 id 隔离，不同树中相同的 `NodeId` 不会冲突。
- **交互式图谱**：复用深色 SVG 图谱风格，支持拖拽平移、滚轮缩放、Fit/+/−/Reset、节点选中详情，并按实例保留平移/缩放/选中状态。
- **定向更新**：WebSocket 连接时发送当前全部实例快照，之后按实例发送 `update`；observer 被释放时发送 `removed`。
- **生命周期**：释放某个 observer 只移除对应实例；visualizer 或任一 observer 句柄存活时服务继续运行，最后一个句柄释放后服务关闭。
- **重复 id 校验**：已有存活 observer 使用同一 id 时，`observer(id)` 返回 `MultiVisualizerError::DuplicateTreeId`；旧 observer 释放后可复用该 id。

## WebSocket 消息

内置页面使用的 JSON 消息：

- 连接时发送 `{"type":"snapshot","trees":[...]}`，每个树包含 `id`、`tick`、`root`、`nodes`。
- 实例快照变化时发送 `{"type":"update","tree":{...}}`。
- 实例移除时发送 `{"type":"removed","id":"instance-id"}`。

## 说明

- 本 crate 按设计只提供 browser 后端。终端与 HTML 文件后端请使用 `playact2-visualizer`，完整监控协议请使用 `playact2-monitor`。
- 为支持多实例选择与布局，页面 CSS/JS 与 `playact2-visualizer` 独立维护。

## 相关文档与许可

用法见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)，单树可视化见 [`playact2-visualizer`](https://github.com/hushink/playact2/blob/main/crates/playact2-visualizer/README.zh-CN.md)。

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
