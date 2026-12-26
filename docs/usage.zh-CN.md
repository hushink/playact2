# playact2 使用指南

[English](usage.md) | 简体中文

本文面向首次接入 `playact2` 的开发者，按“最小可运行 → 自定义节点 → 组合/装饰/子树 → 运行时能力 →
格式/脚本/监控/日志 → 游戏战斗案例”的顺序介绍常用 API。每个章节都配有可运行的示例代码，
完整源码位于各 crate 的 `examples/` 目录。

- 设计与协议细节见 [`docs/design/`](design/)
- 全部内置节点的含义、端口与用法示例见[内置节点参考](builtin-nodes.zh-CN.md)
- 与上游 v4.11.2 官方示例的交叉验证见 [`docs/design/upstream-examples-cross-validation.zh-CN.md`](design/upstream-examples-cross-validation.zh-CN.md)
- 示例运行命令见文末[示例清单](#17-示例清单)
- 项目 README: [`README.zh-CN.md`](../README.zh-CN.md)

## 目录

1. [安装与 crate 选择](#1-安装与-crate-选择)
2. [核心概念](#2-核心概念)
3. [最小可运行示例](#3-最小可运行示例)
4. [定义与注册节点](#4-定义与注册节点)
5. [运行时能力](#5-运行时能力)
6. [组合节点（Control）使用示例](#6-组合节点control使用示例)
7. [装饰节点（Decorator）与 Loop 使用示例](#7-装饰节点decorator与-loop-使用示例)
8. [动作、条件、黑板与队列节点](#8-动作条件黑板与队列节点)
9. [XML 加载与写出](#9-xml-加载与写出)
10. [配置格式（JSON / YAML / TOML / RON）](#10-配置格式json--yaml--toml--ron)
11. [子树（SubTree）使用示例](#11-子树subtree使用示例)
12. [脚本引擎与脚本节点](#12-脚本引擎与脚本节点)
13. [监控协议（WebSocket + JSON）](#13-监控协议websocket--json)
14. [日志、审计、统计与回放](#14-日志审计统计与回放)
15. [游戏战斗指挥使用案例](#15-游戏战斗指挥使用案例)
16. [决策与执行分离（长时/延迟任务）](#16-决策与执行分离长时延迟任务)
17. [示例清单](#17-示例清单)
18. [常见问题与当前边界](#18-常见问题与当前边界)

## 1. 安装与 crate 选择

Workspace 中各 crate 的职责：

| crate | 何时使用 |
|---|---|
| `playact2` | 核心引擎、内置节点、`#[derive(BTNode)]`、运行时与黑板；核心运行时无第三方依赖（proc-macro 依赖除外） |
| `playact2-xml` | 读写 BT.CPP v4 兼容 XML |
| `playact2-config` | 读写 JSON / YAML / TOML / RON 树定义 |
| `playact2-script` | 脚本表达式、脚本节点、脚本前后置条件、`TestNode` |
| `playact2-monitor` | 自有监控协议（WebSocket + JSON，`protocol_version = 1`），含多树选择 |
| `playact2-tokio` | 可选 tokio 桥接节点（`tokio_task` / `tokio_action`）：显式 runtime `Handle`、generation 防旧结果进度、取消 |
| `playact2-runtime-xml` | 运行时树实时 XML 观察者（`RuntimeXmlObserver`）与可加载定义导出 |
| `playact2-lint` | XML linter（`lint_xml` / `Linter` + CLI），提供语义、结构与风格诊断 |
| `playact2-logger` | JSON Lines 事件日志、统计观察者、审计/回放与可选 SQLite 日志器 |
| `playact2-visualizer-multi` | 多树/多实例浏览器可视化（`MultiTreeVisualizer`，单 WebSocket 服务） |
| `playact2-testkit` | 确定性测试工具（`TestTree`、手动时钟/执行器、脚本化节点与断言） |
| `playact2-metrics` | Prometheus 风格指标观察者与导出 |
| `playact2-watch` | 面向 XML/配置定义的轮询文件监听与热重载辅助 |

在业务 crate 的 `Cargo.toml` 中按需引入（本地开发示例）：

```toml
[dependencies]
playact2 = { path = "crates/playact2" }
# 按需追加：
# playact2-xml = { path = "crates/playact2-xml" }
# playact2-config = { path = "crates/playact2-config" }
# playact2-script = { path = "crates/playact2-script" }
# playact2-monitor = { path = "crates/playact2-monitor" }
# playact2-logger = { path = "crates/playact2-logger" }
# playact2-visualizer-multi = { path = "crates/playact2-visualizer-multi" }

# 可选：启用 SqliteLogger（默认不引入 rusqlite，保持轻量）
# playact2-logger = { path = "crates/playact2-logger", features = ["sqlite"] }
```

## 2. 核心概念

- **`Status` 与 `NodeState`**：
  - `Status { Success, Failure, Running, Skipped }` 是节点 `tick()` 的返回值；
  - `NodeState` 额外包含 `Idle`，用于运行时状态记录、快照与观察者事件。
- **`Blackboard` + `Key<T>`**：类型化键值存储；`Key<T>` 在编译期与运行期共同保证读写类型一致，
  每次写入维护 `sequence_id` 并通知订阅者。
- **端口**：节点声明 `Input<T>` / `Output<T>` / `InOut<T>`；值来自字面量、默认值或 `{key}` 黑板指针。
- **`NodeContext`**：节点 tick 时的上下文，提供黑板访问、`tick_child`/`halt_child`、
  注入的 `Clock`/`Executor`、事件通知 (`notify`) 与当前 `tick_seq()`。
- **`NodeBuilder` / `TreeBuilder`**：`node(...)` 与组合器辅助函数（`seq()`、`fallback()`、`sleep(50)` 等）
  返回 `NodeBuilder`，交给 `TreeBuilder` 验证结构并构建 `Tree`。
- **`TreeDefinition` / `TreeDocument` / `Factory`**：与运行实例解耦的树定义与节点注册表，
  供 XML/配置加载、多树文档与运行期子树解析使用。
- **`Tree`**：arena + `NodeId` 存储的运行实例，提供 tick/halt、观察者、运行期 Guard/Hook、
  快照、备份恢复、可中断 sleep 与审计元数据。

核心 API 统一返回 `Result<_, Error>` / `NodeError`，不 panic。

## 3. 最小可运行示例

完整源码：[`crates/playact2/examples/quick_start.rs`](../crates/playact2/examples/quick_start.rs)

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
    assert_eq!(tree.tick_once()?, NodeState::Success);
    assert_eq!(tree.blackboard().get(&Key::<bool>::new("done"))?, Some(true));
    Ok(())
}
```

要点：

- `#[derive(BTNode)]` 生成 `Default`、`NodeManifest` 与 `FromPortValues`，端口名默认等于字段名。
- 端口的黑板 key 默认就是端口名（`Input<u32>` 对应 `Key::<u32>::new("target")`）。
- `MoveTo::default()` 的输入端口是必填的；示例中先写入 `target` 再 tick。

## 4. 定义与注册节点

### 4.1 自定义节点的 `NodeKind` 选择

每个自定义节点都需要在两处声明 `NodeKind`，且两者必须一致：

- **运行期**：`Node::kind(&self)`（或 `FnNode::new(kind, ...)` / `action_fn` / `condition_fn` / `decorator_fn`）；
- **清单/注册层**：`#[derive(BTNode)]` 的 `#[node(kind = "action|condition|control|decorator")]`，或手动/闭包注册时的 `NodeManifestInfo::new(name, kind, ports)`。

`Node::kind()` 决定引擎默认 `validate_children` 校验、`TreeSnapshot`/`TreeMetadataSnapshot` 中的节点类别、`Tree::nodes_by_kind`、observer/monitor/runtime-xml 数据以及图/可视化渲染；manifest 的 `kind` 则用于 `Factory::node_models()` 与 XML `<TreeNodesModel>` 导出。保持两者一致可避免模型/UI 信息不一致和意外的子节点数量校验错误。

| 类别 | 默认子节点数 | 适用场景 | 典型示例 |
|---|---|---|---|
| `NodeKind::Action` | 0 | 执行工作、修改黑板/状态或运行任务的叶子节点；进行中可返回 `Running`，能保持 `Running` 时必须实现 `halt`。 | `Sleep`、`SetBlackboard`、自定义 `MoveTo`、`OpenDoor` |
| `NodeKind::Condition` | 0 | 检查谓词/黑板/状态的叶子节点；建议只读（无副作用），在一个 tick 内返回 `Success`/`Failure`。若需要在 tick 前短路，应优先使用 `Guard` 或脚本 `_failureIf`/`_skipIf`/`_while`。 | 自定义 `IsBatteryOK`、`CheckDoorOpen`、脚本条件（`ScriptCondition`） |
| `NodeKind::Decorator` | 恰好 1 | 包裹一个子节点，控制是否/何时/执行多少次；必须把 `halt` 转发给子节点，并按需重置/halt 子节点。 | `Inverter`、`ForceSuccess`、`Repeat`、`RetryUntilSuccessful`、`Timeout`、`Delay`、`RunOnce`、`Loop*`、`SubTree` |
| `NodeKind::Control` | 默认至少 1（更严格数量需覆盖 `validate_children`） | 协调多个子节点：选择 tick 哪些子节点、组合结果，并管理子节点的 halt/reset。 | `Sequence`、`Fallback`、`ReactiveSequence`、`Parallel`、`IfThenElse`、`Switch2..6`、`TryCatch`、`Finally` |

选择步骤：

1. **没有子节点，产生副作用/修改黑板/返回任务结果** → `Action`。
2. **没有子节点，只回答布尔判断且无副作用** → `Condition`。
3. **恰好一个子节点，对它做转换、延迟、重复或条件门控** → `Decorator`。
4. **多个子节点，选择/协调执行顺序或并发** → `Control`。

其他规则：

- `#[derive(BTNode)]` 只生成 `NodeManifest`、`Default` 与 `FromPortValues`，**不会**实现 `Node`，因此仍需手写 `fn kind(&self) -> NodeKind`；其返回值必须与 `#[node(kind = "...")]` 一致（`"action"` ↔ `NodeKind::Action`、`"condition"` ↔ `Condition`、`"decorator"` ↔ `Decorator`、`"control"` ↔ `Control`）。
- 简易注册辅助函数会替你选择类别：`register_simple_action` / `action_fn` → `Action`；`register_simple_condition` / `condition_fn` → `Condition`；`register_simple_decorator` / `decorator_fn` → `Decorator`。`FnNode::new(kind, ...)` 可接受任意类别；对 `Decorator`/`Control` 的闭包节点，tick 闭包必须自行调用 `ctx.tick_child(...)`，默认 `halt` 对 `Decorator` halt 一个子节点、对 `Control` halt 全部子节点。
- `Action`/`Condition` 是叶子类别（0 子节点）；`Decorator` 必须恰好 1 个子节点；`Control` 默认至少 1 个子节点。更严格的 `Control` 子节点数需覆盖 `validate_children`（例如 `IfThenElse` 为 2 或 3、`Finally` 恰好 2、`SwitchN` 为 N+1）。
- 分类标记 trait（`ControlNode`、`DecoratorNode`、`LeafNode`、`ActionNode`、`ConditionNode`）是可选约定，必须与 `Node::kind()` 和 manifest 的 `kind` 一致，不能替代 `Node::kind()`。
- `WasEntryUpdated` 在本 crate 中注册为 `NodeKind::Action`（虽然返回 `Success`/`Failure`）；`ScriptConditionNode` 使用 `Condition`，`PreconditionNode` 使用 `Decorator`。
- 除非确实需要建模异步谓词，`NodeKind::Condition` 不应返回 `Running`；若确实需要，请明确文档说明并按 action 的标准实现 `halt`。

### 4.2 宏派生节点（推荐）

```rust
#[derive(BTNode)]
#[node(name = "ReadBattery", kind = "condition", description = "读取电量并判断阈值")]
struct ReadBattery {
    #[port(input)]
    threshold: Input<i64>,
    #[port(input, required = false, default = "100")]
    max_level: Input<i64>,
    #[port(output)]
    ok: Output<bool>,
}
```

- `kind` 可取 `action`、`condition`、`decorator`、`control`。
- `Input<T>`：`get(ctx)`（必填，缺失报错）、`get_optional(ctx)`；可用 `.optional()` / `.with_default(...)` 配置。
- `Output<T>` / `InOut<T>`：`set(ctx, value)` 写入黑板并发出 `BlackboardChanged` 观察者事件；`InOut<T>::modify(ctx, |value| ...)` 读取（或使用默认值）→ 闭包原地修改 → 写回并发事件。
- 标量端口（`i32`/`i64`/`u64`/`usize`/`f64`/`bool`/`String`）在 XML/配置/端口解析阶段支持字面量
  与 `{key}` 黑板指针；子树端口映射中 `=`/`{=}` 表示映射到同名端口。
- `#[port(input|inout, default = "...")]` 的默认值也可以是黑板指针：`default = "{point}"` 在端口未显式提供时读取黑板键 `point`，`default = "{=}"` 读取端口同名键；显式端口字面量/指针覆盖默认指针。手写节点可通过清单 `PortManifest::default_value("{key}")` + `configure_input` 使用相同规则。
- 自定义类型可派生或实现 `PortValue`（`from_port_str` / `to_port_str`）配合
  `PortManifest::convertible::<T>` 使用。
- 通过 `Factory::register_ports::<T>()` 或 `Factory::register::<T>()` 注册，即可从 XML/配置按节点名实例化。

### 4.3 手写 Node 实现（无宏）

```rust
struct AlwaysLog;

impl Node for AlwaysLog {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        println!("tick #{} at {}", ctx.tick_seq(), ctx.full_path());
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}
```

控制/装饰节点可重写 `validate_children(&self, count) -> Result<(), BuildError>` 做结构校验。

### 4.4 闭包/简易节点

```rust
let mut factory = Factory::new();
factory.register_builtins()?;

factory.register_simple_action("IncCounter", |ctx| {
    let current = ctx.blackboard().get(&Key::<i64>::new("counter"))?.unwrap_or(0);
    ctx.blackboard_mut().set(&Key::<i64>::new("counter"), current + 1)?;
    Ok(Status::Success)
})?;

factory.register_simple_condition("IsReady", |ctx| {
    let ready = ctx.blackboard().get(&Key::<bool>::new("ready"))?.unwrap_or(false);
    Ok(if ready { Status::Success } else { Status::Failure })
})?;

factory.register_simple_decorator("InvertStatus", |status, _ctx| {
    Ok(match status {
        Status::Success => Status::Failure,
        Status::Failure => Status::Success,
        other => other,
    })
})?;
```

需要端口（含 `{key}` 指针）时使用 `*_with_ports` + `SimplePorts`：

```rust
const ACTION_PORTS: &[PortManifest] = &[
    PortManifest::convertible::<i32>("delta", PortDirection::Input),
    PortManifest::convertible::<i32>("out", PortDirection::Output),
];

factory.register_simple_action_with_ports(
    NodeManifestInfo::new("Adder", NodeKind::Action, ACTION_PORTS),
    |ctx, ports| {
        let delta: i32 = ports.get(ctx, "delta")?;
        let current = ctx.blackboard().get(&Key::<i32>::new("result"))?.unwrap_or(0);
        ports.set(ctx, "out", current + delta)?;
        Ok(Status::Success)
    },
)?;
```

完整源码：[`crates/playact2/examples/simple_nodes.rs`](../crates/playact2/examples/simple_nodes.rs)

在 `TreeBuilder` 中也可以直接用闭包节点（`FnMut` 可捕获每节点可变状态，无需 `Arc<Mutex>`）：

```rust
let mut tree = TreeBuilder::new().build(
    seq()
        .named("root")
        .child(action_fn("increment", |ctx| {
            let count = ctx.blackboard().get(&Key::<u64>::new("count"))?.unwrap_or(0) + 1;
            ctx.blackboard_mut().set(&Key::<u64>::new("count"), count)?;
            Ok(Status::Success)
        }))
        .child(condition_fn("done", |ctx| {
            let count = ctx.blackboard().get(&Key::<u64>::new("count"))?.unwrap_or(0);
            Ok(if count >= 2 { Status::Success } else { Status::Failure })
        })),
)?;
```

- `action_fn(name, closure)` / `condition_fn(name, closure)` / `decorator_fn(name, closure)`：`decorator_fn` 的闭包接收子节点 `Status`，自动 tick 子节点，默认 halt 会 halt 子节点；
- `FnNode::action` / `FnNode::condition` / `FnNode::new(kind, closure)` 是底层包装，可用 `.with_halt(closure)` 追加自定义 halt；
- 需要从 `Factory`/XML 实例化且每实例独立状态时，在 `register_builder` 闭包中每次构造新的 `FnNode`：
  ```rust
  factory.register_builder(
      NodeManifestInfo::new("Counter", NodeKind::Action, &[]),
      || {
          let mut count = 0u64;
          Ok(Box::new(FnNode::action(move |ctx| {
              count += 1;
              ctx.blackboard_mut().set(&Key::<u64>::new("count"), count)?;
              Ok(Status::Success)
          })) as Box<dyn Node>)
      },
  )?;
  ```
- 运行期 Guard/Hook 闭包：`guard_fn(GuardScope, |ctx| ...)`、`before_tick_fn` / `after_tick_fn` / `after_tick_override_fn` / `after_halt_fn`（返回 `Box<dyn Hook>`），或用 `hook_fn().before_tick(...).after_tick(...).after_halt(...)` 组合；
- 异步闭包节点：`async_action_fn(start, poll, cancel)` 或 `AsyncNodeAdapter::from_fns(start, poll, cancel)`，周期/取消语义与 `AsyncActionNode` 一致。

完整示例：[`crates/playact2/examples/closure_nodes.rs`](../crates/playact2/examples/closure_nodes.rs)（`cargo run -p playact2 --example closure_nodes`）。

### 4.5 从定义实例化

```rust
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Sequence")
        .with_child(NodeDef::new("Adder").with_port("delta", "5")),
);
let mut tree = factory.instantiate_tree(&def)?;

// 注入时钟/执行器/观察者/黑板：
let mut tree = factory.instantiate_tree_with(&def, |builder| {
    builder
        .with_clock(Box::new(clock.clone()))
        .with_observer(Box::new(my_observer))
        .with_blackboard(bb)
})?;
```

`Factory` 还提供：

- `register_ports_as::<T>("CustomName")`：自定义注册名；
- `register_builder(manifest, || Ok(Box::new(node)))`：完全自定义实例化；
- `registered_names()` / `manifest(name)` / `unregister(name)`：注册表查询与注销；
- `add_node_substitution` / `add_node_type_substitution` / `clear_node_substitutions`：节点替换规则；
- `register_tree_definition` / `tree_definition` / `tree_definition_ids` / `unregister_tree_definition`：
  运行期子树定义注册；`set_runtime_subtree_remapping(true)` 启用端口重映射，`set_strict_subtree_ports(true)`
  校验模型必填端口。

## 5. 运行时能力

完整源码：[`crates/playact2/examples/runtime_features.rs`](../crates/playact2/examples/runtime_features.rs)

### 5.1 tick / halt 与黑板操作

```rust
let state = tree.tick_once()?;          // 单次 tick，返回根节点 NodeState
tree.halt()?;                           // 中止整棵树
tree.halt_node(node_id)?;               // 中止指定节点及其子树
let seq = tree.tick_seq();              // 已执行的 tick 序号
tree.set_blackboard(&Key::<i32>::new("x"), 1)?; // 写入并发出黑板事件
tree.unset_blackboard("x");             // 删除条目并发出 Removed 事件
```

`Tree` 还提供 `tick_until_complete`、`remove_blackboard`、`copy_blackboard_entry`、
`clear_blackboard`、`last_tick_duration`。

黑板条目订阅（覆盖所有写入路径，包括 `blackboard_mut()`）：

```rust
let _sub = tree.blackboard().subscribe_key(&Key::<i32>::new("hp"), |value| {
    println!("hp updated: {value:?}");
});
```

受控黑板写入：`Tree::blackboard_mut()` 与 `NodeContext::blackboard_mut()` 返回 `BlackboardMut<'_>` 守卫：

```rust
let mut bb: BlackboardMut<'_> = tree.blackboard_mut();
let current = bb.get(&Key::<i32>::new("hp"))?; // 通过 Deref<Target = Blackboard> 读取
bb.set(&Key::<i32>::new("hp"), 4)?;            // 发出一次 BlackboardChanged(Written) 事件
bb.unset("hp");                                 // 条目存在时发出一次 BlackboardChanged(Removed) 事件
```

- 通过 `BlackboardMut` 的成功修改（`set`、`set_view`、`remove`、`unset`、`clear`、`copy_entry`）会同步发出恰好一次 `ObserverEvent::BlackboardChanged`（key 统一规范化；类型不匹配与空操作不发事件）。`BlackboardMut` 刻意不实现 `DerefMut`，树/节点代码不存在静默写入路径。
- 端口（`Output`/`InOut::set`）、`SetBlackboard`/`UnsetBlackboard`、脚本写入、monitor 在线编辑，以及 `Tree::set_blackboard` / `remove_blackboard` / `unset_blackboard` / `copy_blackboard_entry` / `clear_blackboard` / `restore_blackboard` 都走这同一个守卫。
- 独立黑板与自定义 `NodeContext` 实现可使用 `BlackboardMut::untracked(&mut blackboard)`（不发观察者事件）或 `BlackboardMut::tracked(&mut blackboard, &mut observers, clock.as_ref(), started_at)`。
- 不要通过 `NodeContext::notify` 手动发送 `BlackboardChanged`：守卫写入已经发过一次，手动通知会造成重复事件。`Blackboard::subscribe_entry` / `subscribe_key` 监听器仍会对所有守卫写入触发。

### 5.2 观察者与引擎时钟元数据

```rust
struct AuditObserver {
    events: Vec<String>,
}

impl Observer for AuditObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        self.events.push(format!("{event:?}"));
    }

    fn on_event_with_meta(&mut self, event: &ObserverEvent, meta: &EventMeta) {
        if let ObserverEvent::NodeStateChanged(change) = event {
            self.events.push(format!(
                "node {} {:?} -> {:?} at {:?}",
                change.node.raw(),
                change.old,
                change.new,
                meta.elapsed
            ));
        }
        if let ObserverEvent::TreeTickFinished { sequence, root_state } = event {
            println!(
                "tick {sequence} finished: {root_state:?}, duration={:?}",
                meta.tick_duration.unwrap_or_default()
            );
        }
    }

    fn on_tree_snapshot(&mut self, snapshot: &TreeSnapshot) {
        println!("tree has {} nodes", snapshot.nodes.len());
    }
}
```

- `EventMeta { timestamp, elapsed, tick_duration }` 由注入时钟生成；`TreeTickFinished` 携带根 tick 耗时。
- `TreeBuilder::with_observer` 可多次调用；`Tree::add_observer` / `remove_observer` 支持运行期追加与移除。
- `on_event` 仍兼容旧实现；`on_event_with_meta` 默认转发到 `on_event`。
- `ObserverEvent::BlackboardChanged(BlackboardChange { key, kind })` 由受控黑板写入自动发出（见 5.1）：`kind` 为 `Written(ValueView)` 或 `Removed`；key 规范化（`@key` → `key`）；失败或空操作不发事件；所有写入路径共享这一发射点。
- `Observer::on_tree_structure(&TreeMetadataSnapshot)` 在建树、运行期 `add_observer` 与 `broadcast_tree_snapshot` 时接收静态结构元数据（树 ID、每个节点的 `registration_name`、原始 `ports`、`children`）；`Tree::tree_metadata_snapshot()` 提供相同数据。可与 `TreeSnapshot`/事件结合用于实时 XML 或工具；`playact2-runtime-xml` crate 提供 `RuntimeXmlObserver`（`render_xml()` 输出带 `_state`/`_id` 属性的行为树风格实时 XML，`tree_definition()` / `render_definition_xml()` 输出可加载 XML）。
- `Observer::wants_port_values()` / `on_port_values(&TreePortValuesSnapshot)` 可按需开启端口解析值采集：每个 tick 通过 `Input`/`Output`/`InOut` 实际读写的强类型结果记录为 `ResolvedPortValue { node, port, key, direction, type_name, value, source, tick_seq }`。默认关闭（没有观察者返回 `true` 时不做克隆/分配）；`port` 是逻辑端口声明名（指针重映射后仍保留），`key` 是实际绑定的黑板 key，`source` 为 `Blackboard` / `Default` / `Written`；同一 `(node, port)` 记录本 tick 最后一次读写结果，错误 tick 路径也会回调。
- `Observer::on_blackboard_snapshot(&BlackboardSnapshot)` 在建树、运行期 `add_observer` 与 `broadcast_tree_snapshot` 时接收当前黑板快照；`Observer::on_script_breakpoint(node, line, column)` 接收脚本检查点（默认空实现，返回 `Err` 会中止脚本；`MonitorObserver` 用它实现 `script_line` 断点暂停）。`NodeContext::script_breakpoint(line, column)` 为默认空实现，供脚本适配器上报行检查点。

### 5.3 运行期 Guard / Hook

```rust
struct SkipWhenPaused;
impl Guard for SkipWhenPaused {
    fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        let paused = ctx
            .blackboard()
            .get(&Key::<bool>::new("paused"))?
            .unwrap_or(false);
        Ok(if paused { GuardOutcome::Skip } else { GuardOutcome::Continue })
    }
}

struct SuccessOverride;
impl Hook for SuccessOverride {
    fn after_tick_with_duration(
        &mut self,
        _ctx: &mut dyn NodeContext,
        status: Status,
        duration: std::time::Duration,
    ) -> Result<Option<Status>, NodeError> {
        println!("node took {duration:?}");
        Ok(Some(if status == Status::Failure { Status::Success } else { status }))
    }
}

let guard_id = tree.add_guard_with_id(root, Box::new(SkipWhenPaused))?;
let hook_id = tree.add_hook_with_id(root, Box::new(SuccessOverride))?;
tree.remove_guard(root, guard_id)?;
tree.remove_hook(root, hook_id)?;
```

- `GuardOutcome::{Continue, Skip, Failure, Success}`；`GuardScope::{Always, ActivationOnly}`。
- `Hook` 回调：`before_tick`、`after_tick`、`after_tick_override`、`after_tick_with_duration`、`after_halt`。
- 构建期还可用 `NodeBuilder::with_guard(...)` / `with_hook(...)`；`clear_guards` / `clear_hooks` 批量清理。

#### 生命周期钩子用法（`onStart` / `onRunning` / `onSuccess` / `onFailure` / `onHalted`）

`playact2` 有意不在 `Node` 或 `HookFn` 上增加独立的 `on_*` 方法；正交的 `Guard` / `Hook` 原语已经覆盖这些生命周期点（脚本层也提供对应属性）：

| 上游概念 | 代码层写法 | 说明 |
|---|---|---|
| `onStart` | `guard_fn(GuardScope::ActivationOnly, \|_ctx\| { /* 副作用 */ Ok(GuardOutcome::Continue) })` | 仅在节点原本不是 `Running` 的新激活执行一次；位于更早的 guard 之后、`before_tick` / `tick` 之前；更早的 guard 短路时不会执行。脚本等价：`_onStart`。 |
| `onRunning`（每 tick 返回 `Running`） | `.after_tick(\|_ctx, status\| if status == Status::Running { /* ... */ Ok(()) } else { Ok(()) })` | 每次 `node.tick()` 返回 `Running` 后执行。 |
| `onRunning`（每 tick 检查，含 tick 前） | `guard_fn(GuardScope::Always, ...)` | 脚本等价：`_while`；运行中返回 `Skip` 会 halt 节点并触发 `after_halt` / `_onHalted`。 |
| 进入 `Running` 状态 | `Tree::subscribe_status_change` 或 `ObserverEvent::NodeStateChanged` | 只在状态变化时触发（例如 `Idle -> Running`），不是每个 running tick 都触发。 |
| `onSuccess` / `onFailure` | `.after_tick(\|_ctx, status\| match status { Status::Success => ..., Status::Failure => ..., _ => ... })` | 也覆盖 guard 短路产生的 `Success` / `Failure`；脚本等价：`_onSuccess` / `_onFailure` / `_post`。 |
| `onHalted` | `.after_halt(\|_ctx\| ...)` | 运行中的节点成功 halt 后执行；脚本等价：`_onHalted`。 |
| tick 后覆盖 / 耗时 | `after_tick_override` / `after_tick_with_duration` | 状态覆盖与 tick 耗时上报。 |

```rust
use playact2::*;

let guard = guard_fn(GuardScope::ActivationOnly, |_ctx| {
    // onStart：每次激活一次，且其他 guard 通过后执行
    Ok(GuardOutcome::Continue)
});
let hook = hook_fn()
    .after_tick(|_ctx, status| {
        match status {
            Status::Running => { /* onRunning：每 tick 返回 Running 后 */ }
            Status::Success => { /* onSuccess */ }
            Status::Failure => { /* onFailure */ }
            Status::Skipped => {}
        }
        Ok(())
    })
    .after_halt(|_ctx| {
        // onHalted
        Ok(())
    });

let tree = TreeBuilder::new().build(
    node(MyNode::new())
        .with_guard(guard)
        .with_hook(Box::new(hook)),
)?;
```

执行顺序：`Guard` 先于 `Hook::before_tick`；`Hook::after_tick` 在 `node.tick()` 之后（或 guard 短路返回 `Success` / `Failure` 之后）执行；`after_halt` 在成功 halt 后执行；guard 返回 `Skip` 时不执行 `after_tick` hooks。上游 4.11 没有独立的 `_onRunning` XML 属性：每 tick 条件用 `_while`，运行回调使用 Rust hook。

### 5.4 逐节点订阅与 tick 监控

```rust
let subscription = tree.subscribe_status_change(child_id, |change, meta| {
    println!(
        "node {}: {:?} -> {:?} (+{:?})",
        change.node.raw(),
        change.old,
        change.new,
        meta.elapsed
    );
})?;
// subscription.cancel() 或 drop(subscription) 后不再触发

tree.set_tick_monitor_callback(child_id, |info: &TickMonitorInfo| {
    println!(
        "node {} ticked {:?} in {:?}",
        info.node.raw(),
        info.status,
        info.duration
    );
})?;
```

### 5.5 快照、访问器与备份恢复

```rust
let tree_snapshot = tree.tree_snapshot();
let bb_snapshot = tree.blackboard_snapshot();
tree.apply_visitor(|node| {
    println!("{} {:?} -> {:?}", node.full_path, node.kind, node.state);
});

let backup = tree.blackboard_backup();
tree.set_blackboard(&Key::<i32>::new("x"), 99)?;
tree.restore_blackboard(&backup); // 按 key 顺序通知观察者
```

### 5.6 可中断 sleep / 唤醒信号 / 注入时钟

```rust
let signal = tree.wake_up_signal();
std::thread::spawn(move || {
    std::thread::sleep(std::time::Duration::from_millis(10));
    signal.emit();
});
let woken = tree.sleep(std::time::Duration::from_secs(1)); // true=收到信号，false=超时
assert!(woken);
```

```rust
let clock = ManualClock::new();
let mut tree = TreeBuilder::new()
    .with_clock(Box::new(clock.clone()))
    .build(sleep(50))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
clock.advance(std::time::Duration::from_millis(50));
assert_eq!(tree.tick_once()?, NodeState::Success);
```

- 还可注入 `ManualExecutor`/自定义 `Executor`；`AsyncNodeAdapter` 把 `AsyncActionNode`
  包装为普通 `Node`（见 [async-adapter.zh-CN.md](design/async-adapter.zh-CN.md)）。
- `Tree::emit_wake_up_signal()` 可直接唤醒；预发信号会被下一次 `sleep` 立即消费。

## 6. 组合节点（Control）使用示例

完整可运行源码：[`crates/playact2/examples/composite_nodes.rs`](../crates/playact2/examples/composite_nodes.rs)

### 6.1 Sequence / Fallback

```rust
// 全部成功才成功；遇失败立即停止并返回 Failure
let tree = seq()
    .named("root")
    .child(node(LoadConfig))
    .child(node(Connect))
    .child(node(StartService));

// 依次尝试，直到某个子节点成功；全部失败才 Failure
let tree = fallback()
    .named("connect")
    .child(node(TryPrimaryServer))
    .child(node(TryBackupServer))
    .child(node(UseOfflineMode));
```

### 6.2 ReactiveSequence / ReactiveFallback

```rust
// 每个 tick 从头重新求值条件；条件失败会 halt 之前处于 Running 的后续子节点
let tree = reactive_seq()
    .named("safe_move")
    .child(node(BatteryOK))
    .child(node(MoveBase));

// 每个 tick 重新选择第一个成功/运行的分支（适合紧急中断优先级）
let tree = reactive_fallback()
    .named("behavior")
    .child(node(EmergencyStop))
    .child(node(AvoidObstacle))
    .child(node(FollowPath));
```

与普通 `Sequence` 的差异：`Sequence` 中已成功的条件不会在后续 tick 重复执行；
`ReactiveSequence` 每个 tick 都重新检查。

### 6.3 Parallel / ParallelAll

```rust
// success_count/failure_count 支持负索引：-1 表示全部子节点数
// 任意 2 个子节点成功即成功；失败阈值 2
let tree = parallel(2, 2)
    .named("parallel")
    .child(node(CheckSensorA))
    .child(node(CheckSensorB))
    .child(node(CheckSensorC));

// 等待所有子节点结束，再按最大失败数判定
let tree = parallel_all(1)
    .named("load_all")
    .child(node(LoadA))
    .child(node(LoadB));
```

### 6.4 Switch2..Switch6 / IfThenElse / WhileDoElse

```rust
// Switch2 需要 3 个子节点，顺序固定为：case_1 分支、case_2 分支、default 分支。
// switch2() 构建器读取默认黑板键 `variable`、`case_1`、`case_2`（均为 String）。
let mut bb = Blackboard::new();
bb.set(&Key::<String>::new("case_1"), "manual".into())?;
bb.set(&Key::<String>::new("case_2"), "auto".into())?;
bb.set(&Key::<String>::new("variable"), "auto".into())?;
let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(
        switch2()
            .named("mode_switch")
            .child(node(RunManualMode))
            .child(node(RunAutoMode))
            .child(node(RunDefaultMode)),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// 自定义端口：使用 TreeDefinition/NodeDef 或 XML；子节点顺序为 case_1..case_N、default。
let mut factory = Factory::new();
factory.register_builtins()?;
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Switch3")
        .with_port("variable", "{mode}")
        .with_port("case_1", "alpha")
        .with_port("case_2", "beta")
        .with_port("case_3", "gamma")
        .with_child(NodeDef::new("AlwaysFailure")) // case_1
        .with_child(NodeDef::new("AlwaysSuccess")) // case_2
        .with_child(NodeDef::new("AlwaysFailure")) // case_3
        .with_child(NodeDef::new("AlwaysFailure")), // default
);
let mut bb = Blackboard::new();
bb.set(&Key::<String>::new("mode"), "beta".into())?;
let mut tree = factory.instantiate_tree_with(&def, |b| b.with_blackboard(bb))?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// 枚举名通过工厂 EnumTable 比较；ScriptEnums 实现了该 trait。
// （`factory.register_script_nodes(Some(enums))` 也会自动设置该枚举表。）
use std::sync::Arc;
use playact2_script::ScriptEnums;
let enums = Arc::new(
    ScriptEnums::new()
        .with_enum("MANUAL", 1)
        .with_enum("AUTO", 2),
);
factory.set_enum_table(Arc::clone(&enums));
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Switch2")
        .with_port("variable", "AUTO") // 枚举名 -> 2
        .with_port("case_1", "MANUAL")
        .with_port("case_2", "2") // 数字字符串 -> 2
        .with_child(NodeDef::new("AlwaysFailure"))
        .with_child(NodeDef::new("AlwaysSuccess"))
        .with_child(NodeDef::new("AlwaysFailure")),
);
let mut tree = factory.instantiate_tree(&def)?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// 等价 XML：
// <Switch2 variable="AUTO" case_1="MANUAL" case_2="2">
//   <AlwaysFailure/><AlwaysSuccess/><AlwaysFailure/>
// </Switch2>
// 直接构造并绑定节点级枚举表：
// let switch = Switch2::from_port_values(&[
//     PortValueDef { port: "variable".into(), value: "AUTO".into() },
//     PortValueDef { port: "case_1".into(), value: "2".into() },
// ])?.with_enums(Arc::clone(&enums));

// IfThenElse：2 或 3 个子节点（condition, then, [else]）
let tree = if_then_else()
    .named("choose")
    .child(node(IsAuthenticated))
    .child(node(ShowDashboard))
    .child(node(ShowLogin));

// WhileDoElse：每 tick 先重新求值 condition，再执行 do 或 else 分支
let tree = while_do_else()
    .named("loop_guard")
    .child(node(HasWork))
    .child(node(ProcessOne))
    .child(node(GoIdle));
```

`Switch3`..`Switch6` 对应 `case_1`..`case_N`，均支持 `switch3()`..`switch6()` 构建器、`NodeDef`/XML 按名字实例化，以及 `SwitchN::from_port_values(...).with_enums(...)`。
`SwitchN` 比较还可在工厂设置枚举表后解析已注册的枚举名（`Factory::set_enum_table`，或 `playact2-script` 的 `ScriptFactoryExt` 传入 `ScriptEnums` 时自动设置）。
完整的 Rust 与 XML 示例（包括 `switch4()`..`switch6()`）见 [`docs/design/extra-control-nodes.zh-CN.md`](design/extra-control-nodes.zh-CN.md#switch2--switch6)。

### 6.5 TryCatch / Finally / SequenceWithMemory / Async 节点

```rust
// TryCatch：前 N-1 个子节点按 Sequence 执行，任一失败时执行最后一个 catch 子节点，整体返回 Failure
let tree = try_catch(false)
    .named("guarded")
    .child(node(ChargeCard))
    .child(node(ShipOrder))
    .child(node(RefundAndNotify));

// Finally：先执行主节点（第 1 个子节点），无论成功/失败都执行清理节点（第 2 个）
let tree = finally()
    .named("resource_guard")
    .child(node(DoWork))
    .child(node(ReleaseResource));

// 带记忆顺序：失败后保留当前子节点索引，下次 tick 从失败处继续
let tree = sequence_with_memory()
    .named("retryable_pipeline")
    .child(node(Step1))
    .child(node(Step2));

// AsyncSequence / AsyncFallback：同步完成的子节点完成后逐 tick 让出
let tree = async_sequence()
    .named("cooperative_sequence")
    .child(node(LongTask))
    .child(node(NextTask));

let tree = async_fallback()
    .named("cooperative_fallback")
    .child(node(CheckPrimary))
    .child(node(CheckBackup));

// 端口也可通过 NodeDef/XML 设置，例如 max_failures / catch_on_halt / halt_timeout_msec：
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("TryCatch")
        .with_port("catch_on_halt", "true")
        .with_child(NodeDef::new("AlwaysSuccess"))
        .with_child(NodeDef::new("AlwaysFailure"))
        .with_child(NodeDef::new("AlwaysSuccess")),
);
```

```xml
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence>
      <ParallelAll max_failures="1">
        <AlwaysSuccess/>
        <AlwaysFailure/>
      </ParallelAll>
      <TryCatch catch_on_halt="true">
        <AlwaysSuccess/>
        <AlwaysFailure/>
        <AlwaysSuccess/>
      </TryCatch>
      <Finally halt_timeout_msec="50">
        <AlwaysSuccess/>
        <AlwaysSuccess/>
      </Finally>
      <SequenceWithMemory>
        <AlwaysSuccess/>
        <AlwaysFailure/>
      </SequenceWithMemory>
      <AsyncSequence>
        <AlwaysSuccess/>
        <AlwaysSuccess/>
      </AsyncSequence>
    </Sequence>
  </BehaviorTree>
</root>
```

- `ParallelAll`：`max_failures` 支持字面量或 `{key}` 指针；子节点数量小于阈值时 tick 返回 `NodeError`。
- `TryCatch`：至少 2 个子节点；前 N-1 个为 try 序列、最后一个为 catch；`catch_on_halt = true` 时在 try 阶段被 halt 会执行一次 catch 子节点。
- `Finally`：`halt_timeout_msec` 支持字面量或 `{key}` 指针。调用 `halt()` 时清理块先 tick 一次；当 `halt_timeout_msec > 10` 时每 10ms 再 tick 直到完成或超时，随后 halt 未完成的清理块。
- `SequenceWithMemory`：`SequenceStar` 为上游兼容别名（Rust 构建器 `sequence_with_memory()`，XML/NodeDef 使用 `SequenceWithMemory` 或 `SequenceStar`；`halt()` 保留记忆的子节点索引）。
- `AsyncSequence`/`AsyncFallback`：Rust 构建器 `async_sequence()`/`async_fallback()`，或 `Sequence::new().with_async(true)`/`Fallback::new().with_async(true)`；让出时会发出树级唤醒信号，可唤醒阻塞在 `tree.sleep(...)` 的宿主。

### 6.6 ManualSelector（无头选择节点）

```rust
// 字面量选择：从 0 开始的子节点索引，或 SUCCESS/FAILURE/RUNNING/SKIPPED。
let mut tree = TreeBuilder::new()
    .build(
        manual_selector(false, "1")
            .named("pick")
            .child(node(AlwaysFailure::new()))
            .child(node(AlwaysSuccess::new())),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// 通过 NodeDef/Factory 使用黑板指针（等价 XML 见下方）。
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("ManualSelector")
        .with_port("selection", "{choice}") // 或字面量 "0"/"SUCCESS"
        .with_port("repeat_last_selection", "false")
        .with_child(NodeDef::new("AlwaysFailure"))
        .with_child(NodeDef::new("AlwaysSuccess")),
);
let mut bb = Blackboard::new();
bb.set(&Key::<i64>::new("choice"), 1)?;
let mut tree = factory.instantiate_tree_with(&def, |b| b.with_blackboard(bb))?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// 直接构造 Rust 节点：直接绑定黑板键。
let pick = ManualSelector::new(false).with_selection_key("choice");
```

```xml
<ManualSelector selection="{choice}" repeat_last_selection="false">
  <AlwaysFailure/>
  <AlwaysSuccess/>
</ManualSelector>
```

`selection` 支持子节点索引、`SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED` 或 `{key}` 黑板指针；
切换选择会中止旧的运行中子节点；`repeat_last_selection = true` 复用上次选择。

## 7. 装饰节点（Decorator）与 Loop 使用示例

完整可运行源码：[`crates/playact2/examples/decorator_nodes.rs`](../crates/playact2/examples/decorator_nodes.rs)

### 7.1 结果装饰与重复

```rust
// Inverter：Success <-> Failure，Running/Skipped 原样传递
let mut tree = TreeBuilder::new().build(inverter().child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Failure);

// ForceSuccess / ForceFailure：完成态强制转换
let mut tree = TreeBuilder::new().build(force_success().child(always_failure()))?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// Repeat：同一 tick 内重复执行子节点直到 num_cycles 次成功
let tree = repeat(3).child(node(Work));

// RetryUntilSuccessful：失败后重试直到成功或尝试耗尽
let tree = retry_until_successful(5).child(node(AccessNetwork));

// RunOnce：首次完成后记住结果；then_skip=true 后续 Skipped，false 重放原结果
let tree = run_once(true).child(node(Initialize));
```

### 7.2 Timeout / Delay（基于注入 Clock）

```rust
let clock = ManualClock::new();
let mut tree = TreeBuilder::new()
    .with_clock(Box::new(clock.clone()))
    .build(timeout(50).child(node(ForeverRunning)))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
clock.advance(Duration::from_millis(50));
assert_eq!(tree.tick_once()?, NodeState::Failure); // 超时并 halt 子节点

let clock = ManualClock::new();
let mut tree = TreeBuilder::new()
    .with_clock(Box::new(clock.clone()))
    .build(delay(30).child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Running);
clock.advance(Duration::from_millis(30));
assert_eq!(tree.tick_once()?, NodeState::Success);
```

### 7.3 SkipUnlessUpdated / WaitValueUpdate

```rust
// 只有黑板条目自上次 tick 后发生过写入才执行子节点；否则返回 Skipped
let mut tree = TreeBuilder::new()
    .build(skip_unless_updated("config").child(node(ReloadConfig)))?;
tree.tick_once()?; // 初始未更新 -> Skipped
tree.set_blackboard(&Key::<i32>::new("config"), 2)?;
tree.tick_once()?; // 更新后 -> 执行子节点
```

```rust
// 等待条目更新（返回 Running），更新后执行子节点
let mut tree = TreeBuilder::new()
    .build(wait_value_update("job_ready").child(node(SubmitResult)))?;
```

### 7.4 Loop 节点族

```rust
let mut factory = Factory::new();
factory.register_builtins()?;
factory.register_simple_action("OnValue", |ctx| {
    let value = ctx.blackboard().get(&Key::<i32>::new("val"))?.unwrap_or(0);
    println!("loop value: {value}");
    Ok(Status::Success)
})?;
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("LoopInt")
        .with_port("queue", "1;2;3")
        .with_port("value", "{val}")
        .with_child(NodeDef::new("OnValue")),
);
let mut tree = factory.instantiate_tree(&def)?;
assert_eq!(tree.tick_once()?, NodeState::Running); // 第一次 tick 输出首个元素
assert_eq!(tree.tick_until_complete()?, NodeState::Success);
```

- `LoopInt` / `LoopDouble` / `LoopString` / `LoopBool` 的 `queue` 可以是静态分号队列、
  黑板 `Vec<T>` 或 `SharedQueue<T>`；`value` 写入当前元素黑板 key。
- 支持 `if_empty` 端口（默认 `SUCCESS`），可接受 `{key}` 指针。
- 自定义元素类型：`LoopNode<T>` 对任意 `T: PortValue` 提供相同端口与语义；用自定义名注册
  （如 `factory.register_ports_as::<LoopNode<Pose>>("LoopPose")?`）后即可在 `NodeDef`/XML 中使用。

### 7.5 黑板/标量参数指针

内置节点的标量参数（如 `Sleep.msec`、`Delay.delay_msec`、`Repeat.num_cycles`、
`Timeout.msec`、`Parallel.success_count`/`failure_count`、`RunOnce.then_skip`、
`Finally.halt_timeout_msec` 等）均支持 `{key}` 黑板指针：

```rust
let mut bb = Blackboard::new();
bb.set(&Key::<u64>::new("nap"), 50)?;
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Sleep").with_port("msec", "{nap}"),
);
```

## 8. 动作、条件、黑板与队列节点

### 8.1 黑板动作与更新检测

```rust
let mut tree = TreeBuilder::new()
    .build(
        seq()
            .child(set_blackboard("status", "running"))
            .child(was_entry_updated("status"))
            .child(unset_blackboard("status")),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

- `SetBlackboard` / `UnsetBlackboard` 写入/复制或删除条目（字面量写入在目标不存在时创建 `String` 条目，目标已存在时按目标类型解析）；其受控写入会自动发出观察者事件。
- `WasEntryUpdated` 是叶子动作（无子节点）：条目相对上一次 tick 有更新时返回 `Success`，否则返回 `Failure`。
- 完整端口与语义见[内置节点参考](builtin-nodes.zh-CN.md#setblackboard--unsetblackboard--wasentryupdated)。
- 每次成功的黑板修改——包括 `blackboard_mut()` 守卫方法、端口、`SetBlackboard`/`UnsetBlackboard`、脚本写入、monitor 在线编辑，以及 `Tree::set_blackboard` / `remove_blackboard` / `unset_blackboard` / `copy_blackboard_entry` / `clear_blackboard` / `restore_blackboard`——都会发出 `BlackboardChanged`。

### 8.2 共享队列节点

```rust
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use playact2::*;

let mut bb = Blackboard::new();
bb.set(
    &Key::<SharedQueue<i32>>::new("q"),
    Arc::new(Mutex::new(VecDeque::from(vec![10, 20, 30]))),
)?;
let pop = PopFromQueue::<i32>::from_port_values(&[
    PortValueDef { port: "queue".into(), value: "{q}".into() },
    PortValueDef { port: "popped_item".into(), value: "{item}".into() },
])?;
let mut tree = TreeBuilder::new().with_blackboard(bb).build(node(pop))?;
assert_eq!(tree.tick_once()?, NodeState::Success);
assert_eq!(tree.blackboard().get(&Key::<i32>::new("item"))?, Some(10));
```

- `PopFromQueue<T>`：弹出队首写入输出端口；队列为空/缺失返回 `Failure`。
- `QueueSize<T>`：读取队列长度写入 `size`（`i32`）。
- `ConsumeQueue<T>`：循环弹出并 tick 子节点直到队列耗尽（子节点 Running 时暂停）。
- 可在 `Factory` 中使用 `register_ports_as::<PopFromQueue<Pose2D>>("PopPose")` 自定义注册名；
  详见 [queue-nodes.zh-CN.md](design/queue-nodes.zh-CN.md) 与 [loop-nodes.zh-CN.md](design/loop-nodes.zh-CN.md)。

## 9. XML 加载与写出

完整源码：[`crates/playact2-xml/examples/load_tree.rs`](../crates/playact2-xml/examples/load_tree.rs)；
规则细节见 [`docs/design/xml-loader.zh-CN.md`](design/xml-loader.zh-CN.md)。

```xml
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <SubTree ID="Init" target="{mission_target}"/>
      <MoveTo name="move" target="{mission_target}" done="{arrived}"/>
    </Sequence>
  </BehaviorTree>

  <BehaviorTree ID="Init">
    <SetBlackboard value="north gate" output_key="mission_target"/>
  </BehaviorTree>
</root>
```

```rust
use playact2::TreeLoader;
use playact2_xml::{XmlLoader, XmlWriter};

let loader = XmlLoader::new();
let def = loader.load(xml_text)?;                       // 单树
let document = loader.load_document(xml_text)?;         // 多树文档（main + subtrees）
let document = XmlLoader::with_base_dir("trees").load_document_file("main.xml")?;

let mut factory = playact2::Factory::new();
factory.register_builtins()?;
document.register_subtrees(&mut factory)?;
let mut tree = factory.instantiate_tree(&document.main)?;

let xml = XmlWriter::new()
    .with_default_namespace("urn:playact2:example")
    .write(&document.main)?;
```

支持要点：

- `PLAYACT_format="1"` 校验、XML 默认/前缀命名空间、`_description`/`_fullpath`/`_uid` 等元数据属性忽略。
- `<include path="..."/>` 默认按所在文件目录解析；可插拔 `IncludeResolver` 支持远程/自定义来源。
- `<SubTree ID="Sub" port="{x}">` 端口重映射在加载期展开。
- `<TreeNodesModel>` 模型解析：`loader.load_models(xml)` / `load_models_file(path)`；
  写出 `XmlWriter::write_node_models` 或 `write_nodes_model_xml`。
- 可插拔校验：`XmlLoader::with_validator(...)`；严格必填端口：`with_strict_subtree_ports()`；
  脚本条件属性：`with_script_conditions()`。
- 与上游官方示例兼容的 opt-in 选项（默认保持严格报错）：
  - `with_anonymous_trees()`：省略 `<BehaviorTree ID>` 时自动命名 `BehaviorTree_0`…；
  - `with_main_tree(id)`：XML 未声明 `main_tree_to_execute` 时指定主树；
  - `with_runtime_subtrees()`：未定义 `<SubTree>` 保留为 `SubTreeRef`，由 `Factory::register_tree_definition`
    在实例化期解析。
- 运行期树导出（`write_tree_xml(&tree, &factory, ..)`）：除 `Factory::instantiate_tree` 构建的树外，`TreeBuilder` 构建的树在调用
  `TreeBuilder::named(id)` 后也可导出。`NodeBuilder` 会记录注册名（默认 Rust 短类型名，可用 `with_definition_name` 覆盖）与端口
  （`with_port`）；内置组合器 helper 会自动记录其端口。闭包节点（`action_fn`/`condition_fn`/`decorator_fn`）默认没有注册元数据，
  需要显式提供。
- XML lint：`playact2-lint` 在硬性校验之外提供风格/语义诊断（例如兄弟节点重名、不可达兄弟、`Parallel` 阈值不可能满足、已弃用节点、
  重复/未定义的树与子树、未命名组合节点、冗余单子节点组合节点/双重 `Inverter`）。可作为库（`playact2_lint::lint_xml(xml)` / `Linter`）
  或 CLI（`playact2-lint [--format json] [--deny-warnings] [--disable <rule>] <file.xml>`）使用；规则清单见
  `crates/playact2-lint/README.zh-CN.md`。

## 10. 配置格式（JSON / YAML / TOML / RON）

完整源码：[`crates/playact2-config/examples/load_config.rs`](../crates/playact2-config/examples/load_config.rs)；
规则见 [`docs/design/config-loaders.zh-CN.md`](design/config-loaders.zh-CN.md)。

```json
{
  "id": "Main",
  "root": {
    "type": "Sequence",
    "children": [
      { "subtree": "Init", "name": "init" },
      { "type": "AlwaysSuccess" }
    ]
  },
  "subtrees": [
    {
      "id": "Init",
      "root": {
        "type": "SetBlackboard",
        "ports": { "value": "7", "output_key": "count" }
      }
    }
  ]
}
```

```rust
use playact2_config::{ConfigFormat, ConfigLoader, ConfigWriter};

let loader = ConfigLoader::new(ConfigFormat::Json);
let def = loader.load_text(json_text)?;             // 单树（不能包含 subtrees）
let document = loader.load_document(json_text)?;    // 多树文档
let def = loader.load_file("tree.yaml")?;           // 按扩展名/格式加载

let yaml = ConfigWriter::new(ConfigFormat::Yaml).write_document(&document)?;
```

- `ConfigFormat::{Json, Yaml, Toml, Ron}`，`load_tree_file` / `load_tree_document_file` 按扩展名推断格式。
- 支持端口顺序保留、`subtree` 引用节点、`models`/`metadata`、可插拔 `ConfigValidator`。
- `SetBlackboard` 写入字符串值；用 `Key<String>` 读取（或选择具备类型转换的节点/脚本）。

## 11. 子树（SubTree）使用示例

完整源码：[`crates/playact2-xml/examples/subtree_usage.rs`](../crates/playact2-xml/examples/subtree_usage.rs)

### 11.1 XML 子树 + 端口重映射

```xml
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence>
      <SetBlackboard value="北门" output_key="mission_target"/>
      <SubTree ID="Recon" target="{mission_target}" report="{recon_report}"/>
      <SubTree ID="Assault" target="{mission_target}" report="{assault_report}"/>
    </Sequence>
  </BehaviorTree>

  <BehaviorTree ID="Recon">
    <Scout target="{target}" report="{report}"/>
  </BehaviorTree>

  <BehaviorTree ID="Assault">
    <Sequence>
      <Scout target="{target}" report="{scout_report}"/>
      <Strike target="{target}" report="{report}"/>
    </Sequence>
  </BehaviorTree>
</root>
```

```rust
let document = XmlLoader::new().load_document(xml)?;
let mut factory = Factory::new();
factory.register_builtins()?;
document.register_subtrees(&mut factory)?;
let mut tree = factory.instantiate_tree(&document.main)?;
tree.tick_once()?;
// 子树端口 result 被重映射到父树的 recon_report / assault_report
```

- 展开结果保留 `SubTree` 包装节点边界（路径如 `Sequence/Recon/Scout`），便于监控/统计识别子树。
- 端口重映射在加载期展开：`port="{name}"` 替换子树内 `{port}` 指针；嵌套子树重映射逐层复合。
- `_autoremap` 在 playact2 共享黑板模型下视为恒等映射。
- 共享黑板模型与上游每子树独立黑板的差异见 [xml-loader.zh-CN.md](design/xml-loader.zh-CN.md) 第 5 节。

### 11.2 嵌套子树与逐层端口重映射

完整源码：[`crates/playact2-xml/examples/nested_subtree_usage.rs`](../crates/playact2-xml/examples/nested_subtree_usage.rs)
（`cargo run -p playact2-xml --example nested_subtree_usage`）

```xml
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <TreeNodesModel>
    <SubTree ID="Mission">
      <input_port name="target" default="{mission_target}"/>
      <output_port name="report" default="{mission_report}"/>
    </SubTree>
  </TreeNodesModel>

  <BehaviorTree ID="Main">
    <Sequence>
      <SetBlackboard value="North Gate" output_key="mission_target"/>
      <SubTree ID="Mission"/>
    </Sequence>
  </BehaviorTree>

  <BehaviorTree ID="Mission">
    <Sequence>
      <SubTree ID="Recon" target="{target}" report="{recon_report}"/>
      <SubTree ID="Assault" target="{target}" report="{report}"/>
    </Sequence>
  </BehaviorTree>

  <BehaviorTree ID="Recon">
    <Scout target="{target}" report="{report}"/>
  </BehaviorTree>

  <BehaviorTree ID="Assault">
    <Sequence>
      <Scout target="{target}" report="{scout_report}"/>
      <Strike target="{target}" report="{report}"/>
    </Sequence>
  </BehaviorTree>
</root>
```

```rust
let document = XmlLoader::new().load_document(xml)?;
let mut factory = Factory::new();
factory.register_builtins()?;
document.register_subtrees(&mut factory)?;
let mut tree = factory.instantiate_tree(&document.main)?;
tree.tick_once()?;
```

- `Main` 省略 `Mission` 的端口，由 `<TreeNodesModel>` 默认值把 `target`/`report` 重映射到 `{mission_target}`/`{mission_report}`。
- `Mission` 内部的 `Recon`/`Assault` 再对 `{target}`/`{report}` 重映射，展开时逐层复合：`Assault` 的
  `report="{report}"` 经 `Mission` 落到 `{mission_report}`，而 `{recon_report}`、`{scout_report}` 保持各自局部键。
- 展开结果保留每层 `SubTree` 包装边界，例如 `Sequence/Mission/Sequence/Recon/Scout` 与
  `Sequence/Mission/Sequence/Assault/Sequence/Strike`；示例输出 `recon_report = "Recon complete: North Gate"`、
  `scout_report = "Recon complete: North Gate"`、`mission_report = "Assault complete: North Gate"`。

### 11.3 运行期 `SubTreeRef` 解析（分文件/动态注册）

纯 Rust 代码定义三层嵌套子树、逐层端口重映射与模型默认端口的完整可运行示例：
[`crates/playact2/examples/nested_subtree.rs`](../crates/playact2/examples/nested_subtree.rs)
（`cargo run -p playact2 --example nested_subtree`）。

```rust
let mut factory = Factory::new();
factory.register_builtins()?;
factory.register_tree_definition(sub_tree_def)?;
factory.set_runtime_subtree_remapping(true); // 允许端口重映射
let def = TreeDefinition::new(
    "Main",
    NodeDef::subtree_ref("Sub").with_instance_name("call"),
);
let mut tree = factory.instantiate_tree(&def)?;
```

`XmlLoader::with_runtime_subtrees()` 可将 XML 中未定义的 `<SubTree>` 保留为 `SubTreeRef`，
再配合 `register_tree_definition` 在实例化期解析；详见 [subtree-runtime.zh-CN.md](design/subtree-runtime.zh-CN.md)。

## 12. 脚本引擎与脚本节点

完整源码：[`crates/playact2-script/examples/script_nodes.rs`](../crates/playact2-script/examples/script_nodes.rs)；
语法与兼容细节见 [`docs/design/scripting.zh-CN.md`](design/scripting.zh-CN.md)。

### 12.1 脚本节点

```rust
use std::sync::Arc;
use playact2_script::{ScriptConditionNode, ScriptEnums, ScriptNode};

let enums = Arc::new(
    ScriptEnums::new()
        .with_enum("BATT", 1)
        .with_enum("CONTROLLER", 2),
);

let script = ScriptNode::new("count += 1; let label = \"count=\" + count")?
    .with_enums(Arc::clone(&enums));
let condition = ScriptConditionNode::new("device == BATT")?.with_enums(enums);

let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(seq().child(node(script)).child(node(condition)))?;
tree.tick_once()?;
```

### 12.2 Precondition 与自定义函数

```rust
use playact2_script::{PreconditionNode, ScriptError, ScriptFunctions, ScriptValue};

let functions = Arc::new(ScriptFunctions::new().with_function("double_it", |args| {
    match args {
        [ScriptValue::Int(value)] => value
            .checked_mul(2)
            .map(ScriptValue::Int)
            .ok_or_else(|| ScriptError::Eval("integer overflow".into())),
        _ => Err(ScriptError::Eval("double_it expects one integer".into())),
    }
}));

let precondition = PreconditionNode::new("double_it(2) == 4")?
    .with_functions(Arc::clone(&functions));
let mut tree = TreeBuilder::new()
    .build(node(precondition).child(always_success()))?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

### 12.3 Factory 集成、XML 前后置条件与 TestNode 替换

```rust
use playact2_script::{ScriptEnums, ScriptFactoryExt};

let enums = Arc::new(ScriptEnums::new().with_enum("RED", 1).with_enum("BLUE", 2));
factory.register_script_nodes(Some(Arc::clone(&enums)))?; // Script/ScriptCondition/Precondition/TestNode
factory.set_script_condition_compiler_with_functions(Some(enums), Some(functions));

// XML 中启用 _failureIf/_successIf/_skipIf/_while/_onlyIf/_onStart/_onSuccess/_onFailure/_onHalted/_post：
let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="M">
  <BehaviorTree ID="M">
    <Sequence>
      <AlwaysSuccess _failureIf="x == 0" _onSuccess="let ok = 1"/>
    </Sequence>
  </BehaviorTree>
</root>"#;
let def = playact2_xml::XmlLoader::new().with_script_conditions().load(xml)?;
let mut tree = factory.instantiate_tree(&def)?;
```

TestNode JSON 替换规则（BT.CPP 风格 `TestNodeConfigs` + `SubstitutionRules`）：

```rust
let json = r#"{
  "TestNodeConfigs": {
    "AsyncMock": {
      "async_delay": 2000,
      "return_status": "SUCCESS",
      "post_script": "let msg = \"message SUBSTITUTED\""
    }
  },
  "SubstitutionRules": {
    "set_message": "AsyncMock",
    "mysub/action_*": "DummyAction"
  }
}"#;
factory.load_test_node_substitutions(json)?;
```

- 脚本使用原生 Rhai 语法：`let` 声明新变量，`=`/复合赋值更新已有变量，字符串使用双引号，`if` 表达式替代三元运算符，支持 `//` 与 `/* ... */` 注释，并保留内置辅助函数 `abs`/`min`/`max`/`int`/`double`/`string`。
- 脚本引用的变量会从黑板/环境（含枚举常量）预加载，修改或新增的变量会写回；已存在的黑板条目类型保持不变。
- Rhai 布尔值在 `ScriptValue` 边界映射为 `Int(1)`/`Int(0)`；已有的黑板 `bool` 条目读取为 `0`/`1`，并接受 `0`/`1` 写入。
- 脚本写入通过受控的 `BlackboardMut` 守卫进行，每次成功赋值按赋值顺序立即发出 `BlackboardChanged`；独立使用的 `BlackboardEnv::new(&mut Blackboard)` 仍会为 `take_changes()` 记录变更，脚本节点则使用 `BlackboardEnv::from_guard` / `with_enums_from_guard`。
- `Precondition` 装饰器的 `if`/`else` 端口既支持字面量，也支持 `{key}` 黑板指针：
  指针指向的脚本或状态字符串每 tick 读取（脚本变化时重新解析）；子节点完成后会像上游一样被复位。
  Rust 中可用 `with_condition_key("cond_script")` / `with_else_key("fallback_status")`。

### 12.4 前置/后置条件：XML 配置与 Rust 代码对照

完整语义与实现说明见 [`docs/design/conditions.zh-CN.md`](design/conditions.zh-CN.md)。以下示例使用同一棵
“电量检查与中断状态记录”行为树，分别展示 XML 配置和等价的 Rust 代码。

**1）准备条件编译器与黑板**

```rust
use std::sync::Arc;

use playact2::*;
use playact2_script::ScriptConditionCompiler;
use playact2_xml::XmlLoader;

let mut factory = Factory::new();
factory.register_builtins()?;
factory.set_condition_compiler(Arc::new(ScriptConditionCompiler));
```

**2）XML 配置（需显式开启 `with_script_conditions()`）**

```xml
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence>
      <!-- 激活前跳过；_onStart 只有在未短路时才执行 -->
      <AlwaysSuccess _skipIf="already_done" _onStart="let attempts = 0"/>

      <!-- _while 在运行中每 tick 复查；为假时 halt 并执行 _onHalted -->
      <WaitForBattery _while="battery &gt; 20"
                      _onSuccess="let status = &quot;done&quot;"
                      _onFailure="let status = &quot;failed&quot;"
                      _onHalted="let status = &quot;interrupted&quot;"
                      _post="let completed = true"/>

      <!-- Precondition 装饰器：子节点运行中不重复求值；子节点完成后复位 -->
      <Precondition if="battery &gt; 20" else="SKIPPED">
        <AlwaysSuccess/>
      </Precondition>
    </Sequence>
  </BehaviorTree>
</root>
```

```rust
let xml = r#"<!-- 上面的 XML 内容 -->"#;
let def = XmlLoader::new()
    .with_script_conditions() // 默认关闭以保持向后兼容
    .load(xml)?;
let mut tree = factory.instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))?;
```

**3）Rust 等价写法 A：直接构造 `TreeDefinition` / 端口（与 XML 属性一一对应）**

```rust
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Sequence")
        .with_child(
            NodeDef::new("AlwaysSuccess")
                .with_port("_skipIf", "already_done")
                .with_port("_onStart", "let attempts = 0"),
        )
        .with_child(
            NodeDef::new("WaitForBattery")
                .with_port("_while", "battery > 20")
                .with_port("_onSuccess", "let status = \"done\"")
                .with_port("_onFailure", "let status = \"failed\"")
                .with_port("_onHalted", "let status = \"interrupted\"")
                .with_port("_post", "let completed = true"),
        )
        .with_child(
            NodeDef::new("Precondition")
                .with_port("if", "battery > 20")
                .with_port("else", "SKIPPED")
                .with_child(NodeDef::new("AlwaysSuccess")),
        ),
);
let mut tree = factory.instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))?;
```

`playact2-config` 的 JSON / YAML / TOML / RON 也使用相同的保留端口名，例如 JSON：

```json
{
  "id": "Main",
  "root": {
    "type": "AlwaysSuccess",
    "ports": {
      "_failureIf": "x == 1",
      "_onFailure": "let res = \"failed\"",
      "_post": "count += 1"
    }
  }
}
```

配合 `ConfigLoader::new(ConfigFormat::Json).load_document(json)` 与同一个
`ScriptConditionCompiler` 即可实例化。

**4）Rust 等价写法 B：原生 `Guard` / `Hook`（不依赖脚本引擎）**

```rust
use playact2::{Guard, GuardOutcome, GuardScope, NodeError};

struct BatteryGuard {
    threshold: i64,
}

impl Guard for BatteryGuard {
    fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        let battery = ctx
            .blackboard()
            .get(&Key::<i64>::new("battery"))
            .map_err(|err| NodeError::new(err.to_string()))?
            .unwrap_or(0);
        Ok(if battery > self.threshold {
            GuardOutcome::Continue
        } else {
            GuardOutcome::Skip
        })
    }

    // Always = 每 tick 求值（对应 _while）；ActivationOnly = 仅激活时求值
    fn scope(&self) -> GuardScope {
        GuardScope::Always
    }
}

let builder = node(WaitForBattery::new())
    .named("WaitForBattery")
    .with_guard(Box::new(BatteryGuard { threshold: 20 }));
```

**5）`Precondition` 装饰器：XML 与 Rust 对照**

```rust
use playact2_script::PreconditionNode;

// 字面量条件与返回状态（等价于 XML 的 if="battery > 20" else="SKIPPED"）
let prep = PreconditionNode::from_port_values(&[
    PortValueDef { port: "if".into(), value: "battery > 20".into() },
    PortValueDef { port: "else".into(), value: "SKIPPED".into() },
])?;
let builder = node(prep).named("Precondition").child(always_success());

// 条件脚本与 else 状态来自黑板指针（等价于 if="{cond_script}" else="{fallback_status}"）
let prep = PreconditionNode::new("true")?
    .with_condition_key("cond_script")
    .with_else_key("fallback_status");
```

| XML 属性 | 求值时机 | Rust 原生等价 |
|---|---|---|
| `_failureIf="expr"` | 激活时一次；真 → `Failure` | `Guard` 返回 `GuardOutcome::Failure`（`GuardScope::ActivationOnly`） |
| `_successIf="expr"` | 激活时一次；真 → `Success` | `Guard` 返回 `GuardOutcome::Success`（`ActivationOnly`） |
| `_skipIf="expr"` | 激活时一次；真 → `Skipped` | `Guard` 返回 `GuardOutcome::Skip`（`ActivationOnly`） |
| `_while="expr"` | 每 tick（含运行中）；假 → halt + `Skipped` | `Guard` 返回 `Skip`（`GuardScope::Always`） |
| `_onlyIf="expr"` | 激活时一次；假 → `Skipped` | `Guard` 返回 `Skip`（`ActivationOnly`） |
| `_onStart="script"` | 其他前置条件未短路时执行一次副作用 | `Guard` 执行副作用后返回 `Continue`（`ActivationOnly`） |
| `_onSuccess="script"` | 节点 `Success` 完成后 | `Hook::after_tick` 且 `status == Status::Success` |
| `_onFailure="script"` | 节点 `Failure` 完成后 | `Hook::after_tick` 且 `status == Status::Failure` |
| `_onHalted="script"` | 节点被 halt 后（含 `_while` 触发） | `Hook::after_halt` |
| `_post="script"` | `Success`/`Failure` 完成后，位于 `_onSuccess`/`_onFailure` 之后；halt 时不执行 | `Hook::after_tick` 且 `status` 为 `Success` 或 `Failure` |

> 注意：与上游 BehaviorTree.CPP v4 一致，`_post` 只在 `Success`/`Failure` 完成后执行，
> halt 路径只执行 `_onHalted`（上游设计文档表格写“HALTED”，但源码 `checkPostConditions` 只对
> completed 状态执行 `ALWAYS`）。`_skipIf`/`_onlyIf` 短路产生的 `Skipped` 不触发后置脚本。

## 13. 监控协议（WebSocket + JSON）

完整源码：[`crates/playact2-monitor/examples/monitor_server.rs`](../crates/playact2-monitor/examples/monitor_server.rs)；
协议字段、消息表与 JSON Schema 见 [`docs/design/monitoring-protocol.zh-CN.md`](design/monitoring-protocol.zh-CN.md)。

协议为单一协议，当前 `protocol_version = 1`，同时提供观测与交互控制：

```rust
use playact2_monitor::{Monitor, MonitorServer, MonitorServerConfig};

let monitor = Monitor::new();
let mut tree = TreeBuilder::new()
    .with_observer(Box::new(monitor.observer()))
    .build(root)?;
monitor.set_tree_snapshot(tree.tree_snapshot());
monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

// 交互式宿主循环：before_tick 处理暂停/单步/断点/在线编辑
while running {
    if monitor.before_tick(&mut tree) {
        tree.tick_once()?;
    }
}

let config = MonitorServerConfig::loopback(1667)
    .with_heartbeat_interval(std::time::Duration::from_secs(5))
    .with_handshake_timeout(std::time::Duration::from_secs(10));
let server = MonitorServer::bind(config, monitor.clone()).await?;
tokio::spawn(server.run_with_shutdown(shutdown_future));
```

线格式示例：

```json
{ "protocol_version": 1, "message": { "type": "hello", "token": null } }
{ "protocol_version": 1, "message": { "type": "get_tree" } }
{ "protocol_version": 1, "message": { "type": "set_blackboard",
    "request_id": "r1", "key": "speed", "value": 3, "value_type": "u32" } }
{ "protocol_version": 1, "message": { "type": "add_breakpoint", "id": "bp1",
    "condition": { "kind": "node_state", "node": 2, "state": "success" } } }
```

每次成功的黑板写入——包括 `blackboard_mut()` 守卫、端口、内置节点、脚本写入、monitor 在线编辑与 `Tree` 黑板方法——都会发出 `BlackboardChanged`，因此挂载观察者后 monitor 镜像会跟踪所有写入。`MonitorObserver` 还会通过 `Observer::on_tree_snapshot` 自动发布初始/刷新后的树快照、通过 `Observer::on_tree_structure` 发布静态结构元数据、通过 `Observer::on_blackboard_snapshot` 发布初始/运行期黑板快照，因此从建树时开始观察的树无需手动调用 `set_tree_snapshot` / `set_blackboard_snapshot`（保留兼容）。

**端口解析值（由客户端订阅）**：服务器额外声明 `tree_metadata` 与 `resolved_ports` 能力，外部 GUI 显式订阅后才会收到数据，宿主不向未订阅客户端推送：

```json
{ "protocol_version": 1, "message": { "type": "get_tree_metadata" } }
{ "protocol_version": 1, "message": { "type": "subscribe_port_values", "enabled": true } }
```

- `get_tree_metadata` → `tree_metadata { tree_id?, root, nodes: [{id, name, full_path, kind, registration_name?, ports: [{port, value}]}] }`（尚无元数据返回 `metadata_unavailable`；`MonitorObserver::on_tree_structure` 会自动发布）。
- `subscribe_port_values { enabled: true }` → `port_values_subscription { enabled: true }` + `port_values_snapshot { values }`（当前完整镜像），之后每个 tick 推送 `port_values { values }` 增量；`enabled: false` 停止推送，连接断开自动释放订阅。
- 每条值结构为 `{ node, port, key, direction: "input"|"output"|"in_out", value: { type_name, value? }, source: "blackboard"|"default"|"written", tick_seq }`；`port` 是逻辑端口名，`key` 是实际绑定的黑板 key；自定义类型通过已注册的 `MonitorValueCodec` 编码（未注册时只有 `type_name`、无 `value`）。
- 只要挂载了 `MonitorObserver`，端口值采集就持续开启，即使当前没有客户端订阅：外部 GUI 随时可以连接并订阅，并在 `port_values_snapshot` 中立即拿到最新值。订阅只控制每 tick 的 `port_values` 推送，不会关闭或开启采集；其他观察者需通过 `Observer::wants_port_values()` 主动开启。
- 端口值反映每个 tick 最后一次实际端口读写（未读取的端口不出现；镜像保留最近值与 `tick_seq` 供前端判断陈旧）。慢客户端会收到 `port_values_lagged` 后跟随一份新的 `port_values_snapshot`。多树服务器执行 `select_tree` 时，若订阅处于开启状态会自动切换到新树并推送其快照；从不订阅的旧客户端不会收到任何新消息，现有 protocol version 1 客户端行为保持不变。

其余监控能力（全部按需启用、对 protocol version 1 增量兼容）：

- **节点模型**：`monitor.set_node_models(factory.node_models())`，客户端 `get_node_models` → `node_models { models }`，包含端口声明方向/类型/默认值/描述；GUI 可用节点的 `registration_name` 关联模型展示未读取端口。
- **端口值录制/回放**：`start_recording()` 同时录制端口解析值；`monitor.recorded_port_values()` / `get_port_values_recording` 返回 `RecordedPortValues { elapsed_us, tick_seq, values }`；`monitor.replay_port_values()` / `PortValuesReplayState` 按 `(node, port)` 累积最新值，不改变现有 `AuditRecording` / `ReplayState`。
- **XML / 定义导出**：注册 `monitor.set_runtime_xml_provider(...)`（如包装 `RuntimeXmlObserver::render_xml()`）与 `monitor.set_tree_definition_provider(...)`（如 `render_definition_xml()`）；`get_runtime_xml` → `runtime_xml { xml }`、`get_tree_definition` → `tree_definition { xml }`；未配置返回 `runtime_xml_unavailable` / `tree_definition_unavailable`，provider 失败返回对应 `*_error`。
- **端口值断点**：`BreakpointCondition::PortValue { node?, port, type_name?, value? }` 在 tick 结束时求值；命中置 `paused` 并广播 `port_value_breakpoint_hit`（暂停下一个 tick）。
- **端口值过滤/节流**：`set_port_value_filter { nodes?, ports?, min_interval_ms? }` → `port_value_filter` 确认 + 过滤后快照；增量按连接过滤并按 `(node, port)` 在间隔边界合并；`get_port_values` 按需拉取过滤后快照。
- **脚本行断点**：`BreakpointCondition::ScriptLine { node?, line, column? }` 通过 `NodeContext::script_breakpoint` / `Observer::on_script_breakpoint`（Rhai debugger 行断点）暂停在脚本求值中，广播 `script_breakpoint_hit`；`resume`/`step` 继续（期间排队命令在下一个 tick 边界应用）。
- **在线树替换**：`monitor.set_tree_rebuilder(|xml| { /* 解析 XML 并构建 Tree */ })`；客户端发送 `replace_tree_definition { request_id?, xml, preserve_blackboard }`，在宿主 tick 边界（`before_tick` / `apply_pending_commands`）原子替换并返回 `command_result { key: "tree" }`，成功时刷新快照/元数据/黑板/端口值镜像。

多树观测：`MultiMonitor` 为每个命名树维护独立的 `Monitor`（节点 ID、黑板、控制状态、录制与事件流相互隔离）。为每棵树挂载 `multi.observer(name)`，并通过 `MonitorServer::bind_multi` 在单个端点服务所有树：

```rust
use playact2_monitor::{MonitorServer, MonitorServerConfig, MultiMonitor};

let multi = MultiMonitor::new();
let alpha = multi.add_tree("alpha");
let beta = multi.add_tree("beta");
let mut tree_a = TreeBuilder::new()
    .with_observer(Box::new(alpha.observer()))
    .build(root_a)?;
let server = MonitorServer::bind_multi(MonitorServerConfig::loopback(1667), multi).await?;
```

- 多树服务器在 `welcome` 中声明 `multi_tree` 能力，并在 `welcome` 后发送初始 `tree_list`。
- 客户端发送 `list_trees` → `tree_list { trees }`，发送 `select_tree { tree }` → `tree_selected { tree }` + `control_state`；
  所选树对当前连接生效直到切换，其余命令/事件/控制均作用于所选树。
- 未选择树时其他命令返回错误 `tree_not_selected`；未知树名返回 `unknown_tree` 且不改变当前选择。单树服务器会以 `unsupported_message` 拒绝这些消息。

按需配置：

- **录制/回放**：`monitor.start_recording()` / `stop_recording()` / `recorded_events()`；
  `Monitor::set_recording_limit(Some(n))` 限制事件数；`playact2_monitor::Replay` 支持离线回放与 JSON 持久化。
  同一录制会话中的端口解析值更新可通过 `monitor.recorded_port_values()` / `replay_port_values()` 与协议 `get_port_values_recording` 获取。
- **审计录制**：`monitor.audit_recording()` 返回 `AuditRecording`（初始树/黑板快照 + 每条带
  `elapsed_us`/`tick_duration_us` 的事件 + 暂停/恢复/单步/断点/黑板编辑/halt 等控制命令审计）；
  `AuditReplay` 可从初始快照完整回放；协议提供 `get_audit_recording` 与 `set_event_timestamps`
  （实时推送 `timestamped_event`）。
- **心跳/超时**：`with_heartbeat_interval(duration)` 周期发送 `heartbeat`；
  `with_handshake_timeout(duration)` 限制整个 TLS / WebSocket / `Hello` 握手时间（默认 10 秒，
  非零下限 1ms）；发送路径带 10 秒写超时。
- **自定义类型编解码**：实现 `MonitorValueCodec`，或 `monitor.register_json_value_codec::<T>()`；`MonitorValueCodec::set_in_blackboard` 接收 `&mut BlackboardMut<'_>` 并通过守卫写入（由守卫发出事件；返回值仅用于未挂载观察者时的本地镜像回退）。
- **服务器安全**：默认 loopback；非 loopback 必须提供静态 token 或自定义鉴权（`MonitorServerConfig::new_with_authenticator(addr, auth)` / `with_authenticator(auth)`）。`MonitorAuthenticator` 在 `hello` 后收到 `MonitorAuthRequest { remote_addr, path, query, headers, token }`（提供大小写不敏感的 `header(name)` 与 `query_param(name)` 辅助方法），返回 `Ok(())` 放行或 `Err(message)` → `unauthorized` 并关闭连接；配置自定义鉴权后由其替换静态 token 校验（仍可读取 `hello` token）。
  **自定义端口**：`MonitorServerConfig::loopback(port)` / `new(addr, token)` 使用指定端口，任意配置都可通过 `config.port()` / `config.with_port(port)` 读取或修改端口（`0` 表示由操作系统分配，启动后通过 `server.local_addr()` 获取实际端口）。默认拒绝带 `Origin` 头的跨站
  WebSocket 请求，需要浏览器接入时用 `with_allowed_origins([...])` 显式放行；默认最大 64 个并发连接
  （`with_max_connections`）、单条入站消息最大 1 MiB（`with_max_message_size`）；断点与待处理命令队列
  均有上限；可选 TLS（`wss://`）：`with_tls_pem(...)` / `with_tls_files(cert, key)`，以及 mTLS：
  `with_client_ca_pem(ca)` / `with_client_ca_files(ca_path)` 要求并校验客户端证书。
- **握手**：`Hello` 后返回 `Welcome` + `ControlState`；版本不符返回 `unsupported_protocol_version`；
  `protocol_schema()` 生成包含 `protocol_version: 1` 与 capabilities 的 JSON Schema。

## 14. 日志、审计、统计与回放

完整源码：[`crates/playact2-logger/examples/jsonl_and_stats.rs`](../crates/playact2-logger/examples/jsonl_and_stats.rs)；
详细行为见 [`docs/design/logger.zh-CN.md`](design/logger.zh-CN.md)。

### 14.1 JSON Lines 与审计控制

```rust
use playact2_logger::{JsonlLogger, LogReplay, StatisticsObserver, TimestampType, read_jsonl_file};

let mut logger = JsonlLogger::to_file("run.jsonl")?; // 覆盖写；append_file 追加；自动 .lock 跨进程锁
logger.set_audit_metadata(true);                   // 写入 tick_duration_us 审计字段
logger.set_timestamp_type(TimestampType::Absolute);
logger.enable_transition_to_idle(false);           // 过滤 Idle 转换
logger.set_enabled(true);

let tree = TreeBuilder::new()
    .with_observer(Box::new(logger))
    .with_observer(Box::new(StatisticsObserver::new()))
    .build(root)?;

let lines = read_jsonl_file("run.jsonl")?;
let mut replay = LogReplay::new(lines);
let state = replay.finish();
```

- `JsonlLogger` 支持覆盖/追加/多代备份轮转（`to_rotating_file_with_backups(path, max_bytes, max_backups)`）、
  `stdout()`、`flush()`、`last_error()`。
- 审计行模式写出 `AuditLogLine { elapsed_us, tick_duration_us?, event }`，用
  `read_audit_jsonl` / `read_audit_jsonl_file` 读取；普通 `read_jsonl` 保持兼容。
- 自定义黑板值：实现 `LogValueCodec` 或用 `JsonLogValueCodec<T>` / `with_json_value_codec::<T>()`。

### 14.2 统计观察者（TreeObserver 等价）

```rust
use playact2_logger::StatisticsObserver;

let observer = StatisticsObserver::new();
let handle = observer.handle();
let mut tree = TreeBuilder::new()
    .with_observer(Box::new(observer))
    .build(root)?;
tree.tick_once()?;

let stats = handle.stats();
let last = handle.get_statistics_by_path("root/last_action");
let uid = handle.path_to_uid("root/last_action");
let path = uid.and_then(|id| handle.uid_to_path(id));
handle.reset_statistics();
```

- `NodeStatistics`：`running`/`success`/`failure`/`skipped`/`errors`/`current_status`/`last_result`/
  `transitions_count`/`last_timestamp`。
- 支持路径与 UID 互相映射和按路径/UID 查询；路径映射通过 `on_tree_snapshot` 自动建立。

### 14.3 其他内置 logger

```rust
use playact2_logger::{FileLogger2, MinitraceLogger, StdCoutLogger, read_btlog_file};

// 人类可读控制台日志
let logger = StdCoutLogger::new(); // 或 with_writer(buffer)

// Chrome Trace JSON
let logger = MinitraceLogger::to_file("trace.json")?;
drop(logger); // Drop/finish 写出 JSON 结尾

// BT.CPP v4 FileLogger2 (.btlog 二进制格式兼容)
let logger = FileLogger2::to_file("run.btlog", xml_tree)?;
// 读取：let parsed = read_btlog_file("run.btlog")?;
```

可选 SQLite（`playact2-logger` feature `sqlite`）：

```rust
let mut logger = SqliteLogger::to_file("run.db3", xml_tree, false)?;
logger.set_additional_callback(|ctx| format!("{}:{:?}->{:?}", ctx.path, ctx.old, ctx.new));
logger.exec_sql_statement("CREATE TABLE IF NOT EXISTS Notes(note TEXT)")?;
```

写入 `Definitions` / `Nodes` / `Transitions` 表；`append=true` 追加新 session；扩展名须 `.db3`/`.btdb`。

## 15. 游戏战斗指挥使用案例

完整可运行源码：[`crates/playact2/examples/battle_commander.rs`](../crates/playact2/examples/battle_commander.rs)

案例用 `#[derive(BTNode)]` 强类型端口节点构建回合制战斗 AI，优先级决策树：

```text
ReactiveFallback "battle_commander"
├─ Sequence "emergency"          条件: player_hp <= 35
│   └─ Fallback "heal_or_defend"
│       ├─ Sequence "use_potion" 条件: potions > 0 → DrinkPotion
│       └─ Defend
├─ Sequence "execute_fireball"   条件: enemy_hp > 0 && player_mp >= fireball_cost → CastFireball
├─ Sequence "empower"            条件: !empowered && player_mp >= empower_cost → Empower
├─ Sequence "basic_attack"       条件: enemy_hp > 0 → BasicAttack
└─ Defend
```

```rust
#[derive(BTNode)]
#[node(name = "PlayerLowHealth", kind = "condition")]
struct PlayerLowHealth {
    #[port(input)]
    player_hp: Input<i32>,
}

impl Node for PlayerLowHealth {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(if self.player_hp.get(ctx)? <= 35 {
            Status::Success
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

#[derive(BTNode)]
#[node(name = "CastFireball", kind = "action")]
struct CastFireball {
    #[port(inout)]
    player_mp: InOut<i32>,
    #[port(inout)]
    enemy_hp: InOut<i32>,
    #[port(input)]
    fireball_cost: Input<i32>,
    #[port(input)]
    fireball_damage: Input<i32>,
}
```

宿主回合循环与行为树解耦：每回合先 `tree.tick_once()` 执行指挥官决策，再打印黑板中的战斗日志、
检查敌人是否阵亡；若敌人存活，则宿主执行敌人反击（护盾抵消伤害后清零护盾），直到胜利、失败或达到回合上限。
运行输出示例：

```text
--- 第 1 回合：指挥官 HP=100 MP=45 | 敌人 HP=150 ---
[指挥官] 施放火球术：造成 45 伤害，敌人生命 150 -> 105
[敌人] 敌人反击：护盾抵消 0，实际伤害 20，指挥官生命 100 -> 80
...
--- 第 11 回合：指挥官 HP=41 MP=36 | 敌人 HP=9 ---
[指挥官] 施放火球术：造成 45 伤害，敌人生命 9 -> 0
🏆 战斗胜利：敌人在第 11 回合被击败！
```

该案例同时演示：

- `Input<T>` / `InOut<T>` 强类型端口与黑板 key 字段名绑定；
- `ReactiveFallback` 每回合重新求值优先级；
- 条件/动作节点与宿主模拟循环分离，便于替换为真实游戏引擎回调；
- 通过黑板记录完整战斗日志。

## 16. 决策与执行分离（长时/延迟任务）

完整可运行源码：[`crates/playact2/examples/decision_execution_split.rs`](../crates/playact2/examples/decision_execution_split.rs)

当任务可能运行较久、需要延迟启动或可被更高优先级事件抢占时，推荐把系统拆成三层：

```text
┌─────────────────────────────┐
│ 决策层：行为树（快速、非阻塞） │  ReactiveFallback + 条件节点，只决定“下一步做什么”
└──────────────┬──────────────┘
               │ AsyncCommand（AsyncNodeAdapter）
┌──────────────▼──────────────┐
│ 桥接层：start / poll / cancel │  提交任务、轮询进度、把结果写回黑板
└──────────────┬──────────────┘
               │ ctx.executor().spawn(...)
┌──────────────▼──────────────┐
│ 执行层：Executor/后台线程      │  执行长时/延迟工作，支持 CancelToken 协作式取消
└─────────────────────────────┘
```

示例模拟仓储机器人补给任务：低电量充电（长时）→ 搬运货物（长时，中途被紧急告警抢占取消）→
延迟 40ms 后送达货物。

### 16.1 决策层：ReactiveFallback + 纯条件节点

```rust
let decision_tree = reactive_fallback()
    .named("mission_decision")
    .child(
        seq()
            .named("emergency")
            .child(node(FlagIs::new("emergency", true)))
            .child(command(CommandKind::EmergencyAbort, Duration::from_millis(50), &log)),
    )
    .child(
        seq()
            .named("charge")
            .child(node(FlagIs::new("charge_ready", false)))
            .child(command(CommandKind::ChargeBattery, Duration::from_millis(100), &log)),
    )
    .child(
        seq()
            .named("collect")
            .child(node(FlagIs::new("charge_ready", true)))
            .child(node(FlagIs::new("cargo_ready", false)))
            .child(command(CommandKind::CollectCargo, Duration::from_millis(160), &log)),
    )
    .child(
        seq()
            .named("deliver")
            .child(node(FlagIs::new("charge_ready", true)))
            .child(node(FlagIs::new("cargo_ready", true)))
            .child(node(FlagIs::new("delivered", false)))
            // 延迟执行：先等待 40ms 再启动后台任务
            .child(delay(40).child(command(
                CommandKind::DeliverCargo,
                Duration::from_millis(100),
                &log,
            ))),
    )
    .child(
        seq()
            .named("mission_complete")
            .child(node(FlagIs::new("delivered", true)))
            .child(always_success()),
    );
```

条件节点只读黑板并立即返回 `Success`/`Failure`；树 tick 不执行任何阻塞式 `sleep` 或业务计算。

### 16.2 桥接层：AsyncActionNode 提交/轮询/取消

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobOutcome {
    Done,
    Cancelled,
}

struct CancellableAsyncCommand {
    kind: CommandKind,
    duration: Duration,
    running_task: Option<Box<dyn Task>>,
    progress: Arc<AtomicI32>,
    outcome: Arc<Mutex<Option<JobOutcome>>>,
    log: EventLog,
}

impl AsyncActionNode for CancellableAsyncCommand {
    fn start(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        let progress = Arc::new(AtomicI32::new(0));
        let outcome = Arc::new(Mutex::new(None));
        let (p, o) = (Arc::clone(&progress), Arc::clone(&outcome));
        let duration = self.duration;

        // 交给注入的 Executor（默认 ThreadExecutor / 可替换为线程池或 tokio 适配器）
        let task = ctx.executor().spawn(Box::new(move |cancel: CancelToken| {
            let started = Instant::now();
            loop {
                if cancel.is_cancelled() {
                    *o.lock().unwrap() = Some(JobOutcome::Cancelled);
                    return;
                }
                let elapsed = started.elapsed();
                if elapsed >= duration {
                    p.store(100, Ordering::SeqCst);
                    *o.lock().unwrap() = Some(JobOutcome::Done);
                    return;
                }
                let pct = (elapsed.as_micros() * 100 / duration.as_micros().max(1)) as i32;
                p.store(pct.clamp(0, 100), Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(10));
            }
        }))?;

        self.running_task = Some(task);
        self.progress = progress;
        self.outcome = outcome;
        ctx.blackboard_mut()
            .set(&Key::<String>::new("active_job"), self.kind.name().to_string())?;
        ctx.blackboard_mut().set(&Key::<i32>::new("job_progress"), 0)?;
        Ok(())
    }

    fn poll(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let active = ctx
            .blackboard()
            .get(&Key::<String>::new("active_job"))?
            .unwrap_or_default();
        if active == self.kind.name() {
            let pct = self.progress.load(Ordering::SeqCst);
            ctx.blackboard_mut().set(&Key::<i32>::new("job_progress"), pct)?;
        }
        match *self.outcome.lock().unwrap() {
            Some(JobOutcome::Done) => {
                self.running_task = None;
                self.apply_success(ctx)?; // 写回业务结果，如 battery=100 / delivered=true
                Ok(Status::Success)
            }
            Some(JobOutcome::Cancelled) => {
                self.running_task = None;
                Ok(Status::Failure)
            }
            None => Ok(Status::Running),
        }
    }

    fn cancel(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        if let Some(task) = self.running_task.take() {
            task.cancel(); // 触发后台任务的 CancelToken
        }
        self.clear_active_if_owned(ctx);
        Ok(())
    }
}
```

使用 `AsyncNodeAdapter` 包装后作为普通节点加入树：

```rust
let mut tree = TreeBuilder::new()
    .with_executor(Box::new(ThreadExecutor::new()))
    .build(decision_tree)?;

loop {
    let state = tree.tick_once()?;
    if state == Running {
        std::thread::sleep(Duration::from_millis(10)); // 宿主轮询间隔
    }
}
```

### 16.3 抢占、取消与延迟要点

- **抢占**：`ReactiveFallback` 每个 tick 从高优先级分支重新求值；告警分支成功或运行时，
  会 halt 低优先级分支，正在 `Running` 的 `AsyncNodeAdapter` 收到 `halt` → 调用 `cancel` →
  `Task::cancel()` 触发 `CancelToken`；恢复后低优先级任务可重新提交。
- **长时任务**：后台闭包每 10ms 检查一次取消令牌并更新 `progress`，树 tick 只读取进度，不阻塞。
- **延迟任务**：`delay(ms)` 装饰器在决策层等待一段时间后再首次 tick 子节点（基于注入 `Clock`，
  测试可用 `ManualClock` 精确推进）；延迟结束后再提交执行器。
- **结果回写**：`poll()` 读到完成结果后通过黑板写入业务状态，下一 tick 决策层据此选择后续分支。
- **可测试性**：用 `ManualExecutor` 可手动推进后台任务（`run_next`/`run_all`），用 `ManualClock`
  精确控制 `delay`；无需真实等待。

运行示例可看到：

```text
[host tick  18] state=Running job=  collect_cargo progress=  0% ...
  [executor] dispatch collect_cargo (~160ms)
  [bridge] collect_cargo started
[host tick  19] state=Running job=  collect_cargo progress=  4% ...
  >>> 外部告警：emergency=true（在 collect_cargo 执行中触发）
[host tick  20] state=Running job=emergency_abort progress=  0% ...
  [executor] dispatch emergency_abort (~50ms)
  [bridge] collect_cargo cancel requested
...
[host tick  51] state=Success job= - ... delivered=true
  [executor] completed deliver_cargo
🏆 任务完成：货物已送达，决策层停止调度。
```

### 16.4 安全地使用 tokio（决策/执行分离）

完整可运行源码：[`crates/playact2/examples/tokio_decision_execution.rs`](../crates/playact2/examples/tokio_decision_execution.rs)；确定性安全测试：[`crates/playact2/tests/tokio_decision_execution.rs`](../crates/playact2/tests/tokio_decision_execution.rs)。

`playact2` 核心保持同步且不强制依赖 tokio；tokio 仅作为该示例/测试的 dev-dependency。在应用里集成 tokio 时，建议只用它做执行层，保持决策树 tick 同步、非阻塞：

```rust
// 宿主持有 runtime 并显式注入 Handle；tick 之间才 await 异步调度。
let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build()?;
let handle = runtime.handle().clone();
let mut tree = TreeBuilder::new()
    .with_blackboard(initial)
    .build(decision_tree(handle))?;

runtime.block_on(async {
    loop {
        let state = tree.tick_once()?; // 快速返回，不 await、不阻塞
        if state != NodeState::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    Ok::<(), Error>(())
})?;
```

示例中的 `TokioDownload` 桥接节点遵循以下安全规则：

- **运行时上下文**：tokio runtime 由宿主创建并保持到整棵树生命周期结束，节点构造时显式注入 `Handle`（不要依赖 `Handle::current()`，也不要为节点或 tick 临时创建 runtime）；tick 线程不依赖隐式运行时上下文。若节点用 `FutureAction` 执行依赖 tokio 定时器的 future，需要在运行时上下文内 poll（如 `let _guard = handle.enter();`），或优先采用示例中的“spawn 任务 + channel 桥接”；切勿在 `Node::tick` 内调用 `block_on` 或阻塞等待，阻塞操作使用 `spawn_blocking`。
- **黑板不跨任务**：后台 tokio 任务不得捕获 `NodeContext` 或 `Blackboard`；任务只通过 `tokio::sync::mpsc`（或 `watch`/原子变量）发送带 generation 的进度与结果，由 tick 线程在 `poll` 中统一写黑板。
- **取消**：每次激活都持有取消 channel 与 `JoinHandle`；抢占触发 `halt` 时，`AsyncActionNode::cancel` 发送取消信号并调用 `join.abort()`，tick 内不等待 join；任务内部用 `tokio::select!` 监听取消；`Drop` 也会取消未完成任务。
- **旧结果回写**：每次激活递增 generation，并为新激活创建独立 channel；`poll` 只接受 `message.generation` 匹配的消息，`cancel` 丢弃旧接收端，确保被取消/旧激活的结果无法覆盖新激活写入的黑板状态。
- **测试时钟**：使用暂停时间的 current-thread runtime（`Builder::new_current_thread().enable_time().start_paused(true)` 或 `#[tokio::test(start_paused = true)]`），通过 `tokio::time::advance(...).await` 推进时间；推进前先 `yield` 一次，让新 spawn 的任务注册第一个定时器；除非测试显式同步推进，否则不要把 tokio paused time 与 playact2 `ManualClock` 混用。
- **可复用组件**：可选的 `playact2-tokio` crate 将该模式封装为 `tokio_task(handle, task, on_message)`（通过 `TokioTaskReporter::report` 上报进度消息）与 `tokio_action(handle, task)`（无进度消息），均返回 `AsyncNodeAdapter<TokioTaskNode<T>>`；`TokioTaskNode` 实现了上述取消、generation 与 abort 规则。

## 17. 示例清单

全部示例均可独立编译运行（`cargo run -p <crate> --example <name>`）：

| 示例 | crate / 命令 | 内容 |
|---|---|---|
| [`quick_start`](../crates/playact2/examples/quick_start.rs) | `playact2` · `cargo run -p playact2 --example quick_start` | `#[derive(BTNode)]`、黑板输入输出、`seq()` |
| [`battle_commander`](../crates/playact2/examples/battle_commander.rs) | `playact2` · `cargo run -p playact2 --example battle_commander` | 游戏战斗指挥：优先级决策、强类型端口节点、回合制模拟与日志 |
| [`decision_execution_split`](../crates/playact2/examples/decision_execution_split.rs) | `playact2` · `cargo run -p playact2 --example decision_execution_split` | 决策/执行分离：`AsyncNodeAdapter` + `ThreadExecutor` 长时任务、延迟任务、告警抢占与协作式取消 |
| [`simple_async_decision`](../crates/playact2/examples/simple_async_decision.rs) | `playact2` · `cargo run -p playact2 --example simple_async_decision` | 最简非阻塞 tick 循环：`ThreadExecutor` 后台任务、`async_action_fn` 轮询与黑板驱动的决策/执行分离 |
| [`tokio_decision_execution`](../crates/playact2/examples/tokio_decision_execution.rs) | `playact2` · `cargo run -p playact2 --example tokio_decision_execution` | 安全 tokio 决策/执行分离：显式注入 runtime `Handle`、带 generation 的 channel 结果、取消与 paused-time 确定性测试 |
| [`composite_nodes`](../crates/playact2/examples/composite_nodes.rs) | `playact2` · `cargo run -p playact2 --example composite_nodes` | Sequence/Fallback/ReactiveSequence/Parallel/ParallelAll/Switch2/IfThenElse/WhileDoElse |
| [`decorator_nodes`](../crates/playact2/examples/decorator_nodes.rs) | `playact2` · `cargo run -p playact2 --example decorator_nodes` | Inverter/Force*/Repeat/Retry/RunOnce/Timeout/Delay/Finally/ManualSelector |
| [`simple_nodes`](../crates/playact2/examples/simple_nodes.rs) | `playact2` · `cargo run -p playact2 --example simple_nodes` | 闭包节点、`SimplePorts`、`{key}` 指针、`Factory` 实例化 |
| [`nested_subtree`](../crates/playact2/examples/nested_subtree.rs) | `playact2` · `cargo run -p playact2 --example nested_subtree` | 纯代码三层嵌套子树（`SubTreeRef`）、模型默认端口与逐层复合重映射 |
| [`closure_nodes`](../crates/playact2/examples/closure_nodes.rs) | `playact2` · `cargo run -p playact2 --example closure_nodes` | `action_fn`/`condition_fn`/`decorator_fn`、`FnNode`、闭包 Guard/Hook 与异步闭包节点 |
| [`runtime_features`](../crates/playact2/examples/runtime_features.rs) | `playact2` · `cargo run -p playact2 --example runtime_features` | 注入时钟、观察者、Guard/Hook、快照/访问器、黑板备份恢复、可中断 sleep |
| [`load_tree`](../crates/playact2-xml/examples/load_tree.rs) | `playact2-xml` · `cargo run -p playact2-xml --example load_tree` | XML 多树文档、`<SubTree>`、默认命名空间写出 |
| [`subtree_usage`](../crates/playact2-xml/examples/subtree_usage.rs) | `playact2-xml` · `cargo run -p playact2-xml --example subtree_usage` | XML 子树定义、端口重映射、子树边界与报告输出 |
| [`nested_subtree_usage`](../crates/playact2-xml/examples/nested_subtree_usage.rs) | `playact2-xml` · `cargo run -p playact2-xml --example nested_subtree_usage` | 三层嵌套 `<SubTree>`、模型默认端口、逐层复合重映射与子树包装路径 |
| [`load_config`](../crates/playact2-config/examples/load_config.rs) | `playact2-config` · `cargo run -p playact2-config --example load_config` | JSON 多树文档、Factory 实例化、YAML 写出 |
| [`script_nodes`](../crates/playact2-script/examples/script_nodes.rs) | `playact2-script` · `cargo run -p playact2-script --example script_nodes` | `Script`/`ScriptCondition`、枚举表、黑板写入 |
| [`monitor_server`](../crates/playact2-monitor/examples/monitor_server.rs) | `playact2-monitor` · `cargo run -p playact2-monitor --example monitor_server` | 监控观察者、录制、WebSocket 服务与优雅关闭 |
| [`multi_agents`](../crates/playact2-visualizer-multi/examples/multi_agents.rs) | `playact2-visualizer-multi` · `cargo run -p playact2-visualizer-multi --example multi_agents` | 多树/多实例浏览器可视化：commander 与两个同定义 scout 实例、实例切换与运行期实例移除 |
| [`jsonl_and_stats`](../crates/playact2-logger/examples/jsonl_and_stats.rs) | `playact2-logger` · `cargo run -p playact2-logger --example jsonl_and_stats` | JSON Lines 日志、统计观察者、`LogReplay` |

一次性编译检查全部示例：

```bash
cargo check --workspace --examples
```

与上游 BehaviorTree.CPP v4.11.2 官方示例的交叉验证测试：

```bash
cargo test -p playact2-xml --test upstream_examples
```

## 18. 常见问题与当前边界

- **为什么读取 `SetBlackboard` 写入的值报类型不匹配？** `SetBlackboard` 保存字符串值；
  `Input<T>` 现在会自动把字符串黑板条目转换为内置数值/`bool` 类型（自定义类型通过 `PortValue`/`parse_port_text` 或
  `Input::with_parser` 转换，包括通过 `PortValue::from_port_json` 支持 `json:` 字面量前缀）；若用 `Blackboard::get(&Key::<T>)` 直接读取，仍需与条目类型一致（字符串条目用 `Key<String>`），或先用 `Input<T>` 读取。
- **为什么 XML 里的 `_failureIf` 没生效？** 需显式调用 `XmlLoader::new().with_script_conditions()`，
  并通过 `ScriptFactoryExt::set_script_condition_compiler_with_functions`（或核心
  `Factory::set_condition_compiler`）注入编译器；核心不依赖脚本引擎。
- **脚本如何创建变量？** 脚本使用原生 Rhai 语法：`let x = ...` 声明新变量，`=`/复合赋值更新已有的黑板/环境变量；已存在的黑板条目类型不会改变。上游 `@key` 根黑板前缀可接受，在共享黑板上解析为 `key`。
- **根/全局 `@key` 黑板语法**：`{@key}` 端口指针、`@key` 脚本标识符、`Key::new("@key")`/`Blackboard` API 以及 `SetBlackboard`/`UnsetBlackboard` 键名都会在 playact2 单一共享（根）黑板上解析为 `key`。
- **`json:` 端口字面量**：`parse_port_text` 把 `json:<负载>` 路由至 `PortValue::from_port_json`（默认回退 `from_port_str`），因此内置类型可直接写 `json:42`，自定义类型可覆写 `from_port_json` 解析 `json:{"x":9,"y":10}` 之类的负载。
- **黑板/树 JSON 导出导入**：`playact2-config` 提供类型信封 `BlackboardJsonCodec`（`{"__type","value"}`、自定义转换器）与 BehaviorTree.CPP 兼容的普通 JSON 辅助函数 `export_blackboard_json_compat` / `import_blackboard_json_compat` / `export_tree_json_compat` / `import_tree_json_compat`。由于 playact2 使用单一共享黑板，树 JSON 只有一个以树 ID 为键的条目。
- **订阅生命周期**：`Input::subscribe`/`InOut::subscribe`/`Blackboard::subscribe_key` 绑定到条目本身：`unset`/`remove`/`clear` 通知 `None` 后丢弃订阅，同名条目重建后不再回调；`Blackboard::subscribe_entry`（黑板级监听）继续接收事件。
- **迁移到统一黑板事件（`BlackboardMut`）**：`NodeContext::blackboard_mut()` / `Tree::blackboard_mut()` 现在返回 `BlackboardMut<'_>`；读取仍通过 `Deref` 可用，写方法（`set`、`set_view`、`remove`、`unset`、`clear`、`copy_entry`）恰好发出一次 `BlackboardChanged`。请删除手动 `ctx.notify(ObserverEvent::BlackboardChanged(...))`（否则会重复发事件）。自定义 `NodeContext` 实现应返回 `BlackboardMut::tracked(...)` 或 `BlackboardMut::untracked(...)`；自定义 `MonitorValueCodec::set_in_blackboard` 实现改为接收 `&mut BlackboardMut<'_>`；独立使用的 `BlackboardEnv::new(&mut Blackboard)` 保留（继续为 `take_changes()` 记录变更），脚本节点使用 `BlackboardEnv::from_guard` / `with_enums_from_guard`。脚本事件改为每次写入立即发出，monitor 在线编辑事件在其审计/命令结果之前发出。
- **上游 XML 没有 `BehaviorTree ID` / 多棵树没有 `main_tree_to_execute` / 分文件注册子树？** 分别使用
  `with_anonymous_trees()`、`with_main_tree(id)`、`with_runtime_subtrees()` opt-in。
- **XML 远程 `<include>` / XSD**：提供 `IncludeResolver` 与 `XmlValidator` 扩展点，以及
  `verify_xml`（错误带 `Error at line N:` 行号）、`write_tree_xsd`、`write_tree_schematron` 内置校验/生成器；未内置网络下载加载器。
- **XML 严格性**：使用 `roxmltree`，要求合法 XML（例如 `&&` 必须写作 `&amp;&amp;`）。
- **共享黑板 vs 每子树独立黑板**：playact2 使用单一共享黑板并在加载期展开 `<SubTree>` 端口指针；
  子树内脚本（条件属性与 `Script`/`ScriptCondition`/`Precondition`）的裸键会按 `{port}` 指针重写
  （字面量端口重映射不重写；上游每子树独立黑板差异见 [xml-loader.zh-CN.md](design/xml-loader.zh-CN.md)）。
- **完整路径命名**：`full_path` 包含所有祖先节点（含匿名控制节点名），与上游示例的短路径约定不同。
- **监控 TLS/mTLS**：已支持服务端 TLS 证书加载（`with_tls_pem`/`with_tls_files`）与 mTLS 客户端证书
  校验（`with_client_ca_pem`/`with_client_ca_files`）；`with_handshake_timeout` 覆盖 TLS/WebSocket/Hello
  握手全过程（默认 10 秒）。
- **监控 Groot2 兼容**：按既定架构使用自有 WebSocket 协议，不实现 Groot2/ZeroMQ 线协议。
- **脚本能力**：按设计为表达式子集，暂不支持脚本内函数声明/类型声明。
- **未支持的上游端口特性**：多态端口（`registerPolymorphicCast`，`t19`）、`AnyTypeAllowed` 泛型端口与锁定端口内容（`getLockedPortContent`，`t13`）在 Rust 类型模型下无等价物；请使用强类型端口、`PortValue`/`parse_port_text`、`SimplePorts` 或 `InOut::modify`。`ManualSelector` 使用 `selection` 端口替代上游 ncurses 交互界面。
- **日志后端**：提供 JSONL/StdCout/Minitrace/FileLogger2(.btlog)/可选 SQLite；无 Minitrace 外部库依赖，
  输出 Chrome Trace Event JSON。`StdCoutLogger` API/角色对齐但输出 playact2 自有行格式（无 ANSI 颜色）；`.btlog` 与 SQLite 格式与上游一致。
- **错误处理**：核心 API 统一返回 `Result<_, Error>`/`NodeError`，不 panic；观察者回调错误通过各 logger
  的 `last_error()` 等接口查询。
- **`.codegraph/`**：本地索引目录未跟踪，不随提交发布。
