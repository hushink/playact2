# Milestone 1: Core Abstraction Layer Design

English | [简体中文](milestone-1-abstractions.zh-CN.md)

> Goal: Freeze playact2's core interfaces and type contracts (type safety, interface abstractions first), and verify them with executable contract tests.
> Semantic blueprint: BehaviorTree.CPP v4 (reference tag 4.11.2, `include/behaviortree_cpp/`, `src/`).
> Principle: **Learn from its behavior model and improve on it; do not copy the C++ API and implementation**.
> This milestone **does not implement**: built-in nodes, the real Tree runtime, procedural macros, XML/external-format loaders, the script engine, or the monitoring protocol server.

## 1. Scope and Crate Layout

- This milestone creates only the core crate: `crates/playact2` (std-only, with zero third-party dependencies in the core).
- Future milestones: `crates/playact2-macros` (procedural macros, re-exported from `playact2`), `crates/playact2-monitor` (in-house monitoring protocol), `crates/playact2-xml` and other loaders.
- Module layering: all public abstractions live in `playact2::api` and are re-exported at the crate root; future implementations live in modules such as `runtime` and `builtin`, and must not leak implementation details back into the abstraction contracts.

## 2. Core Types

### 2.1 Status: `Status` / `NodeState` / `TickOutcome`

- `Status { Success, Failure, Running, Skipped }`: the return value of a node's `tick()`. Returning `Idle` (an engine state) is not allowed; `Skipped` is included so that control/decorator nodes can propagate an "all children skipped" result upward, as upstream does.
  > Implementation-time revision (Milestone 2): originally designed with three values (without `Skipped`); while implementing control nodes we found that SKIPPED semantics could not be propagated, so `Skipped` was added.
- `NodeState { Idle, Running, Success, Failure, Skipped }`: node state maintained by the engine, defaulting to `Idle`.
  - `is_active()`: `Running | Success | Failure` (consistent with upstream `isStatusActive`: not Idle and not Skipped).
  - `is_completed()`: `Success | Failure`.
- `TickOutcome { Running, Success, Failure, Skipped }`: the return value of `NodeContext::tick_child` (one-to-one with `Status`; kept as a separate type to express the engine-side perspective).
- `From<Status> for NodeState`, `From<Status> for TickOutcome`, `TickOutcome::state() -> NodeState`.

### 2.2 Errors: `Error` / `NodeError`

- Unified public error enum `Error`, with variants grouped by source:
  - `Port(PortError)`: port value-semantics errors (missing values / type mismatch, etc.; `MissingValue`, `MissingRequired`).
  - `Blackboard(BlackboardError)`: `TypeMismatch { key, expected, actual }`.
  - `Registry(RegistryError)`: `DuplicateName { name }`, `UnknownNode { name }`.
  - `Build(BuildError)`: structural/build errors (message-based).
  - `Node(NodeError)`: node execution errors.
  - `Loader(LoaderError)`: external-format loading errors (message-based).
- `NodeError` can wrap any `std::error::Error + Send + Sync + 'static` (`new(msg)` / `with_source(e)`), and can carry the full path of the failing node (`.at(path)`, `node() -> Option<&str>`).
  Implements `From<BlackboardError>` and `From<PortError>` so nodes/closures can propagate blackboard and port errors directly with `?`.
- All errors implement `Display` / `std::error::Error` by hand (including the `source()` chain); the core does not introduce `anyhow` / `thiserror`.

### 2.3 Blackboard: `Key<T>` / `ValueView` / `Blackboard`

- `Key<T>`: runtime name (`Cow<'static, str>`) + compile-time type `T` (`PhantomData<fn() -> T>`). Different `T` with the same name are different types and are rejected by the compiler when passed to blackboard/port APIs.
- `ValueView`: a read-only value view of `Arc<dyn Any + Send + Sync>`, with `downcast_ref::<T>()`, `is::<T>()`, `type_name()`; `Clone` provides cheap sharing.
- `Blackboard`: `String -> ValueView`, where values can be any Rust type `T: Clone + Send + Sync + 'static`.
  - `get(&Key<T>) -> Result<Option<T>, BlackboardError>`: if present, clones and returns the value.
  - `set(&Key<T>, T) -> Result<(), BlackboardError>`: if the same key already holds a different type, returns `TypeMismatch` without overwriting.
  - `remove(&Key<T>) -> Result<Option<T>, BlackboardError>`: on type mismatch, returns an error and does not remove the entry.
  - `contains(&str)`, `get_view(&str) -> Option<&ValueView>`, `keys() -> Vec<String>` (returns all keys sorted by name), `snapshot() -> BlackboardSnapshot` (sorted by key, deterministic).
  - `clear() -> Vec<String>`: clears all entries and returns the removed entry names sorted by key; each entry triggers the subscription callback (`None`).
  - `subscribe_entry(|key: &str, value: Option<&ValueView>| ...) -> BlackboardSubscription`: subscribes to all entry changes; `set`/`copy_entry` target provides `Some(latest value view)`, while `remove`/`unset` provides `None`; failed writes/removals/copies (type mismatch or missing source) do not trigger it; callbacks are invoked synchronously on the writing thread in subscription order, and stop firing after being dropped/`unsubscribe()`d. Callbacks cover all write paths, including direct modifications via `blackboard_mut()` and writes from ports/nodes.
  - `subscribe_key(&Key<T>, |Option<&T>| ...) -> BlackboardSubscription`: a typed convenience wrapper over `subscribe_entry`; fires only for the key of the same name, passing `Some(&T)` when the written value can be downcast to `T`, and `None` on removal or type mismatch.
  - `Blackboard::clone()` clones entries and the write sequence number but does not copy subscriptions; `Debug` prints only entries and the sequence number.
  - Type checking is a runtime safety net (dynamic/remapping boundaries); the native Rust path is guaranteed at compile time by `Key<T>`.

### 2.4 Ports: `Input<T>` / `Output<T>` / `InOut<T>`

- `PortDirection { Input, Output, InOut }`.
- Ports are fields of node structs that internally hold a `Key<T>` associated with the blackboard:
  - `Input<T>`: `new(key)` is required; `.optional()` makes it optional; `.with_default(v)` sets a default value.
    - `get(&dyn NodeContext) -> Result<T, Error>`: blackboard has a value → value; no value but has a default → default; otherwise `PortError::MissingValue`.
    - `get_optional(&dyn NodeContext) -> Result<Option<T>, Error>`: value/default → `Some`; no value and optional → `Ok(None)`; no value and required → `PortError::MissingRequired`.
  - `Output<T>`: `new(key)` is required; `.optional()`; `set(&mut dyn NodeContext, value)` writes to the blackboard and emits `ObserverEvent::BlackboardChanged(Written { key, ValueView })`.
  - `InOut<T>`: `new(key)` / `.optional()` / `.with_default(v)`, providing `get` / `get_optional` / `set` / `modify(ctx, |v| ...)` (`modify` reads, mutates via closure, writes back, and emits the event).
- `PortValue`: port text-conversion capability (implemented per type as needed), `from_port_str(&str) -> Result<Self, String>`, `to_port_str(&self) -> Result<String, String>`. The core implements it for `bool`, integers, floats, and `String` (`bool` accepts upstream-compatible `0/1`, `true/false/TRUE/FALSE/True/False`).
- Note: `NodeContext::blackboard_mut()` / `Tree::blackboard_mut()` return a `BlackboardMut` guard (read-only `Deref<Target = Blackboard>` plus explicit mutation methods); every successful mutation emits exactly one `BlackboardChanged` Observer event. Port `set`, `SetBlackboard`/`UnsetBlackboard`, script writes, monitor online edits, and `Tree`'s blackboard methods all delegate to the same guarded write path; nodes must not emit `BlackboardChanged` manually.

### 2.5 Node Manifest: `NodeManifest`

- `NodeKind { Action, Condition, Control, Decorator }`. Category selection: `Action` and `Condition` are leaves (0 children; actions perform effects / may return `Running`, conditions check predicates and should normally be read-only with `Success`/`Failure`); `Decorator` wraps exactly one child; `Control` coordinates multiple children (defaults to at least 1 child). `#[node(kind = ...)]`, manifest `kind`, and `Node::kind()` must agree; see Section 4.1 of the [Usage Guide](../usage.md#41-choosing-nodekind-for-custom-nodes).
- `PortManifest` (`Copy` static data): `name`, `direction`, `type_id`, `type_name: TypeNameFn` (`fn() -> &'static str`, kept constructible in const context; read the concrete type name via `.type_name()`), `required` (default true), `default_value: Option<&'static str>`, `description`, `parse: Option<fn(&str) -> Result<Box<dyn Any + Send + Sync>, String>>`, `format: Option<fn(&dyn Any) -> Result<String, String>>`.
  - `PortManifest::new::<T>(name, direction)` (const) has no text converter; `PortManifest::convertible::<T>(name, direction)` (const, requires `T: PortValue`) fills in the conversion functions.
  - Chainable setters: `.required(bool)` / `.default_value(&'static str)` / `.description(&'static str)`.
- `NodeManifestInfo` (`Copy`): `name`, `kind`, `ports: &'static [PortManifest]`, `description`; `port(name) -> Option<&PortManifest>`.
- trait `NodeManifest { const MANIFEST: NodeManifestInfo; }`: generated by the procedural macro (can also be written by hand).

### 2.6 Node Contract: `Node` / Category Traits / `NodeContext`

- `NodeId(pub u32)`: arena index, allocated by the engine.
- `Node: Send + 'static` (object-safe) is the single contract:
  - `fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError>`
  - `fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError>`
  - `fn kind(&self) -> NodeKind`
  - `fn validate_children(&self, child_count: usize) -> Result<(), BuildError>` (has a default implementation: leaves 0, decorators exactly 1, control nodes at least 1; control nodes with special constraints override it, e.g. IfThenElse/WhileDoElse require 2 or 3)
- Category trait convention: implementors of `ControlNode` / `DecoratorNode` / `LeafNode` / `ActionNode` / `ConditionNode` must have a `kind()` consistent with the manifest's `kind`.
- Category marker traits (used at build time for structural constraint validation; implementors must be consistent with `kind()`/manifest):
  - `ControlNode: Node` (child count determined by the concrete control node), `DecoratorNode: Node` (exactly 1 child), `LeafNode: Node` (0 children); under `LeafNode` are `ActionNode: LeafNode` and `ConditionNode: LeafNode`.
- `NodeContext` (object-safe trait implemented by the engine):
  - Metadata: `node_id() -> NodeId`, `name() -> &str`, `full_path() -> &str`, `child_count() -> usize`.
  - Child scheduling: `tick_child(index) -> Result<TickOutcome, NodeError>` (out-of-bounds yields `NodeError`), `halt_child(index) -> Result<(), NodeError>`.
  - Data: `blackboard() -> &Blackboard`, `blackboard_mut() -> BlackboardMut<'_>` (guarded mutations emit `BlackboardChanged`).
  - Extension points: `notify(ObserverEvent)`, `emit_wake_up_signal()` (wakes a host blocked in `Tree::sleep`; no-op by default), `clock() -> &dyn Clock`, `executor() -> &dyn Executor`, `tick_seq() -> u64` (current tick sequence number; custom contexts return 0 by default).

### 2.7 Observer: `Observer`

- Synchronous callback trait: `fn on_event(&mut self, event: &ObserverEvent)`.
- `ObserverEvent`:
  - `NodeStateChanged(NodeStateChange { node: NodeId, old: NodeState, new: NodeState, tick_seq: u64 })`
  - `TreeTickStarted { sequence: u64 }`
  - `TreeTickFinished { sequence: u64, root_state: NodeState }`
  - `BlackboardChanged(BlackboardChange { key: String, kind: Written(ValueView) | Removed })`
  - `NodeError(NodeErrorEvent { node: NodeId, message: String })`
- Read-only snapshot types: `NodeSnapshot`, `TreeSnapshot { root, nodes }`, `BlackboardSnapshot { entries }` (sorted by key).

### 2.8 Preconditions/Postconditions: `Guard` / `Hook`

- `Guard: Send + 'static`: `fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError>`.
- `GuardOutcome { Continue, Skip, Failure }`.
- `Hook: Send + 'static` (all methods have empty default implementations):
  - `before_tick(ctx)`, `after_tick(ctx, status)`, `after_halt(ctx)`.
- Attached to any node at build time; execution order is described in Section 4.

### 2.9 Time and Execution: `Clock` / `Executor`

- `Clock: Send + Sync { fn now(&self) -> Instant; }`; `SystemClock` returns `Instant::now()`.
- `ManualClock`: a manually advanced test clock (`new`/`advance(Duration)`/`set_elapsed(Duration)`/`elapsed()`); `Clone` shares the same state, and `now()` returns creation time + advanced offset; usable for deterministic tests of `Sleep`/`Delay`/`TestNode` delays, etc.
- `CancelToken`: `Arc<AtomicBool>`, with `cancel()` / `is_cancelled()` (cooperative cancellation).
- `Task: Send + Sync { fn cancel(&self); fn is_finished(&self) -> bool; }`.
- `Executor: Send + Sync { fn spawn(&self, task: Box<dyn FnOnce(CancelToken) + Send + 'static>) -> Result<Box<dyn Task>, NodeError>; }`.
- `ThreadExecutor` is based on `std::thread`; `ManualExecutor` is a deterministic test executor (tasks are queued, `pending()` inspects the queue, `run_next()`/`run_all()` run synchronously and return whether any task ran / how many ran; supports `Task::cancel` cooperative cancellation and `is_finished()` after completion; `Clone` shares state).
- `ThreadExecutor`: based on `std::thread`; after a task finishes (including during panic unwinding), `is_finished()` is true; `cancel()` only sets the cooperative cancellation flag.
- `AsyncActionNode: Send + 'static`: `start(ctx)` / `poll(ctx) -> Result<Status, NodeError>` / `cancel(ctx)`; wrapped as an ordinary `Node` by the engine adapter layer (calls `start` on the first tick, `poll` on subsequent ticks, and `cancel` on halt).

### 2.10 Registry: `Factory`

- `Factory::new()`; `register::<T>()` requires `T: Node + NodeManifest + Default` and uses `T::MANIFEST` and `Box::new(T::default())`.
- `register_with::<T>(RegisterOptions { allow_replace })` for explicit overwriting.
- `register_builder(manifest: NodeManifestInfo, build)` / `register_builder_with(manifest, build, options)`: `build: Fn() -> Result<Box<dyn Node>, Error> + Send + Sync + 'static`.
- Closure-based simple node registration (corresponding to upstream `registerSimpleAction`/`registerSimpleCondition`/`registerSimpleDecorator`):
  - `register_simple_action(name: &'static str, Fn(&mut dyn NodeContext) -> Result<Status, NodeError>)` (`NodeKind::Action`, no ports);
  - `register_simple_condition(name, Fn(&mut dyn NodeContext) -> Result<Status, NodeError>)` (`NodeKind::Condition`, no ports);
  - `register_simple_decorator(name, Fn(Status, &mut dyn NodeContext) -> Result<Status, NodeError>)` (`NodeKind::Decorator`; the engine ticks the single child first and passes its result to the closure, halting the child on halt);
  - Closures must be `Send + Sync + 'static` and can read/write the blackboard, clock, and children through `NodeContext`; `halt` is a no-op for action/condition.
- Closure nodes with ports: `register_simple_action_with_ports` / `register_simple_condition_with_ports` / `register_simple_decorator_with_ports` accept a `NodeManifestInfo`, and the closure additionally receives `SimplePorts`:
  - `SimplePorts::get<T>` / `get_optional<T>` resolve ports using the same rules as macro-generated `Input<T>` (`{key}`/`=` pointers read the blackboard; literals/manifest defaults serve as fallbacks);
  - `SimplePorts::set<T>` writes to an output port (must be a `{key}`/`=` pointer) and emits a `BlackboardChanged` observer event; `raw(name)` returns the raw port text;
  - On node construction, `validate_ports` is executed (unknown/missing required ports report an error).
- Duplicate names return `RegistryError::DuplicateName` by default; replacement only happens with `allow_replace = true`.
- Queries: `manifest(name) -> Option<NodeManifestInfo>`, `node_models() -> Vec<NodeModel>` (generates `TreeNodesModel` models from all registered manifests, sorted by registration name), `contains(name)`, `build(name) -> Result<Box<dyn Node>, Error>` (`RegistryError::UnknownNode` if unknown).
- Node substitution rules: `add_node_substitution(filter, |def, path| ...)`, `add_node_type_substitution(filter, target_name)`, `clear_node_substitutions()`;
  filter matches instance names / registration names / wildcard paths; constraints are described in [TestNode Substitution Rules](test-node.md#json-substitution-rules-testnodeconfigs--substitutionrules).

### 2.11 Loading Abstractions: `TreeDefinition` / `TreeLoader`

- Format-agnostic IR:
  - `TreeDefinition { id: String, root: NodeDef }`
  - `NodeDef { kind: NodeDefKind, instance_name: Option<String>, ports: Vec<PortValueDef>, children: Vec<NodeDef> }`
  - `NodeDefKind { Node { registration_name: String }, SubTreeRef { tree_id: String } }`
  - `PortValueDef { port: String, value: String }`
- `TreeLoader { type Source: ?Sized; fn load(&self, source: &Self::Source) -> Result<TreeDefinition, LoaderError>; }`
- External-format loaders (later) are only responsible for producing a `TreeDefinition`; the runtime validates port existence/type/requiredness against the `Factory` manifest and instantiates (this milestone only freezes the contract).

### 2.12 Tree Construction and Runtime Entry Points (Implemented in Milestone 2)

- **`Tree` runtime entry points** (`runtime/tree.rs`):
  - `tick_once(&mut self) -> Result<NodeState, Error>`: ticks the root node once following the flow in Section 4 (increments `tick_seq` each time).
  - `tick_seq(&self) -> u64`: current tick sequence number (`Tree` starts at 0, and is 1 after the first tick, consistent with the node context/observer events).
  - `tick_until_complete(&mut self) -> Result<NodeState, Error>`: loops the internal tick step until the root node's state is no longer `Running`; **does not include built-in sleep/throttling**, so the caller controls the loop pacing.
  - `halt(&mut self) -> Result<(), Error>`: halts the entire tree (the root is handled per 4.3; control/decorator nodes propagate to running children).
  - Read-only/injection access: `root_id()`, `node_count()`, `node_id(full_path)`, `state(id)`, `full_path(id)`, `blackboard()`, `blackboard_mut()`, `tree_snapshot()`, `blackboard_snapshot()`, `add_observer(Box<dyn Observer>) -> ObserverId` (adds an observer at runtime), `remove_observer(ObserverId) -> bool` (removes an observer added at runtime), `apply_visitor(|&NodeSnapshot| ..)` (traverses snapshots in node order).
  - Interruptible waiting: `Tree::sleep(Duration) -> bool` waits for a wake-up signal or timeout (if the signal arrives first, returns `true` and consumes the signal); `Tree::emit_wake_up_signal()` and `Tree::wake_up_signal() -> WakeUpSignal` (`emit`/`wait_timeout`, can be held across threads) provide the wake-up mechanism.
  - Blackboard backup/restore: `blackboard_backup() -> Blackboard` clones entries and the write sequence number (does not copy subscriptions); `restore_blackboard(&Blackboard)` replaces the current contents and notifies observers by key (removing old keys absent from the backup, writing backup entries).
  - Blackboard changes with event notification (for the host/tools to synchronize observers and the monitoring mirror outside ticks): `set_blackboard(&Key<T>, T)`, `remove_blackboard(&Key<T>)`, `unset_blackboard(&str)`, `copy_blackboard_entry(source, target)`, `clear_blackboard() -> Vec<String>`. Successful changes emit `BlackboardChanged(Written/Removed)`; type mismatches / missing entries emit no event; `clear_blackboard` emits `Removed` one by one in sorted key order.
- **Rust-native type-safe construction** (`runtime/builder.rs`):
  - `NodeBuilder::new(node)` / free function `node(node)`: wraps a node instance; `.named(...)`, `.child(...)`, `.with_guard(Box<dyn Guard>)`, `.with_hook(Box<dyn Hook>)`.
  - `TreeBuilder::new()`: `.with_observer(Box<dyn Observer>)`, `.with_clock(Box<dyn Clock>)`, `.with_executor(Box<dyn Executor>)`, `.with_blackboard(Blackboard)`; `.build(root_builder) -> Result<Tree, Error>` internally calls `Node::validate_children` for structural validation (path prefix `node '<full_path>': ...`).
  - A node instance's default name is the Rust type's short name; the full path is formed by joining the parent path + instance name (the root is its own name).
- **Subtrees (SubTree)**: expressed as "tree fragment template functions" — the template function accepts remapped `Key<T>` parameters and returns a `NodeBuilder`; the parent tree attaches it via `subtree(id).child(fragment)` (type consistency is checked by the compiler).
- **Procedural macros** (`crates/playact2-macros`, `#[derive(BTNode)]`, re-exported by `playact2`):
  - `#[node(name = "...", kind = "action|condition|control|decorator", description = "...")]`
  - `#[port(input|output|inout, required = false, default = "...", description = "...", convertible)]`
  - Generates `NodeManifest` and `Default` (port fields bind their logical key to the field name; literal `Input`/`InOut` defaults parse through `PortValue`, while `default = "{key}"`/`"{=}"` are blackboard-pointer defaults (`{=}` targets the port's own key) overridden by explicit port values; built-in primitive types and `String` automatically enable text converters, while custom types require `convertible`; non-port fields use `Default::default()`).
- **v1 core built-in nodes** (`builtin/`) and combinator helper functions:
  - Control: `Sequence` (`seq()`), `Fallback` (`fallback()`), `ReactiveSequence` (`reactive_seq()`), `ReactiveFallback` (`reactive_fallback()`), `Parallel` (`parallel(success_count, failure_count)`, default `(-1, 1)`), `IfThenElse` (`if_then_else()`), `WhileDoElse` (`while_do_else()`).
  - Decorators: `Inverter` (`inverter()`), `ForceSuccess` (`force_success()`), `ForceFailure` (`force_failure()`), `Repeat` (`repeat(num_cycles)`), `RetryUntilSuccessful` (`retry_until_successful(num_attempts)`), `SubTree` (`subtree(id)`).
  - Actions: `AlwaysSuccess` (`always_success()`), `AlwaysFailure` (`always_failure()`), `Sleep` (`sleep(msec)`, uses the injected `Clock`).
  - Behavioral semantics are cross-checked item by item against upstream 4.11.2 (`src/controls`, `src/decorators`, `src/actions`); tests are in `crates/playact2/tests/builtin_*.rs`.

### 2.13 Built-in Node Registration and `TreeDefinition` Instantiation (Implemented in Milestone 3)

- **Built-in node manifests** (`builtin/manifests.rs`): all 16 v1 built-in nodes implement `NodeManifest` and `FromPortValues`; ports of parameterized nodes:
  - `Parallel`: `success_count` (Input i32, default `"-1"`), `failure_count` (Input i32, default `"1"`); defaults are used when absent.
  - `Repeat`: `num_cycles` (Input i32, required); `RetryUntilSuccessful`: `num_attempts` (Input i32, required).
  - `SubTree`: `ID` (Input String, required); `Sleep`: `msec` (Input u64, required).
  - `Factory::register_builtins(&mut self)` registers all 16 (duplicate names report an error by default).
  - Scalar parameter ports support `{key}` / `=` blackboard pointers and literals (same rules as macro-generated code, configuring `Input<T>` via `configure_input`): `Parallel`, `ParallelAll`, `Repeat`, `RetryUntilSuccessful`, `Timeout`, `Delay`, `Sleep`, `RunOnce`, `TryCatch`, `Finally` (`halt_timeout_msec` controls the halt-time cleanup ticking loop), `Loop*` (`if_empty` pointer reads a blackboard `String` when the queue is empty) all support pointers; `SubTree`'s `ID` remains a static literal parameter.
- **Port-aware construction** (`api/config.rs`):
  - trait `FromPortValues: NodeManifest + Sized { fn from_port_values(&[PortValueDef]) -> Result<Self, Error>; }` (auto-generated by `#[derive(BTNode)]`; can also be written by hand).
  - Validation: `validate_ports(manifest, ports)` rejects unknown ports and requires all required ports without defaults to be provided.
  - When a value is `{key}` or `{=}`/`=`, it is parsed as a blackboard pointer: macro-generated code calls the port's `set_key` to remap; otherwise the literal is parsed through the manifest's `parse` converter and passed to `set_default` (output ports accept only pointers; a literal reports `PortError::LiteralNotAllowed`; no converter reports `NoTextConverter`; parse failure reports `ParseFailed`).
  - Port types gain `set_key` / `set_default` (`Input`/`Output`/`InOut`).
  - `PortError` gains variants: `UnknownPort`, `LiteralNotAllowed`, `NoTextConverter`, `ParseFailed`, `TypeMismatch`.
- **Registry** (`api/registry.rs`):
  - `register_ports::<T>()` / `register_ports_with::<T>(options)`: require `T: Node + NodeManifest + FromPortValues`.
  - `register_ports_builder(manifest, build)` / `register_ports_builder_with`: `build: Fn(&[PortValueDef]) -> Result<Box<dyn Node>, Error>`.
  - `build_with_ports(name, &[PortValueDef])`; the original `build(name)` is equivalent to an empty port list (missing required ports return an error).
- **Definition → tree** (`runtime/definition.rs`, adding methods to `Factory`):
  - `build_definition(&NodeDef) -> Result<NodeBuilder, Error>`: recursive instantiation (instance name takes `instance_name`, or the registration name if absent).
  - `instantiate_tree(&TreeDefinition) -> Result<Tree, Error>`: constructs a `Tree` using default `Clock`/`Executor` and no Observer.
  - `instantiate_tree_with(&TreeDefinition, |builder| builder.with_clock(..))`: customizes the `TreeBuilder` via a callback and then constructs the `Tree` (injecting `Clock`/`Executor`/`Observer`/`Blackboard`).
  - `NodeDefKind::SubTreeRef` resolves subtree definitions registered via `Factory::register_tree_definition` at instantiation time (see [SubTreeRef Runtime Resolution](subtree-runtime.md)).

## 3. Type Safety Invariants (compile-fail contracts)

Verified by doc-test `compile_fail` cases (without introducing trybuild):

1. The `Key<T>` passed to `Blackboard::get` / `set` / `remove` must match the target value type, otherwise compilation fails.
2. `Input<T>` / `Output<T>` / `InOut<T>` can only bind to a `Key<T>` of the same type; the return type of `get()` is uniquely determined by `T`.
3. Blackboard reads require `T: Clone + Send + Sync + 'static`.

## 4. Engine State Machine and Halt Propagation Contract

> References upstream `TreeNode::executeTick`, `TreeNode::haltNode`, `ControlNode::resetChildren/haltChild`, `DecoratorNode::executeTick/resetChild`.
> Because this milestone does not implement the runtime, contract tests in `tests/common` drive a mock engine (`Harness`) according to the semantics in this section, serving as the behavioral specification for the future real runtime.

### 4.1 `tick_node(id)` Order

1. If the node state is `Running` and some guard short-circuits (`Skip`/`Failure`): first abort the current run per 4.3 (`halt` + `after_halt` hook, resetting state to `Idle` and notifying).
2. Execute all guards in order:
   - `Continue`: proceed to the next guard.
   - `Skip`: do not call `tick`; set state to `Skipped` (emit `NodeStateChanged` if the previous state differed); return `TickOutcome::Skipped`.
   - `Failure`: do not call `tick`; set state to `Failure` (emit event); return `TickOutcome::Failure`.
3. Call `Hook::before_tick` in order.
4. Call `Node::tick(ctx)`:
   - `Ok(status)`: call `Hook::after_tick(ctx, status)` in order; update state to `NodeState::from(status)` and emit `NodeStateChanged` if the state changed; return `TickOutcome::from(status)`.
   - `Err(err)`: do not update state; complete the node path on the error (if not already set); emit one `ObserverEvent::NodeError` at the source node of the error; propagate `Err(err)` upward.
5. When a guard/hook returns an error: do not update state; complete the node path on the error; emit one `NodeError` event at the source node of the error; propagate upward.

- Parent-child state propagation: a parent control node triggers the complete `tick_node` flow of a child via `ctx.tick_child(i)`; the child's `Running/Success/Failure/Skipped` is returned to the parent as `TickOutcome`.
- Each root `tick_once` increments `tick_seq` (starting at 1): first emits `TreeTickStarted { sequence }`; on normal completion emits `TreeTickFinished { sequence, root_state }`; on error only emits `NodeError` and returns `Err`.

### 4.2 State Update Rules

- `Idle -> Running -> Success/Failure` is valid; a node may return `Running` and be ticked again later.
- Identical states do not emit `NodeStateChanged` again.
- `Skipped` is recorded as `NodeState::Skipped` and is visible to observers (difference: upstream keeps `IDLE` and only returns `SKIPPED` to the parent; this design records `Skipped` as an engine state to improve observability).

### 4.3 `halt_node(id)` / `halt_child(i)`

- If the node state is `Running`: call `Node::halt(ctx)` (control/decorator nodes call `ctx.halt_child(i)` in their implementation to propagate to running children) → call `Hook::after_halt` → set state to `Idle` (emit event).
- If the node state is not `Running` (e.g. `Success`/`Failure`/`Skipped`): do not call `Node::halt`, only reset state to `Idle` (emit event if changed).
- If `halt` fails: still reset state to `Idle` (emit event), skip `after_halt`, complete the path on the error, emit a `NodeError` event, and propagate upward.
- An out-of-bounds `halt_child` returns `NodeError`.

### 4.4 Recorded Differences from Upstream (Intentional Improvements)

| Item | Upstream 4.11.2 | playact2 |
|---|---|---|
| Stored node state after skip | Keeps the original state (usually IDLE), only returns SKIPPED to parent | Records `Skipped`, visible to observers |
| Guard evaluation timing | Evaluated only in IDLE/SKIPPED, except `_while` | Uniformly evaluated before every tick (short-circuit while running halts first) |
| Script-style pre/postconditions | XML string script attributes | Rust-native `Guard`/`Hook`, type-safe |

## 5. Acceptance Criteria

- `cargo test` (including doc-tests) is all green.
- Contract tests cover: state machine and halt propagation, port semantics, blackboard type checking, registry/manifest, Observer events, guard/hook, Executor/Clock injection, loading IR/conversion.
- `crates/playact2/tests/simple_nodes.rs` (4): manifest type and execution for closure-registered Action/Condition/Decorator, decorator receiving child status, child-count validation, and closure error propagation.
- `crates/playact2/tests/simple_nodes_ports.rs` (4): closure Action/Condition/Decorator with ports reading literal/pointer inputs, writing output pointers and emitting events, port validation, and error propagation.
- `crates/playact2/tests/node_error_conversions.rs` (3): conversion of `BlackboardError`/`PortError` to `NodeError` (including source chain) and direct `?` propagation of blackboard errors inside closures.
- `crates/playact2/tests/instantiate_tree_with.rs` (2): `Factory::instantiate_tree_with` injecting `ManualClock` (driving `Sleep`) and `Observer`.
- `crates/playact2/tests/tree_helpers.rs` (2): `Tree::apply_visitor` traversing node snapshots; `blackboard_backup`/`restore_blackboard` restoring entries and notifying observers.
- `crates/playact2/tests/tree_wakeup.rs` (3): `Tree::sleep` returning `false` on timeout, cross-thread `WakeUpSignal::emit` interrupting a wait, and a pre-emitted signal consumed by the next sleep.
- `crates/playact2/tests/builtin_port_pointers.rs` (5): parameter ports of `Sleep`/`Delay`/`Timeout`/`Repeat`/`RetryUntilSuccessful`/`Parallel`/`ParallelAll`/`RunOnce`/`Loop* if_empty`/`Finally halt_timeout_msec` read through `{key}` blackboard pointers.
- compile-fail cases verify the type safety invariants in Section 3.
- Future milestones: procedural macros, real Tree runtime (implementing this contract), core node set, loader implementations, in-house monitoring protocol.
