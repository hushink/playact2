# playact2-graphviz

`playact2` 的 Graphviz（DOT）导出观察者。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2-graphviz.svg)](https://crates.io/crates/playact2-graphviz)
[![docs.rs](https://docs.rs/playact2-graphviz/badge.svg)](https://docs.rs/playact2-graphviz)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2-graphviz/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)

## 安装

前置条件：Rust 1.95 或更新版本（edition 2024）。

```bash
cargo add playact2 playact2-graphviz
```

## 用法

```rust
use playact2::TreeBuilder;
use playact2_graphviz::GraphvizObserver;

let mut tree = TreeBuilder::new()
    .with_observer(Box::new(GraphvizObserver::to_file("tree.dot")))
    .build(my_root)?;
tree.tick_once()?;
```

或直接从快照渲染：

```rust
let dot: String = GraphvizObserver::to_dot(&tree.tree_snapshot());
```

## 预览示例

```bash
cargo run -p playact2-graphviz --example preview
```

导出与 Visualizer 预览相同的 27 节点战术战斗展示树（`sequence`、`If`、`low_hp`、`Selector`、`WhenAll`、`Race`、`While`、`After`、`WhenAny`、`Wait(2.00s)` 等），推进到 tick 69 后在系统临时目录写出 DOT 文件，并打印路径、状态统计与内容；可用 Graphviz（`dot -Tsvg tree.dot -O`）转换或粘贴到在线 Graphviz 查看器预览。

## 能力概览

- `GraphvizObserver::to_file(path)` 实现 `Observer`：建树快照时写出 DOT 文件，节点状态变化时重写（每 tick 结束 flush）。
- `GraphvizObserver::to_dot(&TreeSnapshot)` 将快照构建为 `petgraph` 稳定有向图后纯函数渲染，采用统一的简洁风格：所有节点均为 `ellipse`，标签只写单行节点名；Idle 节点保持白底黑边，非 Idle 状态映射为填充色（running=yellow、success=green、failure=red、skipped=gray）；标签会转义引号、反斜杠与换行；缺失的子节点引用会被忽略而不会生成悬空边。
- `last_error()` 记录写文件失败（观察者回调无法返回错误）。

## 相关文档与许可

观察者事件说明见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)，黑板契约见[设计文档](https://github.com/hushink/playact2/blob/main/docs/design/milestone-1-abstractions.zh-CN.md)。

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
