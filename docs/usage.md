# playact2 使用指南

本文面向首次接入 `playact2` 的开发者，按“最小可运行 → 自定义节点 → 运行时能力 → 格式/脚本/监控/日志”的顺序介绍常用 API。
每个章节都配有可运行示例，示例源码位于各 crate 的 `examples/` 目录。

- 设计与协议细节见 [`docs/design/`](design/)
- 示例运行命令见文末[示例清单](#示例清单)

## 1. 安装与 crate 选择

Workspace 中各 crate 的职责：

| crate | 何时使用 |
|---|---|
| `playact2` | 核心引擎、内置节点、`#[derive(BTNode)]`、运行时与黑板；零第三方依赖 |
| `playact2-xml` | 读写 BT.CPP v4 兼容 XML |
| `playact2-config` | 读写 JSON / YAML / TOML / RON 树定义 |
| `playact2-script` | 脚本表达式、脚本节点、脚本前后置条件、`TestNode` |
| `playact2-monitor` | 自有监控协议（WebSocket + JSON，`protocol_version = 1`） |
| `playact2-logger` | JSON Lines 事件日志、统计观察者与离线回放 |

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
```

## 2. 核心概念

- **`Status` 与 `NodeState`**：`Status { Success, Failure, Running, Skipped }` 是节点返回结果；`NodeState` 还包含 `Idle`，用于运行时状态记录与快照。
- **`Blackboard` + `Key<T>`**：黑板是类型化键值存储，`Key<T>` 在读写时提供编译期/运行期类型检查。
- **端口**：节点声明 `Input<T>` / `Output<T>` / `InOut<T>`，值来自字面量、默认值或 `{key}` 黑板指针。
- **`NodeContext`**：节点 tick 时获得的上下文，提供黑板访问、`tick_child`/`halt_child`、时钟/执行器、事件通知与 `tick_seq`。
- **`NodeBuilder` / `TreeBuilder`**：组合器辅助函数（`seq()`、`fallback()`、`sleep(50)` 等）与 `node(...)` 返回 `NodeBuilder`，交给 `TreeBuilder` 组装为 `Tree`。
- **`TreeDefinition` / `Factory`**：与具体运行实例解耦的树定义与节点注册表，供 XML/配置加载与多树文档实例化使用。
- **`Tree`**：arena 存储的运行实例，提供 `tick_once`、`halt`、观察者、运行期 Guard/Hook、快照、备份恢复等能力。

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

- `#[derive(BTNode)]` 会生成 `Default`、`NodeManifest` 与 `FromPortValues`，端口名默认与字段名一致。
- 端口的黑板 key 默认就是端口名（`Input<u32>` 对应 `Key::<u32>::new("target")`）。
- `MoveTo::default()` 里输入端口是必填的；示例中先写入 `target` 再 tick。

## 4. 定义与注册节点

### 4.1 宏派生节点（推荐）

```rust
#[derive(BTNode)]
#[node(name = "ReadBattery", kind = "condition")]
struct ReadBattery {
    #[port(input)]
    threshold: Input<i64>,
    #[port(inout)]
    level: InOut<i64>,
    #[port(output)]
    ok: Output<bool>,
}
```

- `kind` 可取 `action`、`condition`、`decorator`、`control` 等（与 `NodeKind` 一致）。
- `Input<T>`：`get(ctx)`（必填，缺失报错）、`get_optional(ctx)`；可用 `.optional()`、`.with_default(...)` 配置。
- `Output<T>` / `InOut<T>`：`set(ctx, value)` 会写入黑板并发出 `BlackboardChanged` 观察者事件。
- 通过 `Factory::register_ports::<T>()` 或 `Factory::register::<T>()` 注册到工厂，即可从 XML/配置按节点名实例化。

标量端口（`i32`/`i64`/`u64`/`usize`/`f64`/`bool`/`String`）在 XML/配置/端口解析阶段支持：

- 字面量：`<Repeat num_cycles="3"/>`
- 黑板指针：`<Repeat num_cycles="{cycle_count}"/>`（需要对应类型黑板条目）
- 前导 `=` 写法：`num_cycles="=cycle_count"`

脚本条件属性（`_failureIf` 等）规则见[第 10 节](#10-脚本引擎与脚本节点)。

### 4.2 闭包/简易节点

不想为每个简单动作写结构体时，可以注册闭包：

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

如果节点需要端口（包括 `{key}` 指针），使用 `register_simple_action_with_ports` / `register_simple_condition_with_ports` / `register_simple_decorator_with_ports` 搭配 `SimplePorts`：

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

### 4.3 从定义实例化

```rust
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Sequence").with_child(NodeDef::new("Adder").with_port("delta", "5")),
);
let mut tree = factory.instantiate_tree(&def)?;
// 需要注入时钟/执行器/观察者/黑板时：
let mut tree = factory.instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))?;
```

`Factory::instantiate_tree_with` 接收一个 `TreeBuilder` 变换闭包，可用于注入 `ManualClock`、`ManualExecutor`、观察者或已有黑板。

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

`Tree` 还提供 `tick_until_complete`、`tick_seq` 等宿主循环辅助方法；在异步/实时循环中可自行控制 tick 节奏。

### 5.2 观察者

实现 `Observer::on_event(&mut self, event: &ObserverEvent)`，可看到：

- `NodeStateChanged`（含 `node`/`old`/`new`/`tick_seq`）
- `TreeTickStarted` / `TreeTickFinished`
- `BlackboardChanged`（`Written(ValueView)` / `Removed`）
- `NodeError`

需要引擎时钟元数据时实现 `on_event_with_meta(event, meta: &EventMeta)`（默认转发到 `on_event`）：
`meta.timestamp` 为注入时钟时刻，`meta.elapsed` 为自树构建起的耗时，`meta.tick_duration` 在 `TreeTickFinished` 上为本次根 tick 耗时；也可在 tick 后调用 `tree.last_tick_duration()`。`on_tree_snapshot(&TreeSnapshot)` 在树构建完成或运行期 `add_observer` 时回调；`flush()` 用于统一刷出。

安装方式：

```rust
let mut tree = TreeBuilder::new()
    .with_observer(Box::new(my_observer))
    .build(root)?;
let id = tree.add_observer(Box::new(another_observer)); // 运行期追加
tree.remove_observer(id);                               // 运行期移除
```

`playact2-monitor` 和 `playact2-logger` 都通过该接口接入。

### 5.3 注入时钟与执行器

`TreeBuilder::with_clock(Box<dyn Clock>)` / `with_executor(Box<dyn Executor>)` 可注入确定性实现：

- 核心导出 `ManualClock`（`clock.advance(Duration)`）与 `ManualExecutor`，用于测试时间相关节点（`Sleep`/`Timeout`/`Delay`/`Finally` 的 halt 超时等）。
- 自定义 `Clock` 只需实现 `now(&self) -> Instant`。

### 5.4 运行期 Guard / Hook

运行期可以对任意节点追加前置守卫与后置钩子（也支持 XML 脚本条件编译生成）：

```rust
let root = tree.root_id();
let guard_id = tree.add_guard_with_id(root, Box::new(SkipGuard))?;
let hook_id = tree.add_hook_with_id(root, Box::new(LogHook { log }))?;

assert_eq!(tree.tick_once()?, NodeState::Skipped);
tree.remove_guard(root, guard_id)?;
tree.remove_hook(root, hook_id)?;
```

- `Guard::check` 返回 `GuardOutcome::{Continue, Skip, Failure, Success}`；`scope()` 默认 `Always`，可改为 `ActivationOnly`。
- `Hook` 提供 `before_tick`、`after_tick(ctx, status)`、`after_halt` 回调；`after_tick_override(ctx, status) -> Result<Option<Status>, _>` 可覆盖本次状态，`after_tick_with_duration(ctx, status, duration)` 可取得节点 `tick()` 耗时。
- `Tree::subscribe_status_change(node, |change, meta| ...)` 提供逐节点状态订阅，返回 RAII `StatusSubscription`（`cancel()` 或 drop 后停止回调）。
- `Tree::set_tick_monitor_callback(node, |info| ...)` 在节点真实 `tick()` 成功后回调 `TickMonitorInfo { node, status, duration, timestamp, tick_seq }`；`clear_tick_monitor_callback(node)` 清除。
- 还提供 `clear_guards(node)` / `clear_hooks(node)` 批量清理。

### 5.5 快照、访问器与备份恢复

```rust
let tree_snapshot = tree.tree_snapshot();              // 节点状态/路径/结构
let bb_snapshot = tree.blackboard_snapshot();           // 黑板条目快照
tree.apply_visitor(|node_snapshot| println!("{} {:?}", node_snapshot.full_path, node_snapshot.state));

let backup = tree.blackboard_backup();
tree.set_blackboard(&Key::<i32>::new("x"), 99)?;
tree.restore_blackboard(&backup);                       // 恢复条目并通知观察者
```

`Tree::apply_visitor` 按深度优先访问全部节点；`tree_snapshot`/`blackboard_snapshot` 可直接交给监控层做初始同步。

### 5.6 可中断 sleep / 唤醒信号

```rust
let signal = tree.wake_up_signal();
std::thread::spawn(move || {
    std::thread::sleep(Duration::from_millis(10));
    signal.emit();
});
let woken = tree.sleep(Duration::from_secs(1)); // true=收到信号，false=超时
assert!(woken);
```

也可直接调用 `tree.emit_wake_up_signal()`；预先发出的信号会被下一次 `tree.sleep(...)` 立即消费。`WakeUpSignal` 可独立克隆使用（`emit` / `wait_timeout`）。

## 6. 内置节点速查

内置节点已通过 `Factory::register_builtins()` 注册，也可用 `NodeBuilder` 辅助函数直接构建。

- **控制节点**：`Sequence`、`Fallback`、`ReactiveSequence`、`ReactiveFallback`、`Parallel`、`ParallelAll`、`IfThenElse`、`WhileDoElse`、`Switch2`..`Switch6`、`SequenceWithMemory`（别名 `SequenceStar`）、`TryCatch`、`Finally`、`ManualSelector`、`AsyncSequence`、`AsyncFallback`。
- **装饰节点**：`Inverter`、`ForceSuccess`、`ForceFailure`、`Repeat`、`RetryUntilSuccessful`、`RunOnce`、`KeepRunningUntilFailure`、`Timeout`、`Delay`、`SkipUnlessUpdated`、`WaitValueUpdate`。
- **动作/条件**：`AlwaysSuccess`、`AlwaysFailure`、`Sleep`、`SetBlackboard`、`UnsetBlackboard`、`WasEntryUpdated`。
- **Loop/队列**：`LoopInt`、`LoopBool`、`LoopDouble`、`LoopString`、`PopFromQueue<T>`、`QueueSize<T>`、`ConsumeQueue<T>`（配合 `SharedQueue<T>`，使用 `Factory::register_ports_as::<T>(name)` 自定义名称）。
- **子树**：`SubTree`（XML `<SubTree ID="...">` 或 `subtree("Id")`，见第 9 节）。

常用 builder 辅助函数：

```rust
seq() / fallback() / reactive_seq() / reactive_fallback()
parallel(success_count, failure_count) / parallel_all(max_failures)
if_then_else() / while_do_else()
always_success() / always_failure() / sleep(50) / timeout(500) / delay(100)
repeat(3) / retry_until_successful(5) / run_once(false) / keep_running_until_failure()
inverter() / force_success() / force_failure()
try_catch(false) / finally() / sequence_with_memory()
switch2() .. switch6()
manual_selector(repeat_last_selection, "selection")
async_sequence() / async_fallback()
set_blackboard("key", "value") / unset_blackboard("key")
was_entry_updated("key") / skip_unless_updated("key") / wait_value_update("key")
```

`ManualSelector` 可以通过 `selection` 端口选择子节点（索引或 `SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED` 或 `{key}` 黑板值），切换选择会中止旧的运行子节点。`AsyncSequence`/`AsyncFallback` 在子节点同步完成后会逐 tick 让出，便于宿主循环响应外部事件。

## 7. XML 加载与写出

完整源码：[`crates/playact2-xml/examples/load_tree.rs`](../crates/playact2-xml/examples/load_tree.rs)；详细规则见 [`docs/design/xml-loader.md`](design/xml-loader.md)。

```rust
use playact2::TreeLoader;
use playact2_xml::{XmlLoader, XmlWriter};

let loader = XmlLoader::new();
let def = loader.load(xml_text)?;                          // 单树（TreeLoader trait）
let document = loader.load_document(xml_text)?;            // 多树文档（main + subtrees）
let document = XmlLoader::with_base_dir("trees").load_document_file("main.xml")?;

let mut factory = playact2::Factory::new();
factory.register_builtins()?;
document.register_subtrees(&mut factory)?;
let mut tree = factory.instantiate_tree(&document.main)?;

let xml = XmlWriter::new()
    .with_default_namespace("urn:playact2:example")
    .write(&document.main)?;
// 或使用便捷函数：playact2_xml::write_xml(&def)?
```

支持要点：

- `BTCPP_format="4"` 校验、XML 默认/前缀命名空间、`_description`/`_fullpath`/`_uid` 等元数据属性忽略。
- `<include path="..."/>`：默认按基础目录解析；远程/自定义来源可实现 `IncludeResolver`。
- `<SubTree ID="Sub" port="{x}">` 端口重映射在加载期展开。
- `<TreeNodesModel>` 模型解析：`loader.load_models(xml)` / `load_models_file(path)`；写出 `XmlWriter::write_node_models` 或 `write_nodes_model_xml`。
- 可插拔文档校验：`XmlLoader::with_validator(...)`。
- 严格必填端口校验：`XmlLoader::with_strict_subtree_ports()`。
- 脚本前置/后置条件属性：`XmlLoader::new().with_script_conditions()` 需显式开启，具体编译器通过 `Factory::set_condition_compiler` 注入（见第 10 节）。

## 8. 配置格式（JSON / YAML / TOML / RON）

完整源码：[`crates/playact2-config/examples/load_config.rs`](../crates/playact2-config/examples/load_config.rs)；详细规则见 [`docs/design/config-loaders.md`](design/config-loaders.md)。

JSON 多树文档示例：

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

- `ConfigFormat::{Json, Yaml, Toml, Ron}`，`load_tree_file`/`load_tree_document_file` 会按扩展名推断格式。
- 支持端口顺序保留、`subtree` 引用节点、`models`/`metadata`、可插拔 `ConfigValidator`。
- `SetBlackboard` 端口写入的是字符串值；读取时使用对应 `Key<String>`（或选择具备类型转换的节点/脚本）。

## 9. 子树

- **加载期展开（XML/配置）**：`<SubTree ID="Sub" ...>` 在 `XmlLoader`/`ConfigLoader` 加载后是 `NodeDefKind::SubTreeRef { tree_id }`。多树文档通过 `document.register_subtrees(&mut factory)` 注册所有子树定义，再实例化主树；运行期会展开为 `SubTree` 包装节点。
- **运行时解析与重映射**：`Factory::register_tree_definition(&def)` + `NodeDefKind::SubTreeRef`；默认按包装名规则运行，可选 `factory.set_runtime_subtree_remapping(true)` 启用端口 `{port}`/字面量重映射，`factory.set_strict_subtree_ports(true)` 校验模型必填端口。详见 [`docs/design/subtree-runtime.md`](design/subtree-runtime.md)。
- **直接构建**：`subtree("Sub")` 构建 `SubTree` 节点，但需要树定义中预先注册或使用 `TreeDefinition` 流程。

## 10. 脚本引擎与脚本节点

完整源码：[`crates/playact2-script/examples/script_nodes.rs`](../crates/playact2-script/examples/script_nodes.rs)；语法与兼容细节见 [`docs/design/scripting.md`](design/scripting.md)。

```rust
use std::sync::Arc;
use playact2_script::{ScriptConditionNode, ScriptEnums, ScriptNode};

let enums = Arc::new(
    ScriptEnums::new()
        .with_enum("BATT", 1)
        .with_enum("CONTROLLER", 2),
);

let script = ScriptNode::new("count += 1; label := 'count=' .. count")?
    .with_enums(Arc::clone(&enums));
let condition = ScriptConditionNode::new("device == BATT")?.with_enums(enums);

let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(seq().child(node(script)).child(node(condition)))?;
tree.tick_once()?;
```

可用节点与能力：

- `ScriptNode`：执行脚本并修改黑板，返回 `Success`；脚本对黑板的写入会发出 `BlackboardChanged` 观察者事件。
- `ScriptConditionNode`：按表达式真值返回 `Success`/`Failure`。
- `PreconditionNode`：前置条件装饰节点，条件不满足返回 `Failure`。
- `TestNode`：可配置测试/模拟节点，支持从 BT.CPP 兼容 JSON 加载替换规则（`ScriptFactoryExt::load_test_node_substitutions*`）。
- `ScriptEnums`：枚举常量表；变量优先于枚举常量。
- `ScriptFunctions` / `ScriptEnv::call_function`：自定义共享函数，内置函数优先。
- 工厂集成：`ScriptFactoryExt::register_script_nodes_with_functions(...)` 批量注册 `Script`/`ScriptCondition`/`Precondition`/`TestNode` 到 `Factory`，`set_script_condition_compiler_with_functions(...)` 为 XML 的前后置条件属性提供编译器。
- 词法/表达式子集：`:=`/`=`、复合赋值（含 `%=`/`&=`/`|=`/`^=`）、`//` 与 `/* ... */` 注释、字符串转义、`@` 前缀标识符、链式比较、三元/位运算/`..` 拼接、内置函数 `abs`/`min`/`max`/`int`/`double`/`string`。当前不支持脚本内函数声明/类型声明（按设计表达式子集）。

## 11. 监控协议（WebSocket + JSON）

完整源码：[`crates/playact2-monitor/examples/monitor_server.rs`](../crates/playact2-monitor/examples/monitor_server.rs)；协议字段、消息表与 JSON Schema 见 [`docs/design/monitoring-protocol.md`](design/monitoring-protocol.md)。

监控协议为**单一协议**，当前 `protocol_version = 1`（保留版本字段用于后续兼容演进），同时提供观测与交互控制：

```rust
use playact2_monitor::{Monitor, MonitorServer, MonitorServerConfig};

let monitor = Monitor::new();
let mut tree = TreeBuilder::new()
    .with_observer(Box::new(monitor.observer()))
    .build(root)?;
monitor.set_tree_snapshot(tree.tree_snapshot());
monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

// 推荐宿主循环：before_tick 处理暂停/单步/断点等控制状态
while running && !finished {
    if monitor.before_tick(&mut tree) {
        tree.tick_once()?;
    }
}

let server = MonitorServer::bind(MonitorServerConfig::loopback(1667), monitor.clone()).await?;
tokio::spawn(server.run_with_shutdown(shutdown_future));
```

按需配置：

- **录制/回放**：`monitor.start_recording()` / `stop_recording()` / `recorded_events()`；`Monitor::set_recording_limit(Some(n))` 限制事件数；`playact2_monitor::Replay` 支持离线回放与 JSON 持久化。
- **审计录制**：`monitor.audit_recording()` 返回 `AuditRecording`（初始树/黑板快照 + 每条带 `elapsed_us`/`tick_duration_us` 的事件 + 暂停/恢复/单步/断点/黑板编辑/halt 等控制命令审计）；`AuditReplay` 可从初始快照完整回放；协议端提供 `GetAuditRecording` 与 `SetEventTimestamps`（实时推送 `timestamped_event`）。
- **心跳/超时**：`MonitorServerConfig::with_heartbeat_interval(duration)` 周期发送 `heartbeat`；`with_handshake_timeout(duration)` 限制 `Hello` 握手等待时间。
- **自定义类型编解码**：实现 `MonitorValueCodec`，或使用 `JsonValueCodec<T>` 让自定义黑板值在监控 JSON 中可见/可编辑。
- **服务器配置**：默认仅监听 loopback；非 loopback 必须设置 token（`MonitorServerConfig::new(addr, Some(token))`）。
- **TLS（`wss://`）**：`MonitorServerConfig::with_tls_pem(...)` / `with_tls_files(cert, key)`（基于 rustls/ring）。
- **握手与协议**：客户端发送 `Hello` 后服务端返回 `Welcome` 与 `ControlState`；版本不匹配返回 `unsupported_protocol_version`。`playact2_monitor::protocol_schema()` 可生成包含 `protocol_version: 1` 与 capabilities 的 JSON Schema。
- **在线控制**：暂停/恢复/单步、事件断点、节点 tick 前/后断点、黑板 key 变更断点、在线黑板编辑/删除/清空、整树/节点 `halt`。

不接入交互能力时可直接调用 `tree.tick_once()`；此时监控仍会镜像/广播观察者事件与响应 `halt`。

## 12. 日志、统计与回放

完整源码：[`crates/playact2-logger/examples/jsonl_and_stats.rs`](../crates/playact2-logger/examples/jsonl_and_stats.rs)；详细行为见 [`docs/design/logger.md`](design/logger.md)。

```rust
let stats = StatisticsObserver::new();
let handle = stats.handle();
let tree = TreeBuilder::new()
    .with_observer(Box::new(JsonlLogger::to_file("run.jsonl")?))
    .with_observer(Box::new(stats))
    .build(root)?;

// 运行结束后：
let stats = handle.stats();
let lines = read_jsonl_file("run.jsonl")?;
let mut replay = LogReplay::new(lines);
let state = replay.finish();
println!("ticks={} root={:?}", state.tick_sequence, state.root_state);
```

- `JsonlLogger`：`new(writer)`、`to_file(path)`、`append_file(path)`、`to_rotating_file_with_backups(path, max_bytes, max_backups)`、`stdout()`；写文件/追加/轮转时自动持有 `<path>.lock` 跨进程文件锁。审计控制：`set_enabled`、`enable_transition_to_idle`、`set_timestamp_type(TimestampType::Absolute | Relative)`、`set_audit_metadata(true)`（写入 `tick_duration_us`）、`flush`；审计行可用 `read_audit_jsonl` / `read_audit_jsonl_file` 读取。
- 自定义类型：实现 `LogValueCodec` 或用 `JsonLogValueCodec<T>` 注册编解码。
- `StatisticsObserver`：统计树 tick 数与各节点状态计数、`current_status`、`last_result`、`transitions_count`、`last_timestamp`；支持 `path_to_uid`/`uid_to_path`、`get_statistics_by_path`/`get_statistics_by_uid`、`reset_statistics`；`handle()` 可跨线程读取。
- `LogReplay` / `LogReplayState`：逐行 `step()`、`seek(n)`、`finish()` 重建节点状态、黑板与错误。
- 其他内置 logger（对齐上游 v4）：`StdCoutLogger`（人类可读文本）、`MinitraceLogger`（Chrome Trace JSON）、`FileLogger2` + `read_btlog`/`read_btlog_file`（`.btlog` 二进制兼容）、`SqliteLogger`（可选 feature `sqlite`，SQLite 会话/节点/转换表与自定义回调）。
- 写入/序列化错误不会 panic，可通过各 logger 的 `last_error()` 查看（观察者回调不能返回错误）。

## 13. 示例清单

全部示例都可独立编译运行：

| 示例 | 命令 | 内容 |
|---|---|---|
| [`quick_start`](../crates/playact2/examples/quick_start.rs) | `cargo run -p playact2 --example quick_start` | `#[derive(BTNode)]`、黑板输入输出、`seq()` |
| [`simple_nodes`](../crates/playact2/examples/simple_nodes.rs) | `cargo run -p playact2 --example simple_nodes` | 闭包节点、`SimplePorts`、`{key}` 指针、`Factory` 实例化 |
| [`runtime_features`](../crates/playact2/examples/runtime_features.rs) | `cargo run -p playact2 --example runtime_features` | `ManualClock`、观察者、Guard/Hook、快照/访问器、黑板备份恢复、可中断 sleep |
| [`load_tree`](../crates/playact2-xml/examples/load_tree.rs) | `cargo run -p playact2-xml --example load_tree` | XML 多树文档、`<SubTree>`、默认命名空间写出 |
| [`load_config`](../crates/playact2-config/examples/load_config.rs) | `cargo run -p playact2-config --example load_config` | JSON 多树文档、Factory 实例化、YAML 写出 |
| [`script_nodes`](../crates/playact2-script/examples/script_nodes.rs) | `cargo run -p playact2-script --example script_nodes` | `Script`/`ScriptCondition`、`ScriptEnums`、黑板写入 |
| [`monitor_server`](../crates/playact2-monitor/examples/monitor_server.rs) | `cargo run -p playact2-monitor --example monitor_server` | `Monitor` 观察者、宿主循环、录制、WebSocket 服务与优雅关闭 |
| [`jsonl_and_stats`](../crates/playact2-logger/examples/jsonl_and_stats.rs) | `cargo run -p playact2-logger --example jsonl_and_stats` | JSON Lines 日志、`StatisticsObserver`、`LogReplay` |

一次性编译检查全部示例：

```bash
cargo check --workspace --examples
```

## 14. 常见问题与当前边界

- **为什么读取 `SetBlackboard` 写入的值报类型不匹配？** `SetBlackboard` 保存字符串值；请用 `Key<String>` 读取，或在脚本/自定义节点中做类型转换。
- **为什么 XML 里的 `_failureIf` 没生效？** 需显式调用 `XmlLoader::new().with_script_conditions()`，并在 `Factory` 上通过 `ScriptFactoryExt::set_script_condition_compiler_with_functions`（或核心 `Factory::set_condition_compiler`）注入编译器；核心不依赖脚本引擎。
- **黑板指针 `{key}` 类型不匹配怎么办？** 标量端口解析指针时要求黑板中实际值类型与端口类型一致；可先用脚本写入正确类型（如 `i64`/`f64`/`bool`/`String`）。
- **XML 远程 `<include>` / XSD**：核心提供 `IncludeResolver` 与 `XmlValidator` 扩展点，但未内置网络下载或 XSD/Schematron 校验器。
- **监控 TLS**：已支持 server 端 TLS 证书加载；暂不支持 mTLS 客户端证书与独立 TLS 握手超时。协议字段 `protocol_version` 目前仅接受 `1`。
- **脚本能力**：按设计为表达式子集，暂不支持脚本内函数声明/类型声明。
- **日志后端**：提供 JSON Lines 与统计/回放；SQLite/Minitrace 等重型后端未移植。
- **错误处理**：核心 API 统一返回 `Result<_, Error>`/`NodeError`，不 panic；观察者回调中的错误通过 `JsonlLogger::last_error()` 等接口查询。
- **`.codegraph/`**：本地索引目录未跟踪，不随提交发布。
