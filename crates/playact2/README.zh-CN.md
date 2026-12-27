# playact2

类型安全的行为树引擎核心 crate，借鉴 BehaviorTree.CPP v4 的运行语义，提供抽象契约、运行时、内置节点与 `BTNode` 宏重导出。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2.svg)](https://crates.io/crates/playact2)
[![docs.rs](https://docs.rs/playact2/badge.svg)](https://docs.rs/playact2)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md) · [核心抽象契约](https://github.com/hushink/playact2/blob/main/docs/design/milestone-1-abstractions.zh-CN.md)

## 安装与快速开始

前置条件：Rust 1.95 或更新版本（edition 2024）。

从 crates.io 引入：

```bash
cargo add playact2
```

最小可运行程序：

```rust
use playact2::*;

#[derive(BTNode)]
#[node(name = "MoveTo", kind = "action")]
struct MoveTo {
    #[port(input)]
    target: Input<u32>,
    #[port(output)]
    done: Output<bool>,
}

impl Node for MoveTo {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let target = self.target.get(ctx)?;
        self.done.set(ctx, target > 0)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

fn main() -> Result<(), Error> {
    let mut tree = TreeBuilder::new().build(
        seq()
            .named("root")
            .child(node(MoveTo::default()).named("move"))
            .child(always_success().named("done")),
    )?;
    tree.blackboard_mut().set(&Key::<u32>::new("target"), 5)?;

    let state = tree.tick_once()?;
    println!("tick result: {state:?}");
    println!(
        "done = {:?}",
        tree.blackboard().get(&Key::<bool>::new("done"))?
    );
    Ok(())
}
```

运行 `cargo run`，预期输出：

```text
tick result: Success
done = Some(true)
```

同一程序也以 `quick_start` 示例随仓库提供；在仓库根目录可直接运行 `cargo run -p playact2 --example quick_start`。

## 能力概览

- **核心契约 `playact2::api`**：`Node`、`NodeContext`、`Observer`、`Guard`/`Hook`、`Clock`、`Executor`、`Blackboard`（修改通过 `blackboard_mut()` 返回的 `BlackboardMut` 守卫：只读通过 `Deref`、不实现 `DerefMut`，每次成功修改恰好发出一次 `BlackboardChanged`）、`Factory`、`TreeLoader`；`Key<T>` 类型化黑板键与 `Input<T>` / `Output<T>` / `InOut<T>` 强类型端口；`PortValue`（含 `from_port_json`）与 `parse_port_text`（上游 `json:` 字面量前缀）；端口指针、`Blackboard` API 与内置黑板节点中的根/全局 `@key` 等价；条目绑定订阅（`subscribe_key`/`Input::subscribe` 随条目 `unset`/`remove` 结束）；`Status` 与引擎态 `NodeState` 分离；可选 `serde` 特性为 `Status`/`NodeState`/`TickOutcome`/`NodeKind`/`PortDirection`/`GuardOutcome`/`GuardScope` 与 ID 类型派生序列化。
- **运行时**：arena + `NodeId`；`TreeBuilder`/`Tree` 支持 `tick_once`、`tick_until_complete`、`halt`、`halt_node`、`tick_seq`；注入 `Clock`（`ManualClock`）、`Executor`（`ThreadExecutor`/`ManualExecutor`）与 `Observer`；事件元数据（时间戳、tick 耗时）、观察者运行期增删、运行期 Guard/Hook 注入、逐节点状态订阅、tick monitor、快照与访问器、`Tree::nodes_by_path`/`nodes_by_kind`/`nodes_where`、`BlackboardSnapshot::get_as`、黑板备份恢复、可中断 `sleep`/`WakeUpSignal`；闭包观察者 `observer_fn`/`observer_fn_with_meta`/`ObserverFn`。
- **自定义节点与注册**：`#[derive(BTNode)]`（由 `playact2-macros` 提供并经本 crate 重导出；编译期校验端口字段名）、闭包节点 `register_simple_action`/`register_simple_condition`/`register_simple_decorator` 及带端口的 `*_with_ports` + `SimplePorts`、`TreeBuilder` 闭包节点 `action_fn`/`condition_fn`/`decorator_fn` 与 `FnNode`（支持 `FnMut` 每节点状态及 `.with_halt`）、闭包 Guard/Hook 适配器 `guard_fn`/`hook_fn`/`before_tick_fn`/`after_tick_fn`/`after_tick_override_fn`/`after_halt_fn`、异步闭包 `async_action_fn`/`AsyncNodeAdapter::from_fns`、`Future` 适配 `future_action`/`AsyncNodeAdapter::from_future`/`FutureAction`、控制节点辅助 `RunningChild`/`ChildStatusCounts`/`halt_children`/`reset_children`、`register_ports`、`Factory::instantiate_tree_with`、节点替换与注销。`#[node(kind = ...)]`、`NodeManifestInfo.kind` 与 `Node::kind()` 必须一致；`Action` / `Condition` / `Decorator` / `Control` 的选择指南见使用指南第 4.1 节。
- **内置节点**（各节点的含义、端口与用法示例见[内置节点参考](https://github.com/hushink/playact2/blob/main/docs/builtin-nodes.zh-CN.md)）：
  - 组合：`Sequence`、`Fallback`、`ReactiveSequence`、`ReactiveFallback`、`Parallel`、`ParallelAll`、`IfThenElse`、`WhileDoElse`、`Switch2`..`Switch6`、`SequenceWithMemory`（别名 `SequenceStar`）、`TryCatch`、`Finally`、`ManualSelector`、`AsyncSequence`/`AsyncFallback`、`SubTree`；
  - 装饰与循环：`Inverter`、`ForceSuccess`、`ForceFailure`、`Repeat`、`RetryUntilSuccessful`、`RunOnce`、`KeepRunningUntilFailure`、`Timeout`、`Delay`、`SkipUnlessUpdated`、`WaitValueUpdate`、`LoopInt`/`LoopBool`/`LoopDouble`/`LoopString`，以及面向自定义 `PortValue` 元素类型的泛型 `LoopNode<T>`；
  - 动作、黑板与队列：`AlwaysSuccess`、`AlwaysFailure`、`Sleep`、`SetBlackboard`、`UnsetBlackboard`、`WasEntryUpdated`、`SharedQueue`、`PopFromQueue`、`QueueSize`、`ConsumeQueue`。
- **异步与决策/执行分离**：`AsyncNodeAdapter` 将 `AsyncActionNode` 适配为普通节点；`CancelToken`、`Task`、`Executor`、`ThreadExecutor`、`ManualExecutor` 支持后台任务与测试期确定性执行。
- **子树与运行期解析**：`SubTree`、`Factory::register_tree_definition`、`NodeDefKind::SubTreeRef`，可选端口重映射与严格端口校验。

## 示例

| 命令 | 内容 |
|---|---|
| `cargo run -p playact2 --example quick_start` | 派生自定义节点、黑板输入输出、`seq()` |
| `cargo run -p playact2 --example simple_nodes` | 闭包节点、`SimplePorts`、`{key}` 指针 |
| `cargo run -p playact2 --example nested_subtree` | 纯代码三层嵌套子树（`SubTreeRef`）、模型默认端口与逐层复合重映射 |
| `cargo run -p playact2 --example closure_nodes` | `action_fn`/`condition_fn`/`decorator_fn`、`FnNode`、闭包 Guard/Hook 与异步闭包节点 |
| `cargo run -p playact2 --example composite_nodes` | Sequence/Fallback/ReactiveSequence/Parallel/ParallelAll/Switch2/IfThenElse/WhileDoElse |
| `cargo run -p playact2 --example decorator_nodes` | Inverter/ForceSuccess/ForceFailure/Repeat/RetryUntilSuccessful/RunOnce/Timeout/Delay/Finally/ManualSelector |
| `cargo run -p playact2 --example runtime_features` | 注入时钟、观察者、运行期 Guard/Hook、快照/备份恢复、可中断 sleep |
| `cargo run -p playact2 --example battle_commander` | 游戏战斗指挥案例：`ReactiveFallback` 优先级 AI 与回合制战斗 |
| `cargo run -p playact2 --example decision_execution_split` | 决策/执行分离：长时/延迟任务、抢占与协作式取消 |
| `cargo run -p playact2 --example simple_async_decision` | 最简非阻塞 tick 循环：`ThreadExecutor` 后台任务、`async_action_fn` 轮询与黑板驱动的决策/执行分离 |
| `cargo run -p playact2 --example tokio_decision_execution` | 安全 tokio 决策/执行分离：显式注入 runtime `Handle`、带 generation 的 channel 结果、取消与 paused-time 确定性测试 |

## 文档

- [使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)：自定义节点、运行时、组合/装饰/Loop/子树、XML/配置、脚本、监控、日志、案例与 FAQ。
- [内置节点参考](https://github.com/hushink/playact2/blob/main/docs/builtin-nodes.zh-CN.md)：全部内置节点的含义、端口、组合器与用法示例。
- 设计文档：[核心抽象](https://github.com/hushink/playact2/blob/main/docs/design/milestone-1-abstractions.zh-CN.md)、[高级内置节点](https://github.com/hushink/playact2/blob/main/docs/design/advanced-nodes.zh-CN.md)、[扩展控制节点](https://github.com/hushink/playact2/blob/main/docs/design/extra-control-nodes.zh-CN.md)、[Finally](https://github.com/hushink/playact2/blob/main/docs/design/finally.zh-CN.md)、[Loop 节点](https://github.com/hushink/playact2/blob/main/docs/design/loop-nodes.zh-CN.md)、[队列节点](https://github.com/hushink/playact2/blob/main/docs/design/queue-nodes.zh-CN.md)、[黑板动作](https://github.com/hushink/playact2/blob/main/docs/design/blackboard-actions.zh-CN.md)、[前后置条件](https://github.com/hushink/playact2/blob/main/docs/design/conditions.zh-CN.md)、[Async 适配器](https://github.com/hushink/playact2/blob/main/docs/design/async-adapter.zh-CN.md)、[运行期注入](https://github.com/hushink/playact2/blob/main/docs/design/runtime-injection.zh-CN.md)、[SubTreeRef](https://github.com/hushink/playact2/blob/main/docs/design/subtree-runtime.zh-CN.md)、[TestNode](https://github.com/hushink/playact2/blob/main/docs/design/test-node.zh-CN.md)。

## 兼容性与许可

需要 Rust 1.95 或更新版本（edition 2024）。核心运行时默认无第三方依赖（除 `playact2-macros` 的 proc-macro 构建依赖外）。Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
