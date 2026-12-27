# playact2-monitor

`playact2` 自有监控协议实现：WebSocket + JSON，单一协议（`protocol_version = 1`，不兼容 Groot2）同时提供树/黑板观测、交互控制、事件录制与审计回放，并通过 `MultiMonitor` 与 `MonitorServer::bind_multi` 支持多树选择。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2-monitor.svg)](https://crates.io/crates/playact2-monitor)
[![docs.rs](https://docs.rs/playact2-monitor/badge.svg)](https://docs.rs/playact2-monitor)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2-monitor/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [监控协议设计文档](https://github.com/hushink/playact2/blob/main/docs/design/monitoring-protocol.zh-CN.md)

## 安装与快速开始

前置条件：Rust 1.95 或更新版本（edition 2024）。监控服务需要 Tokio 运行时。

从 crates.io 引入：

```bash
cargo add playact2 playact2-monitor
cargo add tokio --features macros,rt
```

接入 `Monitor` 观察者、运行交互式宿主循环、录制事件并启动可优雅关闭的 WebSocket 服务：

```rust
use playact2::{Key, NodeState, TreeBuilder, always_success, seq, set_blackboard};
use playact2_monitor::{Monitor, MonitorServer, MonitorServerConfig};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(
            seq()
                .child(set_blackboard("answer", "42"))
                .child(always_success()),
        )?;
    tree.set_blackboard(&Key::<i32>::new("counter"), 1)?;

    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

    monitor.start_recording();
    if monitor.before_tick(&mut tree) {
        assert_eq!(tree.tick_once()?, NodeState::Success);
    }
    monitor.stop_recording();

    let server = MonitorServer::bind(MonitorServerConfig::loopback(0), monitor).await?;
    let addr = server.local_addr()?;
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let handle = tokio::spawn(async move {
        server
            .run_with_shutdown(async {
                let _ = shutdown_rx.await;
            })
            .await
    });
    println!("monitor server listening on ws://{addr}");
    let _ = shutdown_tx.send(());
    handle.await??;
    Ok(())
}
```

在仓库根目录运行示例（可选端口参数用于指定监听端口；0 或省略时由操作系统分配；打印监听地址后立即优雅关闭）：

```bash
cargo run -p playact2-monitor --example monitor_server -- 1667
```

## 能力概览

- **观测与快照**：树快照、黑板快照与状态事件流；每次成功的黑板写入都会发出 `BlackboardChanged`（包括 `blackboard_mut()` 守卫、端口、脚本、内置节点与在线编辑），因此挂载后黑板镜像会跟踪所有写入；`MonitorObserver` 作为树观察者接入，并通过 `Observer::on_tree_snapshot` 自动发布树快照、通过 `Observer::on_tree_structure` 自动发布静态元数据、通过 `Observer::on_blackboard_snapshot` 自动发布初始/运行期黑板快照；`Monitor::before_tick` 驱动交互式宿主循环。
- **端口解析值与节点模型（客户端订阅）**：`get_tree_metadata` 返回注册名与原始端口绑定；`Monitor::set_node_models(factory.node_models())` 后 `get_node_models` 返回节点/端口声明；`subscribe_port_values { enabled: true }` 返回 `port_values_snapshot`，之后每个 tick 推送 `port_values`，包含 `Input`/`Output`/`InOut` 实际解析后的强类型值（`port`、`key`、`direction`、`value`、`source`、`tick_seq`）。`MonitorObserver` 挂载期间即使没有订阅者也持续采集，因此外部客户端随时订阅都能立即拿到最新快照；订阅只控制流式推送。`get_port_values` 可按需拉取快照，`set_port_value_filter` 支持按节点/端口过滤及 `min_interval_ms` 合并推送；自定义类型使用已注册 codec，从不订阅的客户端不会收到新消息。
- **XML 与树定义**：宿主注册 `Monitor::set_runtime_xml_provider` / `set_tree_definition_provider` 后支持 `get_runtime_xml` / `get_tree_definition`（例如包装 `RuntimeXmlObserver`）；未配置返回明确的 `*_unavailable` 错误。
- **多树观测**：`MultiMonitor` 为每个命名树维护独立的 `Monitor`（节点 ID、黑板镜像、控制状态、录制与事件流相互隔离）；`MonitorServer::bind_multi` 在单个 WebSocket 端点上暴露多棵树，提供 `multi_tree` 能力以及 `list_trees` / `tree_list`、`select_tree` / `tree_selected` 消息（所选树对当前连接生效直到切换；未选择时其他命令返回 `tree_not_selected`，未知树名返回 `unknown_tree`）。
- **交互控制与调试**：暂停/恢复/单步、节点事件/tick 断点、黑板 key 变更断点、端口值断点（`port_value`，tick 结束时求值）、脚本行断点（`script_line`，通过 `playact2-script` 检查点暂停在脚本求值中）、在线黑板编辑/删除/清空、在线 `halt` 整树或节点，以及原子整树替换（`replace_tree_definition` + 宿主 `set_tree_rebuilder`）。
- **录制与回放**：`Replay` / `ReplayState` 离线回放与 JSON 持久化；`AuditRecording`（初始快照 + 带 `elapsed_us`/`tick_duration_us` 的事件 + 控制命令审计 `ControlAuditRecord`/`ControlAuditAction`）与 `AuditReplay`/`AuditReplayState`；端口解析值独立录制为 `RecordedPortValues`（`recorded_port_values` / `replay_port_values` / `get_port_values_recording` / `PortValuesReplayState`）；协议提供 `get_audit_recording`、`set_event_timestamps` 与 `timestamped_event`。
- **服务与安全**：`MonitorServer` 默认提供 loopback 配置，非 loopback 使用需静态 token 或自定义鉴权（`MonitorServerConfig::new_with_authenticator` / `with_authenticator`；`MonitorAuthRequest` 提供来源地址、路径、查询参数、握手请求头与 `hello` token）；监听端口可通过 `loopback(port)`、`new(addr, token)` 或 `with_port(port)` 设置（0 表示系统分配，启动后用 `local_addr()` 获取实际端口）；`MonitorServerConfig::with_tls_pem`/`with_tls_files` 启用 `wss://`；`with_heartbeat_interval` 心跳与 `with_handshake_timeout` 握手超时；`run_with_shutdown` 优雅关闭。
- **扩展点**：`MonitorValueCodec`/`JsonValueCodec<T>` 为自定义黑板类型提供编解码（`set_in_blackboard` 接收 `&mut BlackboardMut<'_>`）；`Monitor::with_buffer_capacities` 配置广播缓冲，`set_recording_limit` 设置录制事件上限。

## 相关文档与许可

协议消息、Schema 与控制语义见[监控协议设计文档](https://github.com/hushink/playact2/blob/main/docs/design/monitoring-protocol.zh-CN.md)，宿主接入步骤见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)第 13 节。

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
