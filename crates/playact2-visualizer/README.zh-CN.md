# playact2-visualizer

`playact2` 的实时树可视化观察者，提供终端、交互式 HTML 文件与浏览器（基于 `tungstenite` 的 WebSocket）三种后端（由 cargo feature 控制）。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2-visualizer.svg)](https://crates.io/crates/playact2-visualizer)
[![docs.rs](https://docs.rs/playact2-visualizer/badge.svg)](https://docs.rs/playact2-visualizer)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2-visualizer/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)

## 安装

前置条件：Rust 1.95 或更新版本（edition 2024）。

引入 crate 并启用一种后端 feature：

```bash
cargo add playact2
cargo add playact2-visualizer --features browser
```

按需把 `browser` 换成 `terminal` 或 `file`。

## Feature 开关

所有后端均按需开启（`default = []`）：

| Feature | 后端 | 构造方式 |
|---|---|---|
| `terminal` | 终端 ANSI 彩色重绘 | `VisualizerObserver::terminal()` / `terminal_with_writer(writer)` |
| `file` | 交互式深色图谱 HTML 文件（SVG、图例、缩放/平移、节点详情、1 秒刷新） | `VisualizerObserver::file(path)` |
| `browser` | 绑定 loopback 的 HTTP 页面，`WebSocket`（`/ws`）实时推送 | `VisualizerObserver::browser(port)` / `url()` |

`playact2`、`serde_json` 与 `tungstenite` 依赖为 optional，由上述 feature 启用；未开启任何 feature 时编译为空 crate。

## 用法

```rust
use playact2::TreeBuilder;
use playact2_visualizer::VisualizerObserver;

let observer = VisualizerObserver::browser(0)?;
println!("open {}", observer.url().unwrap());
let mut tree = TreeBuilder::new()
    .with_observer(Box::new(observer))
    .build(my_root)?;
tree.tick_once()?;
```

- 观察者维护 `TreeSnapshot`、`NodeStateChanged` 事件与 tick 序号，在快照到达与 `flush()`（每 tick 结束）时渲染。
- HTML 图谱包含状态栏（`connected`/`snapshot`、tick、节点数）、图例（Running/Success/Failure/Skipped/Idle）、按状态着色的曲线边，支持拖拽平移、滚轮缩放、Fit/+/−/Reset 控制与点击节点查看详情；file 后端通过 `sessionStorage` 在 1 秒自动刷新间保留平移/缩放视图。
- 终端/文件/浏览器写错误记录在 `last_error()`；browser 模式仅绑定 `127.0.0.1`，提供 `/`（交互式页面）并通过 `tungstenite` 升级 `/ws`，以 JSON 快照流（`tick`、`root`、`nodes`）推送实时更新。释放观察者时会通知后台服务线程退出。

## 预览示例

```bash
cargo run -p playact2-visualizer --features terminal --example preview
cargo run -p playact2-visualizer --features file --example preview
cargo run -p playact2-visualizer --features browser --example preview
```

示例会让一棵 27 节点的战术战斗展示树（`sequence` / `If` / `low_hp` / `Selector` / `WhenAll` / `While` / `After` / `WhenAny`，含 `Wait(2.00s)` 与 `Wait(0.30s)`）持续 tick 约 18 秒以看到 Running/Success/Failure 变化；同时开启多个 feature 时可用第一个参数指定 `terminal`、`file` 或 `browser`。

## 相关文档与许可

观察者事件说明见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)，黑板契约见[设计文档](https://github.com/hushink/playact2/blob/main/docs/design/milestone-1-abstractions.zh-CN.md)。

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
