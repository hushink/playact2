# playact2-tokio

`playact2` 的可选 tokio 桥接节点。核心 crate 保持同步且不依赖 tokio；本 crate 封装宿主自有 tokio runtime 下的安全任务启动模式。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2-tokio.svg)](https://crates.io/crates/playact2-tokio)
[![docs.rs](https://docs.rs/playact2-tokio/badge.svg)](https://docs.rs/playact2-tokio)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2-tokio/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)

## 安装与快速开始

前置条件：Rust 1.95 或更新版本（edition 2024）。

从 crates.io 引入（下例用到 `time` 特性）：

```bash
cargo add playact2 playact2-tokio
cargo add tokio --features rt,sync,time
```

宿主拥有 runtime 并显式注入 `Handle`；决策树 tick 保持同步、非阻塞：

```rust
use std::time::Duration;

use playact2::*;
use playact2_tokio::tokio_task;

let runtime = tokio::runtime::Builder::new_current_thread()
    .enable_time()
    .build()?;
let handle = runtime.handle().clone();
let mut tree = TreeBuilder::new().build(node(tokio_task::<u32, _, _, _>(
    handle,
    |reporter, mut cancel| async move {
        for step in 1..=3u32 {
            tokio::select! {
                _ = &mut cancel => return Ok(Status::Failure),
                _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
            if !reporter.report(step * 10).await {
                return Ok(Status::Failure);
            }
        }
        Ok(Status::Success)
    },
    |ctx, progress| {
        ctx.blackboard_mut()
            .set(&Key::<u32>::new("progress"), progress)?;
        Ok(())
    },
)))?;

runtime.block_on(async {
    loop {
        let state = tree.tick_once()?; // 快速返回，不 await、不阻塞
        if state != NodeState::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Ok::<(), Error>(())
})?;
```

不需要进度消息的任务可用 `tokio_action(handle, |cancel_receiver| async move { ... })`。

## 能力概览

- **显式运行时注入**：节点持有 `tokio::runtime::Handle`，每次激活都在该 runtime 上 spawn 任务；tick 线程不依赖隐式运行时上下文。
- **黑板不跨任务**：后台任务通过 `TokioTaskReporter::report` 发送强类型进度值；`on_message` 在 tick 线程执行并写黑板。
- **generation 防旧结果**：每次激活使用独立有界 channel 与 generation；`poll` 用 `try_recv` 非阻塞排空并忽略过期 generation。
- **取消**：`halt`/`cancel`/`Drop` 发送 oneshot 取消信号并调用 `JoinHandle::abort()`，不等待 join；任务 future 可用 `tokio::select!` 监听取消接收端。
- **适配器集成**：`TokioTaskNode<T>` 实现 `playact2::AsyncActionNode`；`tokio_task` / `tokio_action` 将其包装为 `AsyncNodeAdapter`，可直接 `node(...)`。

## 相关文档与许可

安全规则与同步决策思路见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md) §16.4，以及[决策/执行示例](https://github.com/hushink/playact2/blob/main/crates/playact2/examples/tokio_decision_execution.rs)。

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
