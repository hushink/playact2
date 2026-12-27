# playact2-logger

`playact2` 的可选日志、审计、统计与离线回放 crate，提供 JSON Lines 日志器、统计观察者，以及与 BehaviorTree.CPP v4 对齐的 `StdCoutLogger`、`MinitraceLogger`、`FileLogger2`（`.btlog`）和可选 SQLite 日志器。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2-logger.svg)](https://crates.io/crates/playact2-logger)
[![docs.rs](https://docs.rs/playact2-logger/badge.svg)](https://docs.rs/playact2-logger)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2-logger/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [日志器设计文档](https://github.com/hushink/playact2/blob/main/docs/design/logger.zh-CN.md)

## 安装与快速开始

前置条件：Rust 1.95 或更新版本（edition 2024）。

从 crates.io 引入：

```bash
cargo add playact2 playact2-logger
```

可选 `sqlite` 特性启用 `SqliteLogger`：

```bash
cargo add playact2-logger --features sqlite
```

写入 JSON Lines 日志、读取统计并离线重建状态：

```rust
use playact2::{NodeState, TreeBuilder, always_success, seq, set_blackboard};
use playact2_logger::{
    JsonlLogger, LogReplay, LogReplayState, StatisticsObserver, read_jsonl_file,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let stats = StatisticsObserver::new();
    let handle = stats.handle();

    {
        let logger = JsonlLogger::to_file("run.jsonl")?;
        let mut tree = TreeBuilder::new()
            .with_observer(Box::new(logger))
            .with_observer(Box::new(stats))
            .build(
                seq()
                    .child(set_blackboard("count", "42"))
                    .child(always_success()),
            )?;
        assert_eq!(tree.tick_once()?, NodeState::Success);
    }

    let snapshot = handle.stats();
    println!(
        "ticks_started={}, ticks_finished={}, nodes={}",
        snapshot.ticks_started,
        snapshot.ticks_finished,
        snapshot.nodes.len()
    );

    let lines = read_jsonl_file("run.jsonl")?;
    let mut replay = LogReplay::new(lines);
    let state: &LogReplayState = replay.finish();
    println!(
        "replayed ticks={} events={} root={:?}",
        state.tick_sequence, state.events_applied, state.root_state
    );
    Ok(())
}
```

在仓库根目录运行示例（写完临时日志后清理）：

```bash
cargo run -p playact2-logger --example jsonl_and_stats
```

## 能力概览

- **`JsonlLogger`**：JSON Lines 事件日志；`to_file`、`append_file`、`to_rotating_file`、`to_rotating_file_with_backups`、`stdout` 与任意 `Write + Send` 目标；轮转文件使用 `<path>.lock` 跨进程互斥。
- **审计与时间**：`set_enabled`、`enable_transition_to_idle`、`set_timestamp_type`（`TimestampType::{Absolute, Relative}`）、`set_audit_metadata`/`with_audit_metadata`；审计行 `AuditLogLine` 与 `read_audit_jsonl`/`read_audit_jsonl_file`。
- **读回与统计**：`read_jsonl`/`read_jsonl_file`、`LogReplay`/`LogReplayState`；`StatisticsObserver` 记录节点/树统计（`current_status`、`last_result`、`transitions_count`、`last_timestamp`），支持按路径/`NodeId` 查询与 `reset_statistics`。
- **上游对齐后端**：`StdCoutLogger`（API/角色对齐；行文本为 playact2 自有格式 `[  0.000043] [path] IDLE -> SUCCESS`，不带 ANSI 颜色，非逐字节一致）、`MinitraceLogger`（Chrome Trace JSON）、`FileLogger2` + `read_btlog`/`read_btlog_file`（`.btlog` 协议 1 二进制格式）；feature `sqlite` 提供 `SqliteLogger`（SQLite 会话/节点/转换表、追加会话、`additional_callback`、`exec_sql_statement`）。
- **自定义值编码**：`LogValueCodec` / `JsonLogValueCodec<T>` 配合 `with_value_codec`/`with_json_value_codec` 记录自定义黑板类型。

## 相关文档与许可

使用与审计配置见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)第 14 节，日志格式与 API 说明见[日志器设计文档](https://github.com/hushink/playact2/blob/main/docs/design/logger.zh-CN.md)。

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
