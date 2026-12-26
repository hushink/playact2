# 里程碑 1：核心抽象层设计

[English](milestone-1-abstractions.md) | 简体中文

> 目标：冻结 playact2 的核心接口与类型契约（类型安全、接口抽象先行），并用可执行的契约测试验证。
> 语义蓝本：BehaviorTree.CPP v4（参考 tag 4.11.2，`include/behaviortree_cpp/`、`src/`）。
> 原则：**借鉴其行为模型并改进；不照搬 C++ API 与实现**。
> 本里程碑**不实现**：内置节点、真实 Tree 运行时、过程宏、XML/外部格式加载器、脚本引擎、监控协议服务端。

## 1. 范围与 crate 布局

- 本里程碑只创建核心 crate：`crates/playact2`（std-only，核心零第三方依赖）。
- 后续里程碑：`crates/playact2-macros`（过程宏，re-export 自 `playact2`）、`crates/playact2-monitor`（自有监控协议）、`crates/playact2-xml` 等加载器。
- 模块分层：公共抽象全部位于 `playact2::api`，并在 crate 根 re-export；将来实现放在 `runtime` / `builtin` 等模块，不得反向暴露实现细节到抽象契约中。

## 2. 核心类型

### 2.1 状态：`Status` / `NodeState` / `TickOutcome`

- `Status { Success, Failure, Running, Skipped }`：节点 `tick()` 的返回值。不允许返回 `Idle`（引擎态）；包含 `Skipped` 以便控制/装饰节点像上游一样向上传播"全部子节点被跳过"的结果。
  > 实现期修订（里程碑 2）：原设计为三值（不含 `Skipped`），实现控制节点时发现无法传播 SKIPPED 语义，故补充 `Skipped`。
- `NodeState { Idle, Running, Success, Failure, Skipped }`：引擎维护的节点状态，默认 `Idle`。
  - `is_active()`：`Running | Success | Failure`（与上游 `isStatusActive` 一致：非 Idle 且非 Skipped）。
  - `is_completed()`：`Success | Failure`。
- `TickOutcome { Running, Success, Failure, Skipped }`：`NodeContext::tick_child` 的返回值（与 `Status` 一一对应，保留独立类型以表达引擎侧视角）。
- `From<Status> for NodeState`、`From<Status> for TickOutcome`、`TickOutcome::state() -> NodeState`。

### 2.2 错误：`Error` / `NodeError`

- 统一公开错误枚举 `Error`，变体按来源划分：
  - `Port(PortError)`：端口缺失/类型不匹配之外的值语义错误（`MissingValue`、`MissingRequired`）。
  - `Blackboard(BlackboardError)`：`TypeMismatch { key, expected, actual }`。
  - `Registry(RegistryError)`：`DuplicateName { name }`、`UnknownNode { name }`。
  - `Build(BuildError)`：结构/构建错误（消息型）。
  - `Node(NodeError)`：节点执行错误。
  - `Loader(LoaderError)`：外部格式加载错误（消息型）。
- `NodeError` 可包裹任意 `std::error::Error + Send + Sync + 'static`（`new(msg)` / `with_source(e)`），并可附带出错节点的完整路径（`.at(path)`，`node() -> Option<&str>`）。
  实现 `From<BlackboardError>` 与 `From<PortError>` 以便节点/闭包内直接 `?` 传播黑板与端口错误。
- 所有错误手写 `Display` / `std::error::Error`（含 `source()` 链），核心不引入 `anyhow` / `thiserror`。

### 2.3 黑板：`Key<T>` / `ValueView` / `Blackboard`

- `Key<T>`：运行时名称（`Cow<'static, str>`）+ 编译期类型 `T`（`PhantomData<fn() -> T>`）。同一名称的不同 `T` 是不同类型，传给黑板/端口的 API 时由编译器拒绝。
- `ValueView`：`Arc<dyn Any + Send + Sync>` 的只读值视图，`downcast_ref::<T>()`、`is::<T>()`、`type_name()`；`Clone` 廉价共享。
- `Blackboard`：`String -> ValueView`，值域为任意 Rust 类型 `T: Clone + Send + Sync + 'static`。
  - `get(&Key<T>) -> Result<Option<T>, BlackboardError>`：存在则 clone 返回。
  - `set(&Key<T>, T) -> Result<(), BlackboardError>`：同 key 已存不同类型时返回 `TypeMismatch`，不覆盖。
  - `remove(&Key<T>) -> Result<Option<T>, BlackboardError>`：类型不匹配时返回错误且不移除。
  - `contains(&str)`、`get_view(&str) -> Option<&ValueView>`、`keys() -> Vec<String>`（按名称排序返回全部键名）、`snapshot() -> BlackboardSnapshot`（按 key 排序，确定性）。
  - `clear() -> Vec<String>`：清空全部条目并按 key 排序返回被移除的条目名；每个条目触发订阅回调（`None`）。
  - `subscribe_entry(|key: &str, value: Option<&ValueView>| ...) -> BlackboardSubscription`：订阅全部条目变更，`set`/`copy_entry` 目标给 `Some(最新值视图)`，`remove`/`unset` 给 `None`；失败的写入/删除/复制（类型不匹配或源不存在）不触发；回调在写线程同步调用，按订阅顺序执行，释放/`unsubscribe()` 后不再触发。回调覆盖所有写入路径，包括 `blackboard_mut()` 直接修改与端口/节点写入。
  - `subscribe_key(&Key<T>, |Option<&T>| ...) -> BlackboardSubscription`：基于 `subscribe_entry` 的类型化便利包装，仅对同名 key 触发，写入值可 downcast 为 `T` 时给 `Some(&T)`，删除或类型不匹配给 `None`。
  - `Blackboard::clone()` 克隆条目与写入序号但不复制订阅；`Debug` 仅输出条目与序号。
  - 类型检查是运行时兜底（动态/重映射边界）；Rust 原生路径由 `Key<T>` 编译期保证。

### 2.4 端口：`Input<T>` / `Output<T>` / `InOut<T>`

- `PortDirection { Input, Output, InOut }`。
- 端口即节点结构体字段，内部持有关联黑板的 `Key<T>`：
  - `Input<T>`：`new(key)` 必填；`.optional()` 变为可选；`.with_default(v)` 设默认值。
    - `get(&dyn NodeContext) -> Result<T, Error>`：黑板有值→值；无值有默认→默认；否则 `PortError::MissingValue`。
    - `get_optional(&dyn NodeContext) -> Result<Option<T>, Error>`：有值/默认→`Some`；无值且可选→`Ok(None)`；无值且必填→`PortError::MissingRequired`。
  - `Output<T>`：`new(key)` 必填；`.optional()`；`set(&mut dyn NodeContext, value)` 写入黑板后发出 `ObserverEvent::BlackboardChanged(Written { key, ValueView })`。
  - `InOut<T>`：`new(key)` / `.optional()` / `.with_default(v)`，提供 `get` / `get_optional` / `set` / `modify(ctx, |v| ...)`（`modify` 读→闭包修改→写回并发事件）。
- `PortValue`：端口文本转换能力（类型按需实现），`from_port_str(&str) -> Result<Self, String>`、`to_port_str(&self) -> Result<String, String>`。核心为 `bool`、整数、浮点、`String` 提供实现（`bool` 兼容上游 `0/1`、`true/false/TRUE/FALSE/True/False`）。
- 注意：`NodeContext::blackboard_mut()` / `Tree::blackboard_mut()` 返回 `BlackboardMut` 守卫（只读 `Deref<Target = Blackboard>` 加显式写方法）；每次成功修改都会恰好发出一次 `BlackboardChanged` Observer 事件。端口 `set`、`SetBlackboard`/`UnsetBlackboard`、脚本写入、monitor 在线编辑与 `Tree` 的黑板方法都走同一条受控写路径；节点不应再手动发送 `BlackboardChanged`。

### 2.5 节点清单：`NodeManifest`

- `NodeKind { Action, Condition, Control, Decorator }`。类别选择：`Action` 与 `Condition` 是叶子节点（0 子节点；action 产生副作用/可返回 `Running`，condition 检查谓词且通常应只读并返回 `Success`/`Failure`）；`Decorator` 包裹恰好一个子节点；`Control` 协调多个子节点（默认至少 1 个子节点）。`#[node(kind = ...)]`、manifest `kind` 与 `Node::kind()` 必须一致；选择指南见[使用指南 4.1 节](../usage.zh-CN.md#41-自定义节点的-nodekind-选择)。
- `PortManifest`（`Copy` 静态数据）：`name`、`direction`、`type_id`、`type_name: TypeNameFn`（`fn() -> &'static str`，为保持 const 可构造；通过 `.type_name()` 读取具体类型名）、`required`（默认 true）、`default_value: Option<&'static str>`、`description`、`parse: Option<fn(&str) -> Result<Box<dyn Any + Send + Sync>, String>>`、`format: Option<fn(&dyn Any) -> Result<String, String>>`。
  - `PortManifest::new::<T>(name, direction)`（const）无文本转换器；`PortManifest::convertible::<T>(name, direction)`（const，要求 `T: PortValue`）填入转换函数。
  - `.required(bool)` / `.default_value(&'static str)` / `.description(&'static str)` 链式设置。
- `NodeManifestInfo`（`Copy`）：`name`、`kind`、`ports: &'static [PortManifest]`、`description`；`port(name) -> Option<&PortManifest>`。
- trait `NodeManifest { const MANIFEST: NodeManifestInfo; }`：由过程宏生成（手写亦可用）。

### 2.6 节点契约：`Node` / 分类 trait / `NodeContext`

- `NodeId(pub u32)`：arena 索引，由引擎分配。
- `Node: Send + 'static`（对象安全）唯一契约：
  - `fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError>`
  - `fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError>`
  - `fn kind(&self) -> NodeKind`
  - `fn validate_children(&self, child_count: usize) -> Result<(), BuildError>`（带默认实现：叶子 0、装饰器恰 1、控制节点至少 1；特殊约束的控制节点覆盖，如 IfThenElse/WhileDoElse 要求 2 或 3）
- 分类 trait 约定：`ControlNode` / `DecoratorNode` / `LeafNode` / `ActionNode` / `ConditionNode` 的实现者其 `kind()` 与 manifest 的 `kind` 必须对应一致。
- 分类标记 trait（构建期用于结构约束校验；实现者须与 `kind()`/manifest 一致）：
  - `ControlNode: Node`（子节点数量由具体控制节点决定）、`DecoratorNode: Node`（恰 1 个子节点）、`LeafNode: Node`（0 子节点），`LeafNode` 下分 `ActionNode: LeafNode`、`ConditionNode: LeafNode`。
- `NodeContext`（对象安全 trait，由引擎实现）：
  - 元信息：`node_id() -> NodeId`、`name() -> &str`、`full_path() -> &str`、`child_count() -> usize`。
  - 子节点调度：`tick_child(index) -> Result<TickOutcome, NodeError>`（越界为 `NodeError`）、`halt_child(index) -> Result<(), NodeError>`。
  - 数据：`blackboard() -> &Blackboard`、`blackboard_mut() -> BlackboardMut<'_>`（受控写入会发出 `BlackboardChanged`）。
  - 扩展点：`notify(ObserverEvent)`、`emit_wake_up_signal()`（唤醒阻塞在 `Tree::sleep` 的宿主；默认空实现）、`clock() -> &dyn Clock`、`executor() -> &dyn Executor`、`tick_seq() -> u64`（当前 tick 序号，自定义上下文默认返回 0）。

### 2.7 观察者：`Observer`

- 同步回调 trait：`fn on_event(&mut self, event: &ObserverEvent)`。
- `ObserverEvent`：
  - `NodeStateChanged(NodeStateChange { node: NodeId, old: NodeState, new: NodeState, tick_seq: u64 })`
  - `TreeTickStarted { sequence: u64 }`
  - `TreeTickFinished { sequence: u64, root_state: NodeState }`
  - `BlackboardChanged(BlackboardChange { key: String, kind: Written(ValueView) | Removed })`
  - `NodeError(NodeErrorEvent { node: NodeId, message: String })`
- 只读快照类型：`NodeSnapshot`、`TreeSnapshot { root, nodes }`、`BlackboardSnapshot { entries }`（按 key 排序）。

### 2.8 前置/后置条件：`Guard` / `Hook`

- `Guard: Send + 'static`：`fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError>`。
- `GuardOutcome { Continue, Skip, Failure }`。
- `Hook: Send + 'static`（全部带默认空实现）：
  - `before_tick(ctx)`、`after_tick(ctx, status)`、`after_halt(ctx)`。
- 由构建期附加到任意节点；执行顺序见第 4 节。

### 2.9 时间与执行：`Clock` / `Executor`

- `Clock: Send + Sync { fn now(&self) -> Instant; }`；`SystemClock` 返回 `Instant::now()`。
- `ManualClock`：手动推进的测试时钟（`new`/`advance(Duration)`/`set_elapsed(Duration)`/`elapsed()`）；`Clone` 共享同一状态，`now()` 返回创建时刻 + 已推进偏移，可用于确定性测试 `Sleep`/`Delay`/`TestNode` 延迟等。
- `CancelToken`：`Arc<AtomicBool>`，`cancel()` / `is_cancelled()`（协作式取消）。
- `Task: Send + Sync { fn cancel(&self); fn is_finished(&self) -> bool; }`。
- `Executor: Send + Sync { fn spawn(&self, task: Box<dyn FnOnce(CancelToken) + Send + 'static>) -> Result<Box<dyn Task>, NodeError>; }`。
- `ThreadExecutor` 基于 `std::thread`；`ManualExecutor` 为确定性测试执行器（任务入队，`pending()` 查看队列、`run_next()`/`run_all()` 同步运行并返回是否/运行数量，支持 `Task::cancel` 协作取消与完成后 `is_finished()`；`Clone` 共享状态）。
- `ThreadExecutor`：基于 `std::thread`，任务结束（含 panic 展开）后 `is_finished()` 为 true；`cancel()` 仅设置协作取消标志。
- `AsyncActionNode: Send + 'static`：`start(ctx)` / `poll(ctx) -> Result<Status, NodeError>` / `cancel(ctx)`；由引擎适配层包装为普通 `Node`（首次 tick 调 `start`，后续调 `poll`，halt 调 `cancel`）。

### 2.10 注册表：`Factory`

- `Factory::new()`；`register::<T>()` 要求 `T: Node + NodeManifest + Default`，使用 `T::MANIFEST` 与 `Box::new(T::default())`。
- `register_with::<T>(RegisterOptions { allow_replace })` 显式覆写。
- `register_builder(manifest: NodeManifestInfo, build)` / `register_builder_with(manifest, build, options)`：`build: Fn() -> Result<Box<dyn Node>, Error> + Send + Sync + 'static`。
- 闭包简易节点注册（对应上游 `registerSimpleAction`/`registerSimpleCondition`/`registerSimpleDecorator`）：
  - `register_simple_action(name: &'static str, Fn(&mut dyn NodeContext) -> Result<Status, NodeError>)`（`NodeKind::Action`，无端口）；
  - `register_simple_condition(name, Fn(&mut dyn NodeContext) -> Result<Status, NodeError>)`（`NodeKind::Condition`，无端口）；
  - `register_simple_decorator(name, Fn(Status, &mut dyn NodeContext) -> Result<Status, NodeError>)`（`NodeKind::Decorator`；引擎先 tick 唯一子节点并把其结果传入闭包，halt 时中止子节点）；
  - 闭包要求 `Send + Sync + 'static`，可通过 `NodeContext` 读写黑板、时钟与子节点；`halt` 对 action/condition 为空操作。
- 带端口闭包节点：`register_simple_action_with_ports` / `register_simple_condition_with_ports` / `register_simple_decorator_with_ports` 接收 `NodeManifestInfo`，闭包额外获得 `SimplePorts`：
  - `SimplePorts::get<T>` / `get_optional<T>` 按与宏生成 `Input<T>` 相同规则解析端口（`{key}`/`=` 指针读黑板，字面量/manifest 默认值作为缺省）；
  - `SimplePorts::set<T>` 写入输出端口（必须 `{key}`/`=` 指针）并发出 `BlackboardChanged` 观察者事件；`raw(name)` 返回原始端口文本；
  - 节点构建时执行 `validate_ports`（未知/缺失必填端口报错）。
- 重名默认返回 `RegistryError::DuplicateName`；`allow_replace = true` 才替换。
- 查询：`manifest(name) -> Option<NodeManifestInfo>`、`node_models() -> Vec<NodeModel>`（由全部已注册 manifest 生成 `TreeNodesModel` 模型，按注册名排序）、`contains(name)`、`build(name) -> Result<Box<dyn Node>, Error>`（未知返回 `RegistryError::UnknownNode`）。
- 节点替换规则：`add_node_substitution(filter, |def, path| ...)`、`add_node_type_substitution(filter, target_name)`、`clear_node_substitutions()`；
  filter 匹配实例名/注册名/通配路径，约束见 [TestNode 替换规则](test-node.zh-CN.md#json-替换规则testnodeconfigs--substitutionrules)。

### 2.11 加载抽象：`TreeDefinition` / `TreeLoader`

- 格式无关 IR：
  - `TreeDefinition { id: String, root: NodeDef }`
  - `NodeDef { kind: NodeDefKind, instance_name: Option<String>, ports: Vec<PortValueDef>, children: Vec<NodeDef> }`
  - `NodeDefKind { Node { registration_name: String }, SubTreeRef { tree_id: String } }`
  - `PortValueDef { port: String, value: String }`
- `TreeLoader { type Source: ?Sized; fn load(&self, source: &Self::Source) -> Result<TreeDefinition, LoaderError>; }`
- 外部格式加载器（后续）只负责产出 `TreeDefinition`；运行时按 `Factory` manifest 做端口存在性/类型/必填校验并实例化（本次里程碑只冻结契约）。

### 2.12 树构建与运行入口（里程碑 2 已实现）

- **`Tree` 运行入口**（`runtime/tree.rs`）：
  - `tick_once(&mut self) -> Result<NodeState, Error>`：按第 4 节流程 tick 根节点一次（每次递增 `tick_seq`）。
  - `tick_seq(&self) -> u64`：当前 tick 序号（`Tree` 从 0 开始，首次 tick 后为 1，与节点上下文/观察者事件一致）。
  - `tick_until_complete(&mut self) -> Result<NodeState, Error>`：循环调用内部 tick 步骤直到根节点状态不再是 `Running`；**不内置 sleep/节流**，循环节奏由调用方控制。
  - `halt(&mut self) -> Result<(), Error>`：中止整棵树（根节点按 4.3 处理，控制/装饰节点向运行中的子节点传播）。
  - 只读/注入访问：`root_id()`、`node_count()`、`node_id(full_path)`、`state(id)`、`full_path(id)`、`blackboard()`、`blackboard_mut()`、`tree_snapshot()`、`blackboard_snapshot()`、`add_observer(Box<dyn Observer>) -> ObserverId`（运行期追加观察者）、`remove_observer(ObserverId) -> bool`（移除运行期追加的观察者）、`apply_visitor(|&NodeSnapshot| ..)`（按节点顺序遍历快照）。
  - 可中断等待：`Tree::sleep(Duration) -> bool` 等待唤醒信号或超时（信号先到返回 `true` 并消耗信号）；`Tree::emit_wake_up_signal()` 与 `Tree::wake_up_signal() -> WakeUpSignal`（`emit`/`wait_timeout`，可跨线程持有）提供唤醒机制。
  - 黑板备份/恢复：`blackboard_backup() -> Blackboard` 克隆条目与写入序号（不复制订阅）；`restore_blackboard(&Blackboard)` 替换当前内容并按 key 通知观察者（移除备份中不存在的旧 key，写入备份条目）。
  - 带事件通知的黑板变更（供宿主/工具在 tick 外同步观察者与监控镜像）：`set_blackboard(&Key<T>, T)`、`remove_blackboard(&Key<T>)`、`unset_blackboard(&str)`、`copy_blackboard_entry(source, target)`、`clear_blackboard() -> Vec<String>`。成功变更时发出 `BlackboardChanged(Written/Removed)`；类型不匹配/条目不存在时不发事件；`clear_blackboard` 按排序后的 key 逐个发出 `Removed`。
- **Rust 原生类型安全构建**（`runtime/builder.rs`）：
  - `NodeBuilder::new(node)` / 自由函数 `node(node)`：包装节点实例；`.named(...)`、`.child(...)`、`.with_guard(Box<dyn Guard>)`、`.with_hook(Box<dyn Hook>)`。
  - `TreeBuilder::new()`：`.with_observer(Box<dyn Observer>)`、`.with_clock(Box<dyn Clock>)`、`.with_executor(Box<dyn Executor>)`、`.with_blackboard(Blackboard)`；`.build(root_builder) -> Result<Tree, Error>` 内部调用 `Node::validate_children` 做结构校验（路径前缀 `node '<full_path>': ...`）。
  - 节点实例默认名取 Rust 类型短名；完整路径由父路径 + 实例名拼接（根为自身名称）。
- **子树（SubTree）**：以"树片段模板函数"表达——模板函数接受重映射的 `Key<T>` 参数并返回 `NodeBuilder`，父树经 `subtree(id).child(fragment)` 挂载（类型一致由编译器检查）。
- **过程宏**（`crates/playact2-macros`，`#[derive(BTNode)]`，由 `playact2` re-export）：
  - `#[node(name = "...", kind = "action|condition|control|decorator", description = "...")]`
  - `#[port(input|output|inout, required = false, default = "...", description = "...", convertible)]`
  - 生成 `NodeManifest` 与 `Default`（端口字段绑定逻辑 key 为字段名；`Input`/`InOut` 的字面量 `default` 经 `PortValue` 解析，`default = "{key}"`/`"{=}"` 作为黑板指针默认值（`{=}` 指向端口同名键），显式端口值覆盖默认指针；内建原始类型与 `String` 自动启用文本转换器，自定义类型需加 `convertible`；非端口字段用 `Default::default()`）。
- **v1 核心内置节点**（`builtin/`）及组合器辅助函数：
  - 控制：`Sequence`（`seq()`）、`Fallback`（`fallback()`）、`ReactiveSequence`（`reactive_seq()`）、`ReactiveFallback`（`reactive_fallback()`）、`Parallel`（`parallel(success_count, failure_count)`，默认 `(-1, 1)`）、`IfThenElse`（`if_then_else()`）、`WhileDoElse`（`while_do_else()`）。
  - 装饰器：`Inverter`（`inverter()`）、`ForceSuccess`（`force_success()`）、`ForceFailure`（`force_failure()`）、`Repeat`（`repeat(num_cycles)`）、`RetryUntilSuccessful`（`retry_until_successful(num_attempts)`）、`SubTree`（`subtree(id)`）。
  - 动作：`AlwaysSuccess`（`always_success()`）、`AlwaysFailure`（`always_failure()`）、`Sleep`（`sleep(msec)`，使用注入的 `Clock`）。
  - 行为语义逐项对照上游 4.11.2（`src/controls`、`src/decorators`、`src/actions`），测试见 `crates/playact2/tests/builtin_*.rs`。

### 2.13 内置节点注册与 `TreeDefinition` 实例化（里程碑 3 已实现）

- **内置节点 manifest**（`builtin/manifests.rs`）：16 个 v1 内置节点均实现 `NodeManifest` 与 `FromPortValues`；带参节点端口：
  - `Parallel`：`success_count`（Input i32，默认 `"-1"`）、`failure_count`（Input i32，默认 `"1"`）；缺省时使用默认值。
  - `Repeat`：`num_cycles`（Input i32，必填）；`RetryUntilSuccessful`：`num_attempts`（Input i32，必填）。
  - `SubTree`：`ID`（Input String，必填）；`Sleep`：`msec`（Input u64，必填）。
  - `Factory::register_builtins(&mut self)` 注册全部 16 个（重名默认报错）。
  - 标量参数端口支持 `{key}` / `=` 黑板指针与字面量（按宏生成代码相同规则，由 `configure_input` 配置 `Input<T>`）：`Parallel`、`ParallelAll`、`Repeat`、`RetryUntilSuccessful`、`Timeout`、`Delay`、`Sleep`、`RunOnce`、`TryCatch`、`Finally`（`halt_timeout_msec` 控制 halt 时清理块的持续 tick 循环）、`Loop*`（`if_empty` 指针在队列为空时读取黑板 `String`）均支持指针；`SubTree` 的 `ID` 仍为静态字面量参数。
- **端口感知构造**（`api/config.rs`）：
  - trait `FromPortValues: NodeManifest + Sized { fn from_port_values(&[PortValueDef]) -> Result<Self, Error>; }`（`#[derive(BTNode)]` 自动生成；也可手写）。
  - 校验：`validate_ports(manifest, ports)` 拒绝未知端口，并要求必填且无默认值的端口已提供。
  - 值为 `{key}` 或 `{=}`/`=` 时解析为黑板指针：宏生成代码调用端口 `set_key` 重映射；否则按 manifest 的 `parse` 转换器解析字面量并 `set_default`（输出端口只接受指针，字面量报 `PortError::LiteralNotAllowed`；无转换器报 `NoTextConverter`；解析失败报 `ParseFailed`）。
  - 端口类型新增 `set_key` / `set_default`（`Input`/`Output`/`InOut`）。
  - `PortError` 新增变体：`UnknownPort`、`LiteralNotAllowed`、`NoTextConverter`、`ParseFailed`、`TypeMismatch`。
- **注册表**（`api/registry.rs`）：
  - `register_ports::<T>()` / `register_ports_with::<T>(options)`：要求 `T: Node + NodeManifest + FromPortValues`。
  - `register_ports_builder(manifest, build)` / `register_ports_builder_with`：`build: Fn(&[PortValueDef]) -> Result<Box<dyn Node>, Error>`。
  - `build_with_ports(name, &[PortValueDef])`；原 `build(name)` 等价于空端口列表（必填端口缺失会返回错误）。
- **定义 → 树**（`runtime/definition.rs`，为 `Factory` 增加方法）：
  - `build_definition(&NodeDef) -> Result<NodeBuilder, Error>`：递归实例化（实例名取 `instance_name`，缺省取注册名）。
  - `instantiate_tree(&TreeDefinition) -> Result<Tree, Error>`：使用默认 `Clock`/`Executor`、无 Observer 构造 `Tree`。
  - `instantiate_tree_with(&TreeDefinition, |builder| builder.with_clock(..))`：通过回调定制 `TreeBuilder` 后构造 `Tree`（注入 `Clock`/`Executor`/`Observer`/`Blackboard`）。
  - `NodeDefKind::SubTreeRef` 通过 `Factory::register_tree_definition` 注册的子树定义在实例化时解析（详见 [SubTreeRef 运行时解析](subtree-runtime.zh-CN.md)）。

## 3. 类型安全不变量（compile-fail 契约）

由 doc-test `compile_fail` 用例验证（不引入 trybuild）：

1. `Blackboard::get` / `set` / `remove` 的 `Key<T>` 必须与目标值类型一致，否则编译失败。
2. `Input<T>` / `Output<T>` / `InOut<T>` 只能绑定同类型 `Key<T>`；`get()` 返回值类型由 `T` 唯一确定。
3. 黑板读取需要 `T: Clone + Send + Sync + 'static`。

## 4. 引擎状态机与 halt 传播契约

> 参考上游 `TreeNode::executeTick`、`TreeNode::haltNode`、`ControlNode::resetChildren/haltChild`、`DecoratorNode::executeTick/resetChild`。
> 由于本里程碑不实现运行时，契约测试在 `tests/common` 中用 mock 引擎（`Harness`）按本节语义驱动，作为后续真实运行时的行为规范。

### 4.1 `tick_node(id)` 顺序

1. 若节点状态为 `Running` 且某 guard 短路（`Skip`/`Failure`）：先按 4.3 中止当前运行（`halt` + `after_halt` 钩子，状态复位 `Idle` 并通知）。
2. 依次执行全部 guard：
   - `Continue`：继续下一个 guard。
   - `Skip`：不调用 `tick`；状态置为 `Skipped`（若原状态不同则发 `NodeStateChanged`）；返回 `TickOutcome::Skipped`。
   - `Failure`：不调用 `tick`；状态置为 `Failure`（发事件）；返回 `TickOutcome::Failure`。
3. 依次调用 `Hook::before_tick`。
4. 调用 `Node::tick(ctx)`：
   - `Ok(status)`：依次调用 `Hook::after_tick(ctx, status)`；状态更新为 `NodeState::from(status)`，状态变化则发 `NodeStateChanged`；返回 `TickOutcome::from(status)`。
   - `Err(err)`：不更新状态；错误补全节点路径（若未设置）；在错误源节点发一次 `ObserverEvent::NodeError`；向上传播 `Err(err)`。
5. guard / hook 返回错误时：不更新状态；错误补全节点路径；在错误源节点发一次 `NodeError` 事件；向上传播。

- 父子状态传播：父控制节点通过 `ctx.tick_child(i)` 触发子节点的完整 `tick_node` 流程；子节点 `Running/Success/Failure/Skipped` 以 `TickOutcome` 返回给父节点。
- 每次根 `tick_once` 递增 `tick_seq`（从 1 开始）：先发 `TreeTickStarted { sequence }`；正常完成后发 `TreeTickFinished { sequence, root_state }`；出错则只发 `NodeError` 并返回 `Err`。

### 4.2 状态更新规则

- `Idle -> Running -> Success/Failure` 合法；节点可返回 `Running` 后再次被 tick。
- 状态相同不重复发 `NodeStateChanged`。
- `Skipped` 会被记录为 `NodeState::Skipped` 并对观察者可见（差异：上游保持 `IDLE` 只向父节点返回 `SKIPPED`；本设计记录 `Skipped` 作为引擎状态以提高可观测性）。

### 4.3 `halt_node(id)` / `halt_child(i)`

- 若节点状态为 `Running`：调用 `Node::halt(ctx)`（控制/装饰节点在其实现中调用 `ctx.halt_child(i)` 传播给运行中的子节点）→ 调用 `Hook::after_halt` → 状态置为 `Idle`（发事件）。
- 若节点状态非 `Running`（如 `Success`/`Failure`/`Skipped`）：不调用 `Node::halt`，仅将状态复位为 `Idle`（有变化则发事件）。
- `halt` 出错：仍将状态复位为 `Idle`（发事件），不执行 `after_halt`，错误补全路径、发 `NodeError` 事件并向上传播。
- `halt_child` 越界返回 `NodeError`。

### 4.4 与上游的已记录差异（有意改进）

| 项 | 上游 4.11.2 | playact2 |
|---|---|---|
| 跳过后节点存储状态 | 保持原状态（通常 IDLE），仅向父返回 SKIPPED | 记录 `Skipped`，观察者可见 |
| guard 求值时机 | 除 `_while` 外仅在 IDLE/SKIPPED 时求值 | 每次 tick 前统一求值（运行中短路会先 halt） |
| 脚本型前后置条件 | XML 字符串脚本属性 | Rust 原生 `Guard`/`Hook`，类型安全 |

## 5. 验收标准

- `cargo test`（含 doc-test）全绿。
- 契约测试覆盖：状态机与 halt 传播、端口语义、黑板类型校验、注册表/manifest、Observer 事件、guard/hook、Executor/Clock 注入、加载 IR/转换。
- `crates/playact2/tests/simple_nodes.rs`（4 个）：闭包注册 Action/Condition/Decorator 的 manifest 类型与执行、装饰器接收子节点状态、子节点数校验与闭包错误传播。
- `crates/playact2/tests/simple_nodes_ports.rs`（4 个）：带端口闭包 Action/Condition/Decorator 读取字面量/指针输入、写入输出指针并发事件、端口校验与错误传播。
- `crates/playact2/tests/node_error_conversions.rs`（3 个）：`BlackboardError`/`PortError` 转换为 `NodeError`（含 source 链）及闭包内 `?` 直接传播黑板错误。
- `crates/playact2/tests/instantiate_tree_with.rs`（2 个）：`Factory::instantiate_tree_with` 注入 `ManualClock`（驱动 `Sleep`）与 `Observer`。
- `crates/playact2/tests/tree_helpers.rs`（2 个）：`Tree::apply_visitor` 遍历节点快照；`blackboard_backup`/`restore_blackboard` 恢复条目并通知观察者。
- `crates/playact2/tests/tree_wakeup.rs`（3 个）：`Tree::sleep` 超时返回 `false`、跨线程 `WakeUpSignal::emit` 中断等待、预先发出的信号被下一次 sleep 消费。
- `crates/playact2/tests/builtin_port_pointers.rs`（5 个）：`Sleep`/`Delay`/`Timeout`/`Repeat`/`RetryUntilSuccessful`/`Parallel`/`ParallelAll`/`RunOnce`/`Loop* if_empty`/`Finally halt_timeout_msec` 参数端口通过 `{key}` 黑板指针读取。
- compile-fail 用例验证第 3 节类型安全不变量。
- 后续里程碑：过程宏、真实 Tree 运行时（实现本契约）、核心节点集、加载器实现、自有监控协议。
