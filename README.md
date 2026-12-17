# playact2

[English](README.en.md) | 简体中文

借鉴 [BehaviorTree.CPP](https://github.com/BehaviorTree/BehaviorTree.CPP) v4（参考 4.11.2）行为语义的 **类型安全、接口抽象先行** 的 Rust 行为树引擎库。

> 不照搬 C++ API 与实现：保留经过验证的行为树运行语义（tick/halt 状态机、控制/装饰节点规则、黑板与端口、子树、XML 互操作），
> API、数据结构、错误处理与内部实现按 Rust 惯用方式重新设计。

📚 [完整使用指南](docs/usage.md) · 🧪 [可运行示例](#使用文档与示例) · 🔍 [与上游官方示例交叉验证](docs/design/upstream-examples-cross-validation.md) · 📐 [设计文档](#设计文档)

## 特性

- **类型安全**：`Key<T>` 类型化黑板键、`Input<T>` / `Output<T>` / `InOut<T>` 强类型端口、`Status`/`NodeState` 区分、`compile_fail` 契约测试（doc-test）。
- **接口抽象先行**：核心契约集中在 `playact2::api`（`Node`、`NodeContext`、`Observer`、`Guard`/`Hook`、`Clock`、`Executor`、`Blackboard`、`Factory`（含闭包注册 `register_simple_action`/`register_simple_condition`/`register_simple_decorator` 及带端口版本 `*_with_ports` + `SimplePorts`）、`TreeLoader` 等）。
- **运行时**：arena + `NodeId` 存储；`Tree::tick_once` / `tick_until_complete` / `halt` / `halt_node` / `tick_seq`；可注入 `Clock`（含确定性 `ManualClock`）、`Executor`（含确定性 `ManualExecutor`）、`Observer`（支持 `Tree::add_observer`/`remove_observer` 运行期追加与移除、`on_event_with_meta` 引擎时钟 `EventMeta` 时间戳/tick 耗时、`on_tree_snapshot` 与 `flush`）与运行期 `add_guard`/`add_guard_with_id`/`add_hook`/`add_hook_with_id`/`remove_guard`/`remove_hook`/`clear_guards`/`clear_hooks`；`Hook::after_tick_override`/`after_tick_with_duration` 可覆盖状态并读取节点 tick 耗时；`Tree::subscribe_status_change`（RAII 逐节点订阅）与 `Tree::set_tick_monitor_callback`/`clear_tick_monitor_callback`（tick 状态与耗时监控）、`Tree::last_tick_duration`；`Tree::set_blackboard` / `remove_blackboard` / `unset_blackboard` / `copy_blackboard_entry` 在变更时发出黑板观察者事件；`NodeContext::tick_seq` 暴露当前 tick 序号；`AsyncNodeAdapter` 把 `AsyncActionNode` 包装为普通 `Node`（start/poll/cancel 生命周期）；`Factory::instantiate_tree_with` 可注入自定义 `Clock`/`Executor`/`Observer`/`Blackboard`；`Tree::apply_visitor`、`blackboard_backup`/`restore_blackboard`、`Tree::sleep`/`emit_wake_up_signal`（`WakeUpSignal`）；结构化快照。
- **过程宏**：`#[derive(BTNode)]` 声明端口、生成 `NodeManifest`、`Default` 与 `FromPortValues`。
- **v1 核心节点（16 个）**：`Sequence`、`Fallback`、`ReactiveSequence`、`ReactiveFallback`、`Parallel`、`IfThenElse`、`WhileDoElse`、`Inverter`、`ForceSuccess`、`ForceFailure`、`RetryUntilSuccessful`、`Repeat`、`SubTree`、`AlwaysSuccess`、`AlwaysFailure`、`Sleep`（标量参数端口支持 `{key}` 黑板指针；附组合器函数 `seq()`、`fallback()`、`repeat(n)` 等）。
- **高级节点（5 个）**：`Timeout`、`Delay`、`RunOnce`、`KeepRunningUntilFailure`、`TryCatch`（全部支持 manifest/注册/XML 实例化）。
- **扩展控制节点**：`ParallelAll`、`Switch2`..`Switch6`、`SequenceWithMemory`（兼容别名 `SequenceStar`）、`Finally`、`ManualSelector`（无头黑板/端口选择）、`AsyncSequence`/`AsyncFallback`（同步完成子节点后逐 tick 让出；全部支持 manifest/注册/XML 实例化与组合器辅助函数）。
- **黑板操作与更新检测**：`SetBlackboard`、`UnsetBlackboard`、`WasEntryUpdated`、`SkipUnlessUpdated`、`WaitValueUpdate`；黑板为条目维护写入序号、支持类型安全复制/删除/清空与 `subscribe_entry`/`subscribe_key` 条目变更订阅（写/删/复制/清空回调，所有写入路径均触发）。
- **Loop 节点族**：`LoopInt`、`LoopBool`、`LoopDouble`、`LoopString` 支持静态分号队列、黑板 `Vec<T>` 复制、`SharedQueue<T>` 原地消费与 `String` 动态队列。
- **队列消费节点**：泛型 `PopFromQueue<T>`、`QueueSize<T>`、`ConsumeQueue<T>`（配合 `SharedQueue<T>`，使用 `Factory::register_ports_as::<T>(name)` 自定义名称注册）。
- **BT.CPP v4 兼容 XML**：`XmlLoader` 读取（`BTCPP_format="4"`、XML 默认/前缀命名空间、`<include>` 与自定义 `IncludeResolver`、可插拔文档校验 `XmlValidator`、`<SubTree>` 端口重映射展开、`<TreeNodesModel>` 模型/端口/`MetadataFields` 元数据解析、子树默认端口重映射与可选严格必填端口校验、`load_models`/`load_models_file`、多树文档 `load_document`/`load_document_file`、忽略 `_description`/`_fullpath`/`_uid` 元数据属性）与 `XmlWriter` 写出（子树边界提取/去重/改名、`TreeNodesModel` 与 `MetadataFields` 写出、`Factory::node_models()` + `write_nodes_model_xml` 生成模型文档、可选默认 `xmlns`、转义）；支持上游示例兼容 opt-in：`with_anonymous_trees()`、`with_main_tree(id)`、`with_runtime_subtrees()`。
- **前后置条件脚本**：XML 保留属性（`_failureIf`、`_successIf`、`_skipIf`、`_while`、`_onlyIf`、`_onStart`、`_onSuccess`、`_onFailure`、`_onHalted`、`_post`）通过可插拔 `ConditionCompiler` 编译为 `Guard`/`Hook`（`ScriptConditionCompiler` 位于 `playact2-script`）；核心新增 `GuardOutcome::Success` 与 `GuardScope`；XML 需 `XmlLoader::with_script_conditions()` 显式启用。
- **多格式配置**：`playact2-config` 提供 JSON / YAML / TOML / RON 的 `ConfigLoader`（实现 `TreeLoader`）与 `ConfigWriter`，支持端口顺序保留、`subtree` 引用节点、多树文档 `TreeDocument`（`subtrees` 列表 + `register_subtrees`）、`TreeNodesModel` 模型 `models` 与 `metadata` 字段往返、可插拔文本校验 `ConfigValidator`、按扩展名自动推断文件格式。
- **子树运行时解析**：`Factory::register_tree_definition` + `NodeDefKind::SubTreeRef` 在实例化时展开为 `SubTree` 包装节点（含递归检测与包装名规则）；可选 `Factory::set_runtime_subtree_remapping(true)` 启用端口 `{port}`/字面量重映射、嵌套复合与子树模型默认端口，`set_strict_subtree_ports(true)` 启用模型必填端口校验，包装节点保留条件属性；`Factory::unregister` / `unregister_tree_definition` 支持注销节点与子树定义，`registered_names` / `tree_definition_ids` 提供排序后的注册表查询。
- **自有监控协议**（不兼容 Groot2）：WebSocket + JSON + `schemars` JSON Schema；单一协议（当前统一 `protocol_version = 1`，保留版本字段便于后续演进）同时提供只读观测（树/黑板快照、状态事件流）与交互控制（暂停/恢复/单步、事件断点与节点 tick 前/后断点、黑板 key 变更断点、在线黑板编辑/删除/清空、在线 `halt` 整树/节点、事件录制与 `Replay` 离线回放/JSON 持久化）；**审计录制** `AuditRecording`（初始树/黑板快照 + 带 `elapsed_us`/`tick_duration_us` 的事件 + 暂停/断点/黑板编辑/halt 等控制命令审计）与 `AuditReplay`；协议 `get_audit_recording`、`set_event_timestamps`/`timestamped_event`（实时时间戳事件流）、可选心跳 `with_heartbeat_interval` 与 `with_handshake_timeout`；`MonitorValueCodec`/`JsonValueCodec<T>` 可为自定义黑板类型提供监控 JSON 编解码；默认 loopback、非 loopback 强制 token；可选 TLS（`wss://`，`with_tls_pem`/`with_tls_files`）；服务器支持 `run_with_shutdown` 优雅关闭（含中止活动连接任务）；可通过 `Monitor::with_buffer_capacities` 自定义广播缓冲容量，`set_recording_limit` 设置录制事件上限。
- **可选 logger**：`JsonlLogger`（JSON Lines 事件日志，支持覆盖/追加/按大小多代备份轮转文件与 `<path>.lock` 跨进程互斥、`set_enabled`/`enable_transition_to_idle`/`set_timestamp_type`/审计行 `AuditLogLine` 与 `read_audit_jsonl`，可通过 `LogValueCodec`/`JsonLogValueCodec<T>` 编码自定义黑板值）、`read_jsonl`/`LogReplay`（日志读回与离线状态重建）与 `StatisticsObserver`（节点/树统计，含 `current_status`/`last_result`/`transitions_count`/`last_timestamp`、按路径/NodeId 查询与 `reset_statistics`）；对齐上游内置 logger：`StdCoutLogger`、`MinitraceLogger`（Chrome Trace JSON）、`FileLogger2` + `read_btlog`/`.btlog` 二进制兼容、可选 feature `sqlite` 的 `SqliteLogger`（SQLite 会话/节点/转换表、追加会话、`additional_callback`、`exec_sql_statement`）。
- **可选脚本引擎**：`playact2-script` 提供类 BT.CPP 脚本表达式解析/求值（`:=`/`=`、复合赋值含 `%=`/`&=`/`|=`/`^=`、`//` 与 `/* ... */` 注释、字符串转义、`@` 前缀标识符、内置函数 `abs`/`min`/`max`/`int`/`double`/`string`、`ScriptEnv::call_function` / `ScriptFunctions` 共享自定义函数扩展、算术/逻辑/比较/三元/位运算与 `~` 按位取反/`..` 拼接、上游一致的位运算/比较优先级、类型化黑板适配、`ScriptEnums` 枚举常量表、`ScriptFactoryExt` 便捷注册与 TestNode/节点类型 JSON 替换规则）与 `Script`/`ScriptCondition`/`Precondition`/`TestNode` 节点（脚本对黑板的写入会发出 `BlackboardChanged` 观察者事件）。
- **核心零第三方依赖**；可选能力放在独立 crate。

## Workspace 结构

| crate | 说明 |
|---|---|
| `crates/playact2` | 核心库：抽象契约 `api`、真实运行时 `runtime`、内置节点 `builtin`、re-export `BTNode` 宏 |
| `crates/playact2-macros` | 过程宏：`#[derive(BTNode)]` |
| `crates/playact2-xml` | BT.CPP v4 兼容 XML 加载器与写出器（依赖 `roxmltree`） |
| `crates/playact2-config` | JSON / YAML / TOML / RON 树定义加载器与写出器（依赖 `serde` 生态） |
| `crates/playact2-monitor` | 自有监控协议（观测 + 交互控制 + 审计录制，单一协议），WebSocket + JSON（依赖 `tokio`、`tokio-tungstenite`、`serde`、`schemars`，可选 TLS 依赖 `rustls`/`tokio-rustls`/`rustls-pemfile`） |
| `crates/playact2-logger` | JSON Lines 事件日志、日志读回/离线回放与统计观察者，以及 StdCout/Minitrace/FileLogger2(.btlog)/可选 SQLite 日志器（默认依赖 `serde`、`serde_json`；feature `sqlite` 额外依赖 `rusqlite`） |
| `crates/playact2-script` | 脚本表达式解析/求值、`ScriptConditionCompiler` 与 `Script` / `ScriptCondition` / `Precondition` / `TestNode` 节点、TestNode JSON 替换规则（依赖核心 `playact2` 与 `serde_json`） |

## 快速开始

```toml
[dependencies]
playact2 = { path = "crates/playact2" }
```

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

### 组合与装饰节点（核心示例）

```rust
// 优先级决策：ReactiveFallback 每 tick 重新求值
let root = reactive_fallback()
    .named("commander")
    .child(seq().named("emergency").child(node(LowHealth)).child(node(DrinkPotion)))
    .child(seq().named("attack").child(node(EnemyAlive)).child(node(BasicAttack)))
    .child(node(Defend));

// 装饰节点：Repeat / Retry / Timeout（注入时钟）/ Finally / RunOnce
let tree = repeat(3).child(node(Work));
let tree = retry_until_successful(5).child(node(AccessNetwork));
let tree = timeout(500).child(node(LongTask));
let tree = finally().child(node(DoWork)).child(node(ReleaseResource));
let tree = run_once(true).child(node(Initialize));
```

更多组合/装饰/子树/游戏战斗案例见[使用指南](docs/usage.md)与[示例清单](#使用文档与示例)。

### XML 加载 / 写出

```rust
use playact2::TreeLoader;
use playact2_xml::{XmlLoader, write_xml};

let mut factory = Factory::new();
factory.register_builtins()?;
factory.register_ports::<MoveTo>()?;

let def = XmlLoader::new().load(xml_text)?;     // 或 XmlLoader::with_base_dir(dir).load(..) / load_file(path)
let mut tree = factory.instantiate_tree(&def)?;
let xml_out = write_xml(&def)?;
```

### 监控协议

```rust
use playact2_monitor::{Monitor, MonitorServer, MonitorServerConfig};

let monitor = Monitor::new();
let mut tree = TreeBuilder::new()
    .with_observer(Box::new(monitor.observer()))
    .build(root)?;
monitor.set_tree_snapshot(tree.tree_snapshot());
monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

// 交互式宿主循环（单一协议，当前 protocol_version = 1）；不使用交互能力时直接 tree.tick_once() 即可
while monitor.before_tick(&mut tree) {
    tree.tick_once()?;
}

let server = MonitorServer::bind(MonitorServerConfig::loopback(1667), monitor.clone()).await?;
tokio::spawn(server.run());
```

### 日志与统计

```rust
use playact2_logger::{JsonlLogger, StatisticsObserver};

let stats = StatisticsObserver::new();
let handle = stats.handle();
let tree = TreeBuilder::new()
    .with_observer(Box::new(JsonlLogger::to_file("run.jsonl")?))
    .with_observer(Box::new(stats))
    .build(root)?;
```

### 脚本节点

```rust
use playact2_script::ScriptNode;

let script = ScriptNode::new("count += 1; label := 'n=' .. count")?;
let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(node(script))?;
tree.tick_once()?;
```

## 使用文档与示例

- 📖 [使用指南](docs/usage.md)：安装与 crate 选择、自定义节点、运行时与审计、**组合节点**、
  **装饰节点与 Loop**、**子树**、XML/配置、脚本、监控、日志、**游戏战斗案例**、
  **决策与执行分离（长时/延迟任务、取消与抢占）**与常见问题（含丰富代码片段）。
- 🔍 [与上游 v4.11.2 官方示例交叉验证](docs/design/upstream-examples-cross-validation.md)：10 个上游示例的
  行为对照、opt-in XML 选项与差异说明。
- 可运行示例（全部通过 `cargo check --workspace --examples` 编译检查）：

| 示例 | 运行命令 | 内容 |
|---|---|---|
| `playact2::quick_start` | `cargo run -p playact2 --example quick_start` | 派生自定义节点、黑板输入输出、`seq()` |
| `playact2::battle_commander` | `cargo run -p playact2 --example battle_commander` | **游戏战斗指挥案例**：`ReactiveFallback` 优先级 AI、强类型端口节点、回合制战斗模拟与日志 |
| `playact2::decision_execution_split` | `cargo run -p playact2 --example decision_execution_split` | **决策/执行分离案例**：`AsyncNodeAdapter` + `ThreadExecutor` 长时任务、延迟任务、告警抢占与协作式取消 |
| `playact2::composite_nodes` | `cargo run -p playact2 --example composite_nodes` | **组合节点示例**：Sequence/Fallback/ReactiveSequence/Parallel/ParallelAll/Switch2/IfThenElse/WhileDoElse |
| `playact2::decorator_nodes` | `cargo run -p playact2 --example decorator_nodes` | **装饰节点示例**：Inverter/ForceSuccess/ForceFailure/Repeat/RetryUntilSuccessful/RunOnce/Timeout/Delay/Finally/ManualSelector |
| `playact2::simple_nodes` | `cargo run -p playact2 --example simple_nodes` | 闭包节点、`SimplePorts`、`{key}` 指针 |
| `playact2::runtime_features` | `cargo run -p playact2 --example runtime_features` | 注入时钟、观察者、运行期 Guard/Hook、快照/备份恢复、可中断 sleep |
| `playact2-xml::load_tree` | `cargo run -p playact2-xml --example load_tree` | XML 多树文档、`<SubTree>`、默认命名空间写出 |
| `playact2-xml::subtree_usage` | `cargo run -p playact2-xml --example subtree_usage` | **子树使用示例**：子树定义、端口重映射、子树边界与报告输出 |
| `playact2-config::load_config` | `cargo run -p playact2-config --example load_config` | JSON 多树文档、Factory 实例化、YAML 写出 |
| `playact2-script::script_nodes` | `cargo run -p playact2-script --example script_nodes` | `Script`/`ScriptCondition`、枚举表 |
| `playact2-monitor::monitor_server` | `cargo run -p playact2-monitor --example monitor_server` | 监控观察者、录制、WebSocket 服务与优雅关闭 |
| `playact2-logger::jsonl_and_stats` | `cargo run -p playact2-logger --example jsonl_and_stats` | JSON Lines 日志、统计观察者、`LogReplay` |

```bash
cargo check --workspace --examples
cargo test -p playact2-xml --test upstream_examples
```

## 设计文档

- [核心抽象层契约](docs/design/milestone-1-abstractions.md)
- [与上游 v4.11.2 官方示例交叉验证](docs/design/upstream-examples-cross-validation.md)
- [自有监控协议（观测 + 交互控制）](docs/design/monitoring-protocol.md)
- [BT.CPP v4 兼容 XML 加载器与写出器](docs/design/xml-loader.md)
- [可选日志器与统计观察者](docs/design/logger.md)
- [高级内置节点](docs/design/advanced-nodes.md)
- [脚本表达式引擎与 Script 节点](docs/design/scripting.md)
- [扩展控制节点（ParallelAll/Switch2-6/SequenceWithMemory）](docs/design/extra-control-nodes.md)
- [黑板操作与更新检测节点](docs/design/blackboard-actions.md)
- [Finally 控制节点](docs/design/finally.md)
- [Loop 节点族](docs/design/loop-nodes.md)
- [队列消费节点（PopFromQueue/QueueSize/ConsumeQueue）](docs/design/queue-nodes.md)
- [前后置条件（脚本属性 + Guard/Hook 编译）](docs/design/conditions.md)
- [Async 适配器（AsyncNodeAdapter）](docs/design/async-adapter.md)
- [配置格式加载器与写出器（JSON/YAML/TOML/RON）](docs/design/config-loaders.md)
- [TestNode（可配置测试/模拟动作节点）](docs/design/test-node.md)
- [运行期 Guard/Hook 注入](docs/design/runtime-injection.md)
- [SubTreeRef 运行时解析](docs/design/subtree-runtime.md)

## 与上游的主要差异（有意改进）

- `Status { Success, Failure, Running, Skipped }` 与引擎态 `NodeState { Idle, Running, Success, Failure, Skipped }` 分离（节点不能返回 `Idle`；控制节点可传播 `Skipped` 并记录为状态，观察者可见）。
- 前置/后置条件既可使用 Rust 原生 `Guard`/`Hook`，也可通过 `playact2-script::ScriptConditionCompiler` 编译 XML 脚本属性；`XmlLoader` 默认保持拒绝（向后兼容），需调用 `with_script_conditions()` 显式启用。
- 子树在共享黑板模型下于加载期展开重映射；`_autoremap` 视为恒等。与上游每子树独立黑板的差异见交叉验证报告。
- 脚本要求新变量使用 `:=` 创建，`=` 仅更新已有条目。
- 错误统一为 `Error` / `NodeError`（`Result`，不 panic）；核心零第三方依赖。

## 测试

```bash
cargo test --workspace
cargo test -p playact2-logger --features sqlite
```

当前共 **614 个集成测试 + 3 个 `compile_fail` doc-test**（默认特性，共 617 个；`--features sqlite` 额外运行 3 个 `SqliteLogger` 测试，共 620 个），覆盖核心契约/状态机、宏、内置/高级/扩展控制节点、闭包简易节点注册、黑板操作/事件/条目与类型化订阅/`keys()` 及更新检测节点、Loop 与队列消费节点、前后置条件脚本、XML（含命名空间、`TreeNodesModel` 元数据与 `MetadataFields`、模型生成、严格端口校验、子树默认端口重映射、自定义 `IncludeResolver`、可插拔 `XmlValidator` 与 `_description` 等元数据属性忽略）与 JSON/YAML/TOML/RON 加载写出（含模型与 `metadata` 往返、可插拔 `ConfigValidator`）、SubTreeRef 运行时解析（含可选端口重映射、模型默认端口与严格必填校验）、`Factory` 节点/子树注销与重新注册、节点替换规则（TestNode/节点类型）、运行期 Guard/Hook 注入、`Tree::halt_node` 子节点中止、`Tree::add_observer`/`remove_observer` 运行期观察者管理与 `tick_seq` 访问、监控协议（单一协议：观测 + 交互控制）与回放重建/JSON 持久化（含节点 tick 前/后断点暂停、黑板 key 变更断点、断点暂停期间在线黑板编辑/删除/清空并通知其他树观察者、自定义类型 `MonitorValueCodec` 编解码与在线编辑、在线 `halt` 整树/节点中止、服务器 `run_with_shutdown` 优雅关闭）、日志读取回放与统计（含自定义类型 `LogValueCodec` 编码）、脚本表达式引擎（含字符串转义、注释与复合赋值 `%=`/`&=`/`|=`/`^=`、内置函数、枚举常量表、链式比较与浮点容差、位运算/比较优先级、按位取反与科学计数法格式化、上游词法/求值兼容回归、TestNode JSON 替换规则）与 Script/ScriptCondition/Precondition/TestNode 节点；`ManualClock`/`ManualExecutor` 支持确定性时间与异步测试；**审计扩展**覆盖核心事件元数据（`EventMeta` 时间戳/tick 耗时，`Tree::last_tick_duration`）、逐节点状态订阅、tick monitor 回调与 `Hook::after_tick_override`/`after_tick_with_duration`、`JsonlLogger` 审计控制项/`AuditLogLine`/相对与绝对时间、`StatisticsObserver` 的 `last_timestamp`/路径与 UID 查询/`reset_statistics`、`StdCoutLogger`、`MinitraceLogger`、`FileLogger2` 与 `.btlog` 往返解析、`SqliteLogger`（feature `sqlite`）、监控 `AuditRecording`/`AuditReplay`/控制命令审计/时间戳事件流/心跳/握手超时，以及 **10 个上游 v4.11.2 官方示例的交叉验证**。

## 许可与归属

- 本项目采用 Apache-2.0。
- 接口与行为语义参考 [BehaviorTree.CPP](https://github.com/BehaviorTree/BehaviorTree.CPP)（MIT License），详见 [NOTICE](NOTICE)；未复制其 C++ 源码，测试与测试数据为独立编写。
