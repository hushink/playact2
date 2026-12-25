# playact2-metrics

[English](README.md) | 简体中文

面向 `playact2` 行为树的 Prometheus 风格指标观察者：tick 计数、耗时、节点状态切换、节点错误与黑板变更。

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md)

## 快速开始

```rust
use playact2::*;
use playact2_metrics::MetricsObserver;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let observer = MetricsObserver::new();
    let handle = observer.clone(); // 可与 HTTP `/metrics` 处理线程共享

    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(seq().named("root").child(always_success().named("leaf")))?;
    tree.tick_once()?;

    let snapshot = handle.snapshot();
    assert_eq!(snapshot.ticks_finished, 1);
    println!("{}", handle.render_prometheus());
    Ok(())
}
```

`MetricsObserver` 克隆开销很小，所有克隆共享一个 `Arc<Mutex<_>>` 状态，服务线程可在树继续 tick 时读取指标。

## 导出指标

- `playact2_ticks_started_total` / `playact2_ticks_finished_total`
- `playact2_root_state_total{state}`：来自 `TreeTickFinished`
- `playact2_tick_duration_seconds` 直方图（`_bucket`、`_sum`、`_count`），固定桶从 `0.0001s` 到 `5s`，另含 `+Inf`
- `playact2_node_state_transitions_total{node,kind,from,to}`：使用节点 `full_path` 与类型
- `playact2_node_errors_total{node,kind}`
- `playact2_blackboard_changes_total{change="written"|"removed"}`

`MetricsObserver::snapshot()` 返回强类型 `MetricsSnapshot`；`reset()` 清空计数但保留已观察到的节点元数据。本 crate 不启动 HTTP 服务，请在自有端点中返回 `render_prometheus()` 的文本。

## 相关文档与许可

见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)，trace 级别观测见 [`playact2-tracing`](https://github.com/hushink/playact2/blob/main/crates/playact2-tracing/README.zh-CN.md)。

Apache-2.0 许可，详见 [LICENSE](LICENSE) 与 [NOTICE](NOTICE)。
