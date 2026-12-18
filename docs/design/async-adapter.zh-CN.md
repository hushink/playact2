#  async 适配器：`AsyncNodeAdapter`

[English](async-adapter.md) | 简体中文

把 `AsyncActionNode`（`start` / `poll` / `cancel` 模型）包装为普通 `Node`
的公开适配器，补齐抽象层文档中“由引擎适配层包装为普通 Node”的契约（此前测试中只有测试局部实现）。

## 用法

```rust
use playact2::{AsyncActionNode, AsyncNodeAdapter, TreeBuilder, node};

let adapter = AsyncNodeAdapter::new(MyAsyncAction::new());
let mut tree = TreeBuilder::new().build(node(adapter))?;
```

`AsyncNodeAdapter<N>` 实现 `Node`，`kind()` 为 `NodeKind::Action`（叶子节点，默认 `validate_children` 要求 0 个子节点）。
`start` / `poll` / `cancel` 直接收到引擎传入的 `NodeContext`，因此可通过 `ctx.executor()` 派发后台任务、
通过 `ctx.blackboard()` 读写黑板状态。

闭包写法（无需定义结构体）：

```rust
use playact2::{AsyncNodeAdapter, async_action_fn};

let node = async_action_fn(
    |ctx| { /* start: 通常通过 ctx.executor().spawn(...) 派发任务 */ Ok(()) },
    |_ctx| Ok(playact2::Status::Running), // poll
    |_ctx| Ok(()),                       // cancel
);
let adapter = AsyncNodeAdapter::from_fns(
    |_ctx| Ok(()),
    |_ctx| Ok(playact2::Status::Success),
    |_ctx| Ok(()),
);
```

`FnAsyncAction<S, P, C>` 是底层闭包实现，`AsyncNodeAdapter::from_fns` 与 `async_action_fn` 都返回 `AsyncNodeAdapter<FnAsyncAction<...>>`，生命周期/重置/错误与 halt 语义与手写 `AsyncActionNode` 完全一致。

`Future` 适配：`future_action(factory)` / `AsyncNodeAdapter::from_future(factory)`（`factory: FnMut(&mut dyn NodeContext) -> Fut`，`Fut: Future<Output = Result<Status, NodeError>> + Send + 'static`；底层类型 `FutureAction<F, Fut>`）在每次激活时创建并轮询 future，`Pending` 返回 `Running`；future 注册的 waker 被唤醒时通过 `WakeUpSignal` 唤醒树；`halt` 丢弃在途 future（按 drop 语义取消）。

## 生命周期

| 状态 | 触发 | 行为 |
|---|---|---|
| 未启动 | 第一次 tick（或上次完成/出错后的新 tick） | 调用 `start(ctx)`；成功后将启动状态置为已启动并调用 `poll(ctx)`；`start` 出错直接返回错误且保持未启动（下次 tick 重试 `start`） |
| 已启动 | 后续 tick | 直接调用 `poll(ctx)` |
| 完成 | `poll` 返回 `Success` / `Failure` / `Skipped` | 清除启动状态并返回该状态；下一次 tick 视为新激活，重新 `start` |
| 出错 | `poll` 返回 `NodeError` | 清除启动状态并返回错误；下一次 tick 视为新激活，重新 `start` |
| 运行中 | `poll` 返回 `Running` | 保持启动状态；后续 tick 继续 `poll` 而不重复 `start` |
| halt | 引擎在节点 `Running` 时调用 `halt` | 先清除启动状态，再调用 `cancel(ctx)`；`cancel` 错误原样返回（引擎仍将节点状态复位为 `Idle`，下次 tick 会重新 `start`） |

## 与上游差异

- 上游 `AsyncActionNode`/`ThreadedAction` 通过独立线程阻塞式 `tick()` 实现；本实现遵循已批准的接口抽象，
  使用协作式 `start` / `poll` / `cancel` 模型 + 可注入 `Executor`，不阻塞引擎 tick 线程。
- `poll` 返回错误时本实现清除启动状态以便下一次激活重新 `start`；异步任务是否需要显式取消由节点实现自行决定
  （引擎不会在 `poll` 错误路径自动调用 `cancel`）。
- 适配器不实现 `NodeManifest` / `Default` / `FromPortValues`；通过 Rust 构建器 `node(AsyncNodeAdapter::new(..))` 使用，
  如需 Factory/XML 注册可用 `register_builder` 提供自定义 manifest。

## 测试

`crates/playact2/tests/async_adapter.rs`（6 个）：首 tick `start` 后持续 `poll`、完成后新激活重新 `start`、
`Failure`/`Skipped` 同样重置启动状态、`halt` 触发 `cancel` 并重置、`cancel` 错误传播且状态复位可重启、
`start` 错误重试、`poll` 错误重置启动状态。
