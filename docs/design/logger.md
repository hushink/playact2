# Optional Logger and Statistics Observer (playact2-logger)

English | [简体中文](logger.zh-CN.md)

> Standalone optional crate: `crates/playact2-logger`, depending only on `playact2`, `serde`, and `serde_json`;
> the core library keeps zero third-party dependencies. Complementary to `playact2-monitor` (real-time WebSocket monitoring):
> the logger is aimed at on-disk persistence / offline analysis and runtime statistics.

## 1. `JsonlLogger` (JSON Lines Event Log)

```rust
use playact2_logger::JsonlLogger;

let logger = JsonlLogger::to_file("run.jsonl")?; // or JsonlLogger::new(writer) / JsonlLogger::stdout()
let tree = TreeBuilder::new().with_observer(Box::new(logger)).build(root)?;
```

- Each `ObserverEvent` is written as one line of JSON (immediately `write_all` + `flush` for each entry).
- Line format (`LogLine`):

```json
{"elapsed_us":123,"event":{"type":"node_state_changed","node":0,"old":"idle","new":"running","tick_seq":1}}
```

- `elapsed_us`: microseconds since the logger was created (`std::time::Instant`).
- `event` values (`LogEvent`, snake_case tag):
  - `tree_tick_started { sequence }`
  - `tree_tick_finished { sequence, root_state }`
  - `node_state_changed { node, old, new, tick_seq }`
  - `blackboard_changed { key, change: {kind:"written", value} | {kind:"removed"} }`
  - `node_error { node, message }`
- Blackboard value `LogValue { type_name, value? }`: `bool`, integers, floats, and `String` carry a JSON value; other Rust types omit `value` and keep only `type_name`. Custom JSON `value`s for other types can be attached by registering a `LogValueCodec` via `JsonlLogger::with_value_codec` / `JsonlLogger::with_json_value_codec::<T>()` (`JsonLogValueCodec<T>` is based on `serde::Serialize`); the first codec returning `Some`, in registration order, takes effect.
- Write error handling: `Observer::on_event` cannot return an error, so `JsonlLogger` records the latest serialization/write error, queried via `last_error() -> Option<&str>` (it will not panic).
- Other methods: `JsonlLogger::stdout()`, `flush()`; `JsonlLogger::to_file(path)` overwrites, `JsonlLogger::append_file(path)` appends (creating the file if missing), `JsonlLogger::to_rotating_file(path, max_bytes)` performs size-based rotation with a single backup, and `JsonlLogger::to_rotating_file_with_backups(path, max_bytes, max_backups)` keeps multiple generations of `.1`..`.N` backups (`max_bytes`/`max_backups` must be > 0; when writing the next line would exceed the limit and the current file is non-empty, delete the oldest backup, shift backups up in order, rename the current file to `.1`, and recreate `<path>`; a single line that exceeds the limit is still written completely to the current file).
- Cross-process mutual exclusion for file output: file modes (`to_file`/`append_file`/`to_rotating_file*`) use an exclusive file lock on a sibling `<path>.lock` file in the same directory (`std::fs::File::lock`), holding the lock while opening/truncating the target file and during each event write/rotation/flush, preventing concurrent writes from multiple processes from corrupting JSONL lines.
- Audit controls (aligned with upstream `StatusChangeLogger`):
  - `set_enabled(bool)` / `enabled()`: when disabled, all events are ignored;
  - `enable_transition_to_idle(bool)` / `shows_transition_to_idle()`: whether to record state events transitioning to `Idle` (default `true`);
  - `set_timestamp_type(TimestampType)`: `TimestampType::Absolute` (default, engine-clock elapsed time since tree creation) or `TimestampType::Relative` (relative to the first event, with the first event at 0);
  - `Observer::on_event_with_meta` receives the engine `EventMeta { timestamp, elapsed, tick_duration }`; `LogLine.elapsed_us` is computed from the engine timestamp;
  - `flush()` and `Observer::flush()`.
- Audit line mode: with `set_audit_metadata(true)` / `with_audit_metadata(true)`, each line is written as `AuditLogLine { elapsed_us, tick_duration_us?, event }` (`tick_duration_us` is carried only by `TreeTickFinished`); normal default mode still writes `LogLine`, preserving the existing format. `read_audit_jsonl` / `read_audit_jsonl_file` read audit lines, and `read_jsonl` can also read them compatibly (ignoring extra fields).

## 2. `StatisticsObserver` (Runtime Statistics)

```rust
use playact2_logger::StatisticsObserver;

let observer = StatisticsObserver::new();
let handle = observer.handle(); // Cloneable / queryable across threads
let tree = TreeBuilder::new().with_observer(Box::new(observer)).build(root)?;
// ... tick ...
let stats = handle.stats(); // TreeStatistics
handle.reset();
```

- `TreeStatistics { ticks_started, ticks_finished, nodes: BTreeMap<u32, NodeStatistics> }` (serializable with `serde`; node keys are the raw u32 of `NodeId`).
- `NodeStatistics { running, success, failure, skipped, errors, current_status, last_result, transitions_count, last_timestamp }`:
  - Accumulates entry counts by the new state of `NodeStateChanged` (`Idle` is not counted);
  - `errors` is accumulated from `NodeError` events;
  - `current_status` is the state after the most recent state transition (including `Idle`); `last_result` is updated only by `Success`/`Failure` (initially `Idle`); `transitions_count` counts state transitions (excluding transitions to `Idle`, equal to running+success+failure+skipped);
  - `last_timestamp: Option<Duration>` is the engine-clock elapsed time of the most recent state transition event (from `EventMeta.elapsed`);
  - Note: a failed tick is only counted in `ticks_started` and does not produce `TreeTickFinished`, so `ticks_finished` may be less than `ticks_started`.
- `StatisticsHandle` / `StatisticsObserver`:
  - `stats()` / `statistics()` return a snapshot; `reset()` / `reset_statistics()` clear statistics (keeping the path mapping);
  - Automatically records node path mappings via `Observer::on_tree_snapshot`: `path_to_uid(path) -> Option<NodeId>`, `uid_to_path(NodeId) -> Option<String>`;
  - Query by path or UID: `get_statistics_by_path(path)`, `get_statistics_by_uid(uid)` (for duplicate paths, the first in depth-first order is used; unknown returns `None`);
  - Both are `Clone` and share the same statistics.

## 3. JSONL Reading and Offline Replay

```rust
use playact2_logger::{LogReplay, read_jsonl, read_jsonl_file};

let lines = read_jsonl_file("run.jsonl")?;        // or read_jsonl(reader), which skips empty lines
let mut replay = LogReplay::new(lines);           // or LogReplay::from_slice(&lines)
replay.step();                                    // applies one line, returns Some(&LogLine)
assert!(replay.seek(replay.event_count() / 2));   // returns false without changing state when out of bounds
let state = replay.state();
replay.rewind();
replay.finish();
```

- `LogReadError::{Io(io::Error), Parse { line, message }}`: the `line` number in `Parse` is 1-based and counts empty lines.
- `LogReplayState` fields: `tick_sequence`, `root_state`, `nodes: BTreeMap<u32, LogNodeState>`, `blackboard: BTreeMap<String, LogValue>` (`written` overwrites, `removed` deletes), `errors: Vec<LogNodeError>`, `events_applied`, `elapsed_us` (elapsed time of the most recently applied log line).
- `LogReplayState::apply_event` / `apply_line` / `from_events` / `from_lines` can rebuild state directly without a cursor.
- Replay only reconstructs state from the event stream; it does not re-execute the tree or send network commands.

## 4. Relationship to the Core/Monitor

- Implements the core synchronous `Observer` trait; it can be installed alongside other observers (such as `playact2-monitor::MonitorObserver`) (`TreeBuilder::with_observer` can be called multiple times).
- Introduces no extra blocking or threads; executes synchronously on the tick thread.
- For real-time protocol monitoring, use `playact2-monitor`; this crate provides JSONL logging/offline replay, statistics, and the Minitrace, FileLogger2, and optional SQLite (feature `sqlite`) backends described below, but no network protocol.

## 5. Other Built-in Loggers (Aligned with Upstream v4)

- **`StdCoutLogger`** (corresponds to upstream `StdCoutLogger`, API/role compatible rather than byte-identical): outputs human-readable text per state transition `"[  0.000043] [root/leaf] IDLE -> SUCCESS"` (upstream prints `"[0.000]: name<padded> IDLE -> SUCCESS"` with ANSI colors); supports `new()`/`with_writer(writer)`, `set_enabled`, `enable_transition_to_idle`, `set_timestamp_type`, `flush`, `last_error`; node paths come from `on_tree_snapshot`.
- **`MinitraceLogger`** (corresponds to upstream `MinitraceLogger`): outputs Chrome Trace Event JSON `{"traceEvents":[...]}`; `Idle -> Success/Failure` writes a `ph:"I"` instant event, entering `Running` writes `ph:"B"`, and `Running -> Success/Failure` writes `ph:"E"`; categories are `Action`/`Condition`/`Decorator`/`Control`; `ts` is microsecond engine elapsed time; `flush()` writes out the current buffer, `finish()`/`Drop` closes the JSON; supports `with_writer`/`to_file`.
- **`FileLogger2` / `.btlog` reading and writing** (corresponds to upstream `FileLogger2`):
  - Header: 18-byte magic `BTCPP4-FileLogger2` + 1-byte protocol version `1` + 4-byte little-endian XML length + XML text + 8-byte little-endian initial timestamp (Unix epoch microseconds);
  - Each transition is 9 bytes: 6-byte little-endian relative microsecond timestamp (truncated to the low 48 bits) + 2-byte node UID + 1-byte `NodeStatus` (`IDLE=0, RUNNING=1, SUCCESS=2, FAILURE=3, SKIPPED=4`);
  - `FileLogger2::new(writer, xml_tree)` / `to_file(path, xml_tree)` (extension must be `.btlog`); `read_btlog(reader)` / `read_btlog_file(path)` parse into `BtLogFile { xml, first_timestamp_us, transitions }`; invalid format/version/status return `BtLogError::{InvalidFormat, UnsupportedVersion, InvalidStatus}` respectively.
- **`SqliteLogger`** (`playact2-logger` optional feature `sqlite`, off by default):
  - Depends on `rusqlite` (bundled SQLite); `to_file(path, xml_tree, append)` requires extension `.db3`/`.btdb`;
  - Table structure matches upstream: `Definitions(session_id, date, xml_tree)`, `Nodes(session_id, fullpath, node_uid)`, `Transitions(timestamp, session_id, node_uid, duration, state, extra_data)`;
  - `append = true` preserves old data and creates a new session; `on_tree_snapshot` writes to `Nodes`;
  - `set_additional_callback` fills `extra_data` for each transition; `exec_sql_statement` executes arbitrary SQL; `last_error`/`flush`/toggle controls are consistent with other loggers.

## 6. Test Coverage

`crates/playact2-logger/tests/logger.rs` (7 tests):

- JSONL output order and fields on a real `Tree` (tick start, blackboard write, state transition, tick end);
- error events, `Removed` changes, and log representation of non-serializable custom-type values;
- `to_file` writes the file and reads it back;
- write errors are recorded in `last_error`;
- statistics observer integration with a real `Tree` (Running→Success accumulation, failed ticks, reset, handle `Clone`, serialization).

`crates/playact2-logger/tests/log_replay.rs` (4 tests): line-by-line state reconstruction, cursor `step`/`seek`/`rewind`/`finish`, `JsonlLogger` output read back and replayed to obtain final node/blackboard state consistent with the live tree, and empty-line skipping plus IO/parse error line-number reporting.

`crates/playact2-logger/tests/value_codec.rs` (2 tests): `with_json_value_codec` encodes custom blackboard values and writes them to the log/replays them; when no codec is registered, only `type_name` is kept.

`crates/playact2-logger/tests/append_file.rs` (1 test): `append_file` appends while preserving existing log lines, and the result can be read back by `read_jsonl_file`.

`crates/playact2-logger/tests/rotation.rs` (2 tests): `to_rotating_file` rotates to `.1` and writes a new file when the limit is exceeded, with subsequent lines continuing to accumulate; and `max_bytes == 0` returns `InvalidInput`.

`crates/playact2-logger/tests/rotation_backups.rs` (2 tests): `to_rotating_file_with_backups` keeps the configured number of backups and overwrites the oldest backup; and `max_backups == 0` returns `InvalidInput`.

`crates/playact2-logger/tests/file_lock.rs` (2 tests): when `<path>.lock` is held externally, `append_file` and event writing block; after release they complete normally and write log lines.

`crates/playact2-logger/tests/statistics_state.rs` (2 tests): `current_status`/`last_result`/`transitions_count` update with state transitions (Idle does not count as a transition; last_result updates only on terminal states) and serialization fields.

Audit extension tests: `audit_controls.rs` (3: enabled/idle filtering, engine timestamps and `tick_duration_us`, relative time), `statistics_queries.rs` (2: `last_timestamp`/reset, path and UID queries), `console_logger.rs` (1), `minitrace_logger.rs` (1), `file_logger2.rs` (3: `.btlog` round-trip, filtering, errors), `sqlite_logger.rs` (3, feature `sqlite`: schema/session/nodes/transitions, append session, extension and raw SQL).
