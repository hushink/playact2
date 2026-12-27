# playact2-watch

面向 `playact2` XML/配置树定义的轮询式文件监听与热重载辅助。仅依赖标准库，支持首次内容推送、重复变更抑制、错误去重，以及释放时自动停止并 join 的后台线程句柄。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2-watch.svg)](https://crates.io/crates/playact2-watch)
[![docs.rs](https://docs.rs/playact2-watch/badge.svg)](https://docs.rs/playact2-watch)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2-watch/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [Monitor crate](https://github.com/hushink/playact2/blob/main/crates/playact2-monitor/README.zh-CN.md) · [XML crate](https://github.com/hushink/playact2/blob/main/crates/playact2-xml/README.zh-CN.md)

## 安装

前置条件：Rust 1.95 或更新版本（edition 2024）。

```bash
cargo add playact2-watch
```

监控热重载示例还需引入 [`playact2-monitor`](https://crates.io/crates/playact2-monitor)。

## 快速开始

手动轮询：

```rust
use std::time::Duration;

use playact2_watch::{FileWatcher, PollResult};

fn main() {
    let mut watcher = FileWatcher::new("tree.xml");
    match watcher.poll() {
        PollResult::Changed(bytes) => println!("loaded {} bytes", bytes.len()),
        PollResult::Unchanged => {}
        PollResult::Error(error) => eprintln!("watch error: {error}"),
    }
}
```

后台监听并接入 monitor 在线整树替换：

```rust
use std::time::Duration;

use playact2_monitor::Monitor;
use playact2_watch::{FileWatcher, WatchEvent};

fn start_hot_reload(monitor: Monitor) -> std::io::Result<playact2_watch::WatchHandle> {
    FileWatcher::new("tree.xml").spawn(Duration::from_millis(250), move |event| {
        match event {
            WatchEvent::Changed { content, .. } => {
                let xml = String::from_utf8_lossy(&content).into_owned();
                monitor.queue_replace_tree(Some("hot-reload".to_string()), xml, true);
            }
            WatchEvent::Error { error, .. } => eprintln!("watch error: {error}"),
        }
    })
}
```

宿主树需要为 monitor 注册树重建回调（`Monitor::set_tree_rebuilder`），队列中的替换命令才会在下一个 tick 边界应用。同样的回调模式也可配合 `ConfigLoader` / `ConfigWriter` 处理 JSON、YAML、TOML 或 RON 定义。

## 行为

- 首次成功轮询会以 `Changed` 推送当前内容；之后内容相同返回 `Unchanged`。
- 读取错误只推送一次；文件变化或恢复前，相同错误会去重。
- `spawn(interval, callback)` 立即执行首次轮询，之后按 interval 轮询；零间隔按 1ms 处理。
- 释放 `WatchHandle` 或调用 `stop()` 会通知线程退出并等待 join。

## 相关文档与许可

见 [Monitor crate](https://github.com/hushink/playact2/blob/main/crates/playact2-monitor/README.zh-CN.md)、[XML crate](https://github.com/hushink/playact2/blob/main/crates/playact2-xml/README.zh-CN.md) 与[配置 crate](https://github.com/hushink/playact2/blob/main/crates/playact2-config/README.zh-CN.md)。

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
