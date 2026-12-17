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
  其它 Rust 类型省略 `value`，仅保留 `type_name`。可通过 `JsonlLogger::with_value_codec` /
  `JsonlLogger::with_json_value_codec::<T>()` 注册 `LogValueCodec`（`JsonLogValueCodec<T>` 基于
  `serde::Serialize`）为自定义类型附带 JSON `value`（按注册顺序首个返回 `Some` 的 codec 生效）。
- 写错误处理：`Observer::on_event` 无法返回错误，因此 `JsonlLogger` 记录最近一次序列化/写入错误，
  通过 `last_error() -> Option<&str>` 查询（不会 panic）。
- 其他方法：`JsonlLogger::stdout()`、`flush()`；`JsonlLogger::to_file(path)` 覆盖写入，`JsonlLogger::append_file(path)` 追加写入（不存在则创建），`JsonlLogger::to_rotating_file(path, max_bytes)` 按大小单备份轮转，`JsonlLogger::to_rotating_file_with_backups(path, max_bytes, max_backups)` 保留多代 `.1`..`.N` 备份（`max_bytes`/`max_backups` 必须 > 0；写入下一行将超限且当前文件非空时删除最旧备份、依次上移备份、当前文件改名为 `.1` 后重建 `<path>`，单行超限仍完整写入当前文件）。
- 文件输出的跨进程互斥：文件模式（`to_file`/`append_file`/`to_rotating_file*`）使用同目录 `<path>.lock` 文件的排他文件锁（`std::fs::File::lock`），打开/截断目标文件及每条事件写入/轮转/flush 期间持锁，避免多进程并发写破坏 JSONL 行。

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
- `NodeStatistics { running, success, failure, skipped, errors, current_status, last_result, transitions_count }`：
  - 按 `NodeStateChanged` 的新状态累计进入次数（`Idle` 不计数）；
  - `errors` 按 `NodeError` 事件累计；
  - `current_status` 为最近一次状态转换后的状态（含 `Idle`）；`last_result` 仅由 `Success`/`Failure` 更新（初始 `Idle`）；
    `transitions_count` 统计状态转换次数（不含转换到 `Idle`，等于 running+success+failure+skipped）；
  - 注意：失败的 tick 只会计入 `ticks_started`，不会产生 `TreeTickFinished`，因此 `ticks_finished` 可能小于 `ticks_started`。
- `StatisticsHandle`：`stats()` 返回快照、`reset()` 清零。
- `StatisticsObserver` 本身也可 `Clone`（共享同一统计）。

## 3. JSONL 读取与离线回放

```rust
use playact2_logger::{LogReplay, read_jsonl, read_jsonl_file};

let lines = read_jsonl_file("run.jsonl")?;        // 或 read_jsonl(reader) 跳过空行
let mut replay = LogReplay::new(lines);           // 或 LogReplay::from_slice(&lines)
replay.step();                                    // 应用一行，返回 Some(&LogLine)
assert!(replay.seek(replay.event_count() / 2));   // 越界返回 false 且不改状态
let state = replay.state();
replay.rewind();
replay.finish();
```

- `LogReadError::{Io(io::Error), Parse { line, message }}`：`Parse` 的行号为 1 起始并计入空行。
- `LogReplayState` 字段：`tick_sequence`、`root_state`、`nodes: BTreeMap<u32, LogNodeState>`、
  `blackboard: BTreeMap<String, LogValue>`（`written` 覆盖、`removed` 删除）、`errors: Vec<LogNodeError>`、
  `events_applied`、`elapsed_us`（最近一条应用日志的耗时）。
- `LogReplayState::apply_event` / `apply_line` / `from_events` / `from_lines` 可直接做无游标状态重建。
- 回放只重建事件流状态，不重新执行树或发送网络命令。

## 4. 与核心/监控的关系

- 实现核心的同步 `Observer` trait；可与其他 Observer（如 `playact2-monitor::MonitorObserver`）同时安装
  （`TreeBuilder::with_observer` 可多次调用）。
- 不引入额外阻塞或线程；在 tick 线程内同步执行。
- 实时协议监控请使用 `playact2-monitor`；本 crate 提供离线 JSONL 读取/回放与统计，不提供网络协议或 SQLite 后端
  （重型 logger 如 SQLite/Minitrace 未移植，按此前约定放在可选项之外）。

## 5. 测试覆盖

`crates/playact2-logger/tests/logger.rs`（7 个测试）：

- 真实 `Tree` 上 JSONL 输出顺序与字段（tick 开始、黑板写入、状态转换、tick 结束）；
- 错误事件、`Removed` 变更、不可序列化自定义类型值的日志表示；
- `to_file` 写文件读回；
- 写入错误记录到 `last_error`；
- 统计观察者与真实 `Tree` 集成（Running→Success 累计、错误 tick、reset、句柄 Clone、序列化）。

`crates/playact2-logger/tests/log_replay.rs`（4 个测试）：状态逐行重建、游标 `step`/`seek`/`rewind`/`finish`、
`JsonlLogger` 输出读回并回放得到与 live tree 一致的最终节点/黑板状态、空行跳过与 IO/解析错误行号报告。

`crates/playact2-logger/tests/value_codec.rs`（2 个测试）：`with_json_value_codec` 编码自定义黑板值并写入日志/回放，
未注册 codec 时保持仅 `type_name`。

`crates/playact2-logger/tests/append_file.rs`（1 个测试）：`append_file` 追加写入保留已有日志行并可被 `read_jsonl_file` 读回。

`crates/playact2-logger/tests/rotation.rs`（2 个测试）：`to_rotating_file` 超限时轮转到 `.1` 并写入新文件、后续行继续累计，以及 `max_bytes == 0` 返回 `InvalidInput`。

`crates/playact2-logger/tests/rotation_backups.rs`（2 个测试）：`to_rotating_file_with_backups` 保留配置数量备份并覆盖最旧备份，以及 `max_backups == 0` 返回 `InvalidInput`。

`crates/playact2-logger/tests/file_lock.rs`（2 个测试）：外部持有 `<path>.lock` 时 `append_file` 与事件写入阻塞，释放后正常完成并写入日志行。

`crates/playact2-logger/tests/statistics_state.rs`（2 个测试）：`current_status`/`last_result`/`transitions_count` 随状态转换更新（Idle 不计转换、last_result 仅终态更新）及序列化字段。
