# 可选日志器与统计观察者（playact2-logger）

> 独立可选 crate：`crates/playact2-logger`，仅依赖 `playact2`、`serde`、`serde_json`；
> 核心库保持零第三方依赖。与 `playact2-monitor`（实时 WebSocket 监控）互补：
> logger 面向落盘/离线分析与运行统计。

## 1. `JsonlLogger`（JSON Lines 事件日志）

```rust
use playact2_logger::JsonlLogger;

let logger = JsonlLogger::to_file("run.jsonl")?; // 或 JsonlLogger::new(writer) / JsonlLogger::stdout()
let tree = TreeBuilder::new().with_observer(Box::new(logger)).build(root)?;
```

- 每个 `ObserverEvent` 写为一行 JSON（每条立即 `write_all` + `flush`）。
- 行格式（`LogLine`）：

```json
{"elapsed_us":123,"event":{"type":"node_state_changed","node":0,"old":"idle","new":"running","tick_seq":1}}
```

- `elapsed_us`：自 logger 创建以来的微秒数（`std::time::Instant`）。
- `event` 取值（`LogEvent`，snake_case tag）：
  - `tree_tick_started { sequence }`
  - `tree_tick_finished { sequence, root_state }`
  - `node_state_changed { node, old, new, tick_seq }`
  - `blackboard_changed { key, change: {kind:"written", value} | {kind:"removed"} }`
  - `node_error { node, message }`
- 黑板值 `LogValue { type_name, value? }`：`bool`、整数、浮点、`String` 附带 JSON 值；
  其它 Rust 类型省略 `value`，仅保留 `type_name`。
- 写错误处理：`Observer::on_event` 无法返回错误，因此 `JsonlLogger` 记录最近一次序列化/写入错误，
  通过 `last_error() -> Option<&str>` 查询（不会 panic）。
- 其他方法：`JsonlLogger::stdout()`、`flush()`。

## 2. `StatisticsObserver`（运行统计）

```rust
use playact2_logger::StatisticsObserver;

let observer = StatisticsObserver::new();
let handle = observer.handle(); // 可 Clone / 跨线程查询
let tree = TreeBuilder::new().with_observer(Box::new(observer)).build(root)?;
// ... tick ...
let stats = handle.stats(); // TreeStatistics
handle.reset();
```

- `TreeStatistics { ticks_started, ticks_finished, nodes: BTreeMap<u32, NodeStatistics> }`
  （可 `serde` 序列化，节点 key 为 `NodeId` 的原始 u32）。
- `NodeStatistics { running, success, failure, skipped, errors }`：
  - 按 `NodeStateChanged` 的新状态累计进入次数（`Idle` 不计数）；
  - `errors` 按 `NodeError` 事件累计；
  - 注意：失败的 tick 只会计入 `ticks_started`，不会产生 `TreeTickFinished`，因此 `ticks_finished` 可能小于 `ticks_started`。
- `StatisticsHandle`：`stats()` 返回快照、`reset()` 清零。
- `StatisticsObserver` 本身也可 `Clone`（共享同一统计）。

## 3. 与核心/监控的关系

- 实现核心的同步 `Observer` trait；可与其他 Observer（如 `playact2-monitor::MonitorObserver`）同时安装
  （`TreeBuilder::with_observer` 可多次调用）。
- 不引入额外阻塞或线程；在 tick 线程内同步执行。
- 实时协议监控请使用 `playact2-monitor`；本 crate 不提供网络协议、录制回放或 SQLite 后端
  （重型 logger 如 SQLite/Minitrace 未移植，按此前约定放在可选项之外）。

## 4. 测试覆盖（`crates/playact2-logger/tests/logger.rs`，7 个测试）

- 真实 `Tree` 上 JSONL 输出顺序与字段（tick 开始、黑板写入、状态转换、tick 结束）；
- 错误事件、`Removed` 变更、不可序列化自定义类型值的日志表示；
- `to_file` 写文件读回；
- 写入错误记录到 `last_error`；
- 统计观察者与真实 `Tree` 集成（Running→Success 累计、错误 tick、reset、句柄 Clone、序列化）。
