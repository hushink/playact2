# 运行期 Guard/Hook 注入

[English](runtime-injection.md) | 简体中文

核心 `Tree` 在构建后仍支持向任意节点追加/清除前置 `Guard` 与后置 `Hook`，补齐此前只能在构建期通过
`NodeBuilder::with_guard` / `with_hook` 附加的限制（调试器/监控工具/动态策略可用 `tree.node_id(path)` 或
`tree.tree_snapshot()` 获取节点 ID 后按需注入）。

## API

```rust
let leaf = tree.node_id("Sequence/leaf").unwrap();
tree.add_guard(leaf, Box::new(MyGuard))?;   // 追加到该节点已有 guards 之后
let guard_id = tree.add_guard_with_id(leaf, Box::new(MyGuard))?; // 返回可移除句柄
tree.add_hook(leaf, Box::new(MyHook))?;     // 追加到该节点已有 hooks 之后
let hook_id = tree.add_hook_with_id(leaf, Box::new(MyHook))?;    // 返回可移除句柄
tree.remove_guard(leaf, guard_id)?;         // 移除指定运行期 guard（不存在返回 false）
tree.remove_hook(leaf, hook_id)?;           // 移除指定运行期 hook（不存在返回 false）
tree.clear_guards(leaf)?;                   // 清除该节点全部 guards（含构建期附加）
tree.clear_hooks(leaf)?;                    // 清除该节点全部 hooks（含构建期附加）
```

- `add_guard`/`add_hook` 返回 `Result<(), Error>`；`add_guard_with_id`/`add_hook_with_id` 返回 `Result<GuardId/HookId, Error>`：
  `NodeId` 越界（如已不存在的节点 ID）返回 `Error::Build`，信息包含节点编号。
- 注入的 Guard/Hook 与构建期附加的完全一致：
  - Guard 仍遵循 `Guard::scope()`（`Always` / `ActivationOnly`）、顺序求值、首个非 `Continue` 短路；
  - Hook 仍参与 `before_tick` / `after_tick(status)` / `after_halt`；guard 短路为 `Success`/`Failure` 时仍执行 `after_tick` hook；
  - 下一 tick 立即生效；`clear_*` / `remove_*` 后不再执行。
- `remove_guard`/`remove_hook` 仅移除通过 `*_with_id` 追加的对应回调，重复移除/未知 ID 返回 `Ok(false)`；
  不会影响构建期注入或通过无句柄 `add_*` 追加的回调；剩余回调保持原有相对顺序。
- `clear_guards`/`clear_hooks` 清除该节点的全部同类型回调（不做单条区分）。
- 闭包适配器：`guard_fn(GuardScope, |ctx| -> Result<GuardOutcome, NodeError>)` 返回 `Box<dyn Guard>`；`before_tick_fn` / `after_tick_fn` / `after_tick_override_fn` / `after_halt_fn` 返回 `Box<dyn Hook>`；`hook_fn()` 可组合多个回调（`before_tick` / `after_tick` / `after_tick_override` / `after_halt`）。闭包可捕获可变状态，执行时机与上述 Guard/Hook 规则完全相同。观察者亦提供闭包适配：`observer_fn(|event| ...)` / `observer_fn_with_meta(|event, meta| ...)` / `ObserverFn::new().on_event(...).on_event_with_meta(...).on_tree_snapshot(...).flush(...)`。

## 运行期中止单个节点

```rust
let worker = tree.node_id("root/worker").unwrap();
tree.halt_node(worker)?; // 中止指定节点/子树并复位为 Idle（Tree::halt 等价于 halt_node(root)）
```

- 节点处于 `Running` 时调用其 `halt` 并执行 `after_halt` hooks，随后状态复位为 `Idle` 并发出 `NodeStateChanged`；
  控制节点的 `halt` 会中止其子节点；节点非 `Running` 时仅确保状态为 `Idle`（不发事件）。
- 不改变祖先节点状态；下次 tick 由父节点按自身语义重新 tick 该子节点。
- `NodeId` 越界返回 `Error::Build`（信息包含节点编号）。

## 运行期追加观察者

```rust
let mut tree = TreeBuilder::new().build(root)?;
let handle = tree.add_observer(Box::new(my_observer)); // 从下一次事件起同步接收观察者事件
assert!(tree.remove_observer(handle));                 // 停止后续事件分发（已移除返回 false）
```

- 与构建期 `TreeBuilder::with_observer` 注入的观察者等价，追加后立即参与后续事件（含黑板/状态/tick 事件）。
- `add_observer` 返回 `ObserverId`（每次追加唯一，从 1 递增）；`remove_observer` 只移除对应运行期观察者，
  不影响构建期注入的观察者；移除后再次移除同一 ID 返回 `false`。

## 典型用途

- 运行期挂接调试/追踪 hook（记录特定节点 tick 前后状态）；
- 在宿主控制循环中按条件临时跳过或短路某个节点；
- 作为监控/测试工具实现节点级观测的底层能力（`playact2-monitor` 的 `node_before_tick` 断点经此自动挂载节点级暂停 hook）。

## 与上游差异

- 上游 `TreeNode::setPreTickFunction` / `setPostTickFunction` 提供单一可替换回调；本实现复用统一的
  `Guard`/`Hook` trait，按节点维护 Vec 并支持追加/清除全部，以及通过 `GuardId`/`HookId` 移除单个运行期回调。

## 测试

`crates/playact2/tests/runtime_injection.rs`（2 个）：运行期追加/清除 guard 的短路行为与越界 `NodeId` 错误、
按路径定位子节点追加 hook 并验证 before/after/after_halt 与清除后不再触发。

`crates/playact2/tests/halt_node.rs`（2 个）：`halt_node` 中止运行中节点并发出状态转换、幂等与再次 tick 重启、
中止控制节点子树、越界 `NodeId` 报错。

`crates/playact2/tests/observer_runtime.rs`（1 个）：构建后 `Tree::add_observer` 追加的观察者收到后续 tick、状态与黑板事件。

`crates/playact2/tests/runtime_callback_removal.rs`（2 个）：`add_guard_with_id`/`add_hook_with_id` 返回句柄并经 `remove_guard`/`remove_hook` 移除后停止回调、重复移除返回 `false`、越界 `NodeId` 报错；移除运行期 hook 保持构建期及其他运行期 hook 的顺序。

`crates/playact2/tests/observer_removal.rs`（2 个）：`remove_observer` 停止对应观察者的事件分发、重复移除返回 `false`，以及移除运行期观察者不影响构建期注入的观察者。
