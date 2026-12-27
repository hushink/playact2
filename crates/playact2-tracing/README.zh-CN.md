# playact2-tracing

为 `playact2` 提供基于 [`tracing`](https://docs.rs/tracing) 的 `Observer` 实现。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2-tracing.svg)](https://crates.io/crates/playact2-tracing)
[![docs.rs](https://docs.rs/playact2-tracing/badge.svg)](https://docs.rs/playact2-tracing)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2-tracing/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)

## 安装

前置条件：Rust 1.95 或更新版本（edition 2024）。

```bash
cargo add playact2 playact2-tracing
```

## 用法

```rust
use playact2::{TreeBuilder, always_success, seq};
use playact2_tracing::TracingObserver;

let mut tree = TreeBuilder::new()
    .with_observer(Box::new(TracingObserver::new()))
    .build(seq().named("root").child(always_success()))
    .unwrap();
tree.tick_once().unwrap();
```

`TracingObserver` 输出（record 到当前 tracing subscriber）：

- `TreeTickStarted`：进入 `info_span!("playact2.tick", sequence = ...)`；`TreeTickFinished` 输出 `DEBUG` 事件并退出 span；
- `NodeStateChanged`：`DEBUG` 事件，字段包含节点 uid、缓存的完整路径（来自 `on_tree_snapshot`）、旧/新状态、tick 序号、耗时；
- `BlackboardChanged`：`TRACE` 事件，字段包含键名、值类型或删除标记；
- `NodeError`：`ERROR` 事件，字段包含节点与错误信息。

`tracing` 依赖为 `default-features = false, features = ["std"]`；核心 `playact2` 仍保持零第三方依赖。

## 相关文档与许可

观察者事件见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)，`Observer` 契约见[核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md)。

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
