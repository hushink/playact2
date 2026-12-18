# playact2-tracing

[English](README.md) | 简体中文

为 `playact2` 提供基于 [`tracing`](https://docs.rs/tracing) 的 `Observer` 实现。

[仓库总览](https://github.com/hushink/playact2/blob/main/README.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)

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

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
