# playact2-testkit

[English](README.md) | 简体中文

面向 `playact2` 行为树的确定性测试工具与脚本化节点。

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md)

## 快速开始

```rust
use playact2::*;
use playact2_testkit::{TestTree, running_then};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut tree = TestTree::new(
        seq()
            .named("root")
            .child(running_then(2, Status::Success).named("work")),
    )?;

    tree.tick_until_state("root", NodeState::Success, 5)?;
    tree.assert_state("root", NodeState::Success)?;
    Ok(())
}
```

## 能力

- `TestTree` 自动注入 `ManualClock` 与 `ManualExecutor`、记录 observer 事件，并 `Deref` 到 `Tree`，原有树和黑板 API 仍然可用。
- `TestTree::builder()` 支持树 ID（`named`）和额外 observer（`with_observer`）；`clock()` / `executor()` 暴露手动时钟与执行器句柄。
- tick 辅助：`tick`、`tick_n`、`tick_until`、`tick_until_state`（提供超时/节点不存在的类型化 `TestKitError` 诊断）以及 `run_executor`。
- 断言与历史：`state_at`、`assert_state`、`assert_blackboard`、`events`、`state_changes`、`clear_events`。
- 脚本化节点：`running_then(ticks, final_status)`（循环模式）、`succeed_after`、`fail_after`、`status_sequence`（耗尽后重复最后一个状态）。

## 相关文档与许可

见[核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md)与[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)。

Apache-2.0 许可，详见 [LICENSE](LICENSE) 与 [NOTICE](NOTICE)。
