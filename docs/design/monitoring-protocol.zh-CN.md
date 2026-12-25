# 自有监控协议（playact2-monitor）

[English](monitoring-protocol.md) | 简体中文

> 独立可选 crate：`crates/playact2-monitor`。不兼容 Groot2 线协议。
> 核心库零依赖（不依赖 ZMQ / WebSocket / serde）；本 crate 依赖
> `serde`、`serde_json`、`schemars`、`tokio`、`tokio-tungstenite`、`futures-util`，
> 可选 TLS 运行时依赖 `rustls`/`tokio-rustls`（测试使用 `rcgen` 生成证书）。

## 1. 范围

- 单一协议，当前开发阶段统一为版本 **1**：每条件 envelope 都携带 `protocol_version: 1`（保留版本字段以便后续演进与兼容），
  不支持的其他版本返回 `unsupported_protocol_version`。
  - 观测：树结构/状态快照、节点状态变化流、黑板快照/变化、静态树元数据，以及由客户端订阅的运行期端口解析值（节点 tick 中 `Input`/`Output`/`InOut` 实际读写的强类型值）；
  - 交互控制：暂停/恢复/单步、事件与节点断点、在线黑板编辑（写入/删除/清空）、在线 `halt`、事件录制与离线回放。
- 传输：WebSocket 文本帧 + JSON；可选 TLS（`wss://`）。
- 契约：`protocol_schema()` 返回由 `schemars` 生成的版本化 JSON Schema
  （`{"protocol_version": 1, "capabilities": [...], "client": <schema>, "server": <schema>}`）。

## 2. 安全模型

- `MonitorServerConfig::new(addr, token)`：非 loopback 地址必须提供**非空** token，
  否则返回 `MonitorError::TokenRequired`，拒绝启动。
- 只使用 `MonitorServerConfig::loopback(port)` 时监听 `127.0.0.1`，无 token。
- **自定义端口**：`loopback(port)` / `new(addr, token)` 指定初始端口；任意配置都提供 `port()` 与 `with_port(port)`（0 表示由操作系统分配，绑定后通过 `MonitorServer::local_addr()` 获取实际端口）。
- 客户端在 `hello` 消息中携带 `token`；需要鉴权时，缺失或错误 token 返回
  `error(code = "unauthorized")` 并关闭连接。token 比较为常量时间。
- **自定义鉴权**：`MonitorServerConfig::new_with_authenticator(addr, auth)`（允许非 loopback 不配置静态 token）或 `with_authenticator(auth)` 安装 `MonitorAuthenticator`（任何 `Fn(&MonitorAuthRequest) -> Result<(), String> + Send + Sync` 均可）。它在 `Hello` 之后被调用，收到 `MonitorAuthRequest { remote_addr, path, query, headers, token }`（`path`/`query`/`headers` 来自 WebSocket 握手，`header(name)` 大小写不敏感、`query_param(name)` 解析原始查询串）；返回 `Err(message)` 会发送 `error(code = "unauthorized", message)` 并关闭连接。配置自定义鉴权后会替换内置静态 token 校验，但仍可读取 `hello` token。
- 默认明文 `ws://`，适合本机/受信网络调试；通过
  `MonitorServerConfig::with_tls_pem(cert_pem, key_pem)` 或 `with_tls_files(cert_path, key_path)`
  启用 TLS（`wss://`，rustls + ring）。PEM 在 `MonitorServer::bind` 时解析校验（证书缺失/私钥缺失/不匹配返回
  `MonitorError::Tls`）；TLS 握手在连接任务中执行，失败仅关闭该连接，协议与会话流程不变。
  通过 `with_client_ca_pem(ca_pem)` / `with_client_ca_files(ca_path)` 可启用 mTLS：服务端使用
  `WebPkiClientVerifier` 校验客户端证书，无证书或签名不受信任的客户端在 TLS 握手阶段被拒绝；
  CA PEM 非法或为空返回 `MonitorError::Tls`。
- 跨站 WebSocket 防护：默认拒绝携带 `Origin` 头的握手请求（非浏览器客户端通常不发送 `Origin`）；
  如确需浏览器连接，使用 `with_allowed_origins([...])` 配置精确放行列表。
- 资源上限：默认 `max_connections = 64`（`with_max_connections`），单条入站 WebSocket
  消息/帧默认 1 MiB（`with_max_message_size`）；默认 `handshake_timeout = 10s` 覆盖 TLS、WebSocket
  与 `Hello` 握手全过程；出站发送使用 10 秒写超时；断点上限 1024、待处理命令队列上限 1024，
  单条命令 key/request_id 最长 1024 字节、JSON 值最大 64 KiB、树替换 XML 最大 1 MiB、
  端口过滤列表最多 1024 项/端口名 1024 字节、节流间隔最大 24 小时；默认录制事件上限 100000；
  超出上限的请求返回错误或直接拒绝，避免慢连接/命令洪水导致内存无限增长。XML/定义 provider 与树 rebuilder 是宿主提供的受信回调，在服务端任务执行；树替换只能由已鉴权客户端排队，并在 tick 边界执行宿主 rebuilder。

## 3. 接线格式

所有消息都是 envelope：

```json
{ "protocol_version": 1, "message": { ... } }
```

### 3.1 客户端 → 服务器（`ClientMessage`）

| type | 字段 | 说明 |
|---|---|---|
| `hello` | `token: Option<String>` | 必须是第一条消息；非 loopback 需配置静态 token 或自定义鉴权 |
| `get_tree` | — | 请求 `TreeSnapshot` |
| `get_blackboard` | — | 请求 `BlackboardSnapshot` |
| `pause` | — | 暂停：下一次宿主 `before_tick` 阻塞（不中断正在进行的 tick） |
| `resume` | — | 恢复运行并清空未消费的单步许可 |
| `step` | — | 单步：允许一次 tick（未暂停时先暂停再允许一次） |
| `add_breakpoint` | `id`, `condition` | 添加/更新断点：`condition` 为 `{kind:"node_state", node, state}`、`{kind:"node_error", node?}`、`{kind:"node_before_tick", node}`、`{kind:"node_after_tick", node}`、`{kind:"blackboard_changed", key?}`、`{kind:"port_value", node?, port, type_name?, value?}` 或 `{kind:"script_line", node?, line, column?}`（省略字段表示任意匹配） |
| `remove_breakpoint` | `id` | 删除断点；不存在返回 `unknown_breakpoint` 错误 |
| `set_blackboard` | `request_id?`, `key`, `value`, `value_type?` | 在线修改黑板值（在宿主 tick 之间或节点 hook 暂停等待时应用） |
| `unset_blackboard` | `request_id?`, `key` | 在线删除黑板条目（应用时机同上） |
| `clear_blackboard` | `request_id?` | 在线清空黑板全部条目（应用时机同上；`command_result.key` 为 `"*"`） |
| `halt` | `request_id?`, `node?` | 在线中止整棵树（省略 `node`，结果 key 为 `"*"`）或指定节点（结果 key 为节点编号，节点越界报错）；在宿主 tick 边界应用 |
| `start_recording` | — | 清空并开始录制观察者事件与端口解析值更新（同时捕获初始树/黑板快照） |
| `stop_recording` | — | 停止录制（保留已录制事件） |
| `get_recording` | — | 取回已录制事件列表 |
| `get_audit_recording` | — | 取回完整 `AuditRecording`（初始快照 + 带时间戳事件 + 控制命令审计） |
| `set_event_timestamps` | `enabled: bool` | 切换实时事件流为 `timestamped_event`，服务端返回 `event_timestamps` 确认 |
| `get_tree_metadata` | — | 请求静态树元数据（`tree_metadata`） |
| `subscribe_port_values` | `enabled: bool` | 为当前树开启/关闭端口解析值订阅；开启先返回 `port_values_subscription { enabled: true }` + `port_values_snapshot`，之后每个 tick 推送 `port_values`；关闭仅停止推送（`MonitorObserver` 挂载期间采集持续生效） |
| `set_port_value_filter` | `nodes?: [u32]`, `ports?: [String]`, `min_interval_ms?: u64` | 设置当前连接的端口值过滤与可选合并间隔（`None` 表示不限）；返回 `port_value_filter` 确认，订阅状态下同时补发过滤后的 `port_values_snapshot` |
| `get_port_values` | — | 主动拉取当前树的过滤后 `port_values_snapshot`（重连/树替换后刷新） |
| `get_node_models` | — | 请求已注册节点模型（`node_models`） |
| `get_port_values_recording` | — | 取回端口解析值录制记录（`port_values_recording`） |
| `get_runtime_xml` | — | 请求宿主注册 provider 生成的实时 XML（`runtime_xml`） |
| `get_tree_definition` | — | 请求宿主注册 provider 生成的可加载树定义 XML（`tree_definition`） |
| `replace_tree_definition` | `request_id?`, `xml`, `preserve_blackboard: bool` | 排队整树原子替换，在宿主 tick 边界应用；结果通过 `command_result { key: "tree" }` 返回 |

### 3.2 服务器 → 客户端（`ServerMessage`）

| type | 字段 | 说明 |
|---|---|---|
| `welcome` | `server_version`, `capabilities: [String]` | 握手成功；capabilities 为 `tree_snapshot`、`state_stream`、`blackboard_snapshot`、`blackboard_changes`、`interactive`、`control`、`breakpoints`、`blackboard_edit`、`recording`、`audit_recording`、`event_timestamps`、`heartbeat`、`tree_metadata`、`resolved_ports`、`node_models`、`port_value_recording`、`runtime_xml`、`tree_definition`、`port_value_breakpoints`、`port_value_filter`、`tree_replacement`、`script_breakpoints` |
| `tree_snapshot` | `tree: MonitorTreeSnapshot` | `{root: u32, nodes: [{id, name, full_path, kind, state, children}]}` |
| `blackboard_snapshot` | `blackboard: {entries: [{key, value}]}` | 按 key 排序；`value: {type_name, value?: any}` |
| `event` | `event: MonitorEvent` | 握手成功后自动推送的实时事件流 |
| `control_state` | `paused`, `pending_steps`, `recording`, `breakpoints: [{id, condition}]` | 握手后立即发送并在控制状态变化时广播 |
| `breakpoint_hit` | `id`, `node`, `message` | 断点命中通知（同时控制状态置为暂停） |
| `blackboard_breakpoint_hit` | `id`, `key`, `message` | 黑板变更断点命中通知（`key` 为实际发生变更的条目名；同时控制状态置为暂停） |
| `port_value_breakpoint_hit` | `id`, `node`, `port`, `tick_seq`, `message` | 端口值断点命中通知（暂停下一个 tick） |
| `script_breakpoint_hit` | `id`, `node`, `line`, `column?`, `message` | 脚本行断点命中通知（暂停在脚本求值中，等待 resume/step） |
| `command_result` | `request_id?`, `key`, `ok`, `error?` | 在线黑板编辑/中止/`replace_tree_definition` 结果（树替换的 `key` 为 `"tree"`） |
| `recording` | `events: [MonitorEvent]` | 回应 `get_recording` |
| `audit_recording` | `recording: AuditRecording` | 回应 `get_audit_recording` |
| `timestamped_event` | `record: RecordedMonitorEvent` | 开启 `set_event_timestamps` 后的实时事件（含 `elapsed_us` / `tick_duration_us?`） |
| `event_timestamps` | `enabled: bool` | 对 `set_event_timestamps` 的确认 |
| `tree_metadata` | `metadata: MonitorTreeMetadata` | 回应 `get_tree_metadata`：`{tree_id?, root, nodes: [{id, name, full_path, kind, registration_name?, ports: [{port, value}]}]}` |
| `port_values_subscription` | `enabled: bool` | 对 `subscribe_port_values` 的确认 |
| `port_values_snapshot` | `values: [MonitorResolvedPort]` | 当前完整端口解析值镜像（开启订阅时发送；`port_values_lagged` 或订阅状态下 `select_tree` 后重新同步时也会发送） |
| `port_values` | `values: [MonitorResolvedPort]` | 每 tick 端口解析值增量，仅发给已开启 `subscribe_port_values` 的连接 |
| `port_value_filter` | `nodes?`, `ports?`, `min_interval_ms?` | 对 `set_port_value_filter` 的确认 |
| `node_models` | `models: [MonitorNodeModel]` | 回应 `get_node_models`：`{id, kind, description?, ports: [{name, direction, type_name?, default_value?, description?}]}` |
| `port_values_recording` | `records: [RecordedPortValues]` | 回应 `get_port_values_recording`：每项 `{elapsed_us, tick_seq, values: [MonitorResolvedPort]}` |
| `runtime_xml` | `xml: String` | 宿主 provider 生成的实时 XML |
| `tree_definition` | `xml: String` | 宿主 provider 生成的可加载树定义 XML |
| `heartbeat` | `elapsed_ms: u64` | 配置 `with_heartbeat_interval` 后周期性发送 |
| `error` | `code`, `message` | 稳定 code：`invalid_message`、`unsupported_protocol_version`、`hello_expected`、`unauthorized`、`unexpected_message`、`snapshot_unavailable`、`events_lagged`、`unknown_breakpoint`、`control_lagged`、`metadata_unavailable`、`port_values_lagged`、`runtime_xml_unavailable`、`runtime_xml_error`、`tree_definition_unavailable`、`tree_definition_error`（以及多树的 `tree_not_selected` / `unknown_tree`） |

`event.type` 取值：
- `tree_tick_started { sequence }`
- `tree_tick_finished { sequence, root_state }`
- `node_state_changed { node, old, new, tick_seq }`
- `blackboard_changed { key, change: {kind: "written", value} | {kind: "removed"} }`
- `node_error { node, message }`

其中 `NodeKind` / `NodeState` 的线上枚举均为 snake_case。

### 3.3 黑板值表示（`MonitorValue`）

- 始终包含 `type_name`。
- `bool`、所有整数（i8..i64/u8..u64）、浮点（f32/f64）与 `String` 附带 JSON `value`。
- 可通过 `Monitor::register_value_codec` / `Monitor::register_json_value_codec::<T>()` 注册自定义
  `MonitorValueCodec`（`JsonValueCodec<T>` 基于 `serde::Serialize`/`DeserializeOwned`），使自定义类型
  在快照、实时事件流、录制与回放中附带 JSON `value`；未注册 codec 的自定义类型 `value` 省略（`None`）。
- `Monitor::monitor_value` / `Monitor::monitor_event` 使用已注册 codec 做编码（服务器事件推送与录制均走此路径）。

### 3.4 审计录制与时间戳

- `Monitor::with_clock(Arc<dyn Clock>)` 可注入时钟（默认 `SystemClock`）；事件时间来自核心 `EventMeta`（引擎注入时钟），
  控制命令时间以同一时钟相对树起始时刻计算。
- `AuditRecording`：
  - `initial_tree: Option<MonitorTreeSnapshot>`、`initial_blackboard: Option<MonitorBlackboardSnapshot>`（`start_recording` 时捕获）；
  - `events: Vec<RecordedMonitorEvent>`，每项 `{ elapsed_us, tick_duration_us?, event }`；
  - `commands: Vec<ControlAuditRecord>`，每项 `{ elapsed_us, action }`，`action` 覆盖暂停/恢复/单步、
    添加/删除断点、黑板编辑/删除/清空、halt、替换树与停止录制。
- 端口解析值录制独立于 `AuditRecording`（`Monitor::recorded_port_values()`、`get_port_values_recording`），现有事件/回放文档结构保持不变。
- 访问接口：`Monitor::audit_recording()`、`recorded_records()`、`recorded_commands()`、`replay_audit_recording()`；
  `AuditRecording::{to_json, from_json, to_json_file, from_json_file}`；`AuditReplay` 从初始快照开始回放，
  `AuditReplayState` 包含 `tree`、`nodes`、`blackboard`、`root_state`、`tick_sequence`、`elapsed_us`、
  `tick_duration_us`、`commands`、`events_applied` 与 `errors`。
- `MonitorServerConfig::with_heartbeat_interval(Duration)` 周期发送 `heartbeat`（零间隔钳制为 1ms）；
  `with_handshake_timeout(Duration)` 限制从 TCP 接受到 `Hello` 完成的 TLS/WebSocket/`Hello` 握手时间
  （默认 10 秒），超时关闭连接。
- 待处理命令在真正应用且成功时写入审计记录；`start_recording` 在同一临界区内捕获初始树/黑板快照并
  开启录制，避免事件与命令审计丢失。

### 3.5 端口解析值（`MonitorResolvedPort`）

- 线格式：`{ node: u32, port: String, key: String, direction: "input" | "output" | "in_out", value: MonitorValue, source: "blackboard" | "default" | "written", tick_seq: u64 }`。
- `port` 是逻辑端口声明名（`{key}` 指针重映射后保持不变），`key` 是实际绑定的黑板 key；`value` 与黑板值共用 `MonitorValue` 编解码路径，自定义类型需注册 `MonitorValueCodec` 才会带 JSON `value`。
- 核心采集按观察者启用：`Observer::wants_port_values()` 返回 `true` 才采集；`MonitorObserver` 挂载期间始终返回 `true`，因此即使当前没有订阅者采集也持续开启，外部 GUI 随时可以订阅并在 `port_values_snapshot` 中立即拿到最新值。订阅只控制每 tick 的 `port_values` 推送，不会开启或关闭采集。没有任何观察者请求采集时，树不做端口值克隆/记录。每个 tick 结束时（含错误 tick 路径）通过 `TreePortValuesSnapshot` 回调一次；`MonitorObserver` 合并进镜像并通过独立通道广播。
- 语义：值表示本 tick 内每个 `(node, port)` 最后一次实际 `Input::get`/`Output::set`/`InOut::get|set|modify` 的解析结果。未被读取的端口不出现；镜像保留旧值及其 `tick_seq` 供前端判断陈旧。
- 订阅按连接、由客户端驱动：只有发送 `subscribe_port_values { enabled: true }` 后才会收到 `port_values`，从不订阅的旧客户端不会收到任何新消息类型。多树 `select_tree` 时活跃订阅自动迁移到新树并发送其 `port_values_snapshot`；收到 `port_values_lagged` 后服务端补发新的 `port_values_snapshot`。

### 3.6 节点模型与 XML/定义 Provider

- `Monitor::set_node_models(factory.node_models())` 保存按 ID 排序的节点模型（`MonitorNodeModel` / `MonitorPortModel`）；`get_node_models` 取回。未读取端口也能显示 manifest 的声明方向/类型/默认值/描述。
- `Monitor::set_runtime_xml_provider(Fn() -> Result<String, String>)` 与 `set_tree_definition_provider(...)` 注册宿主侧渲染器（例如包装 `RuntimeXmlObserver::render_xml()` / `render_definition_xml()`）。请求在服务端任务中调用 provider；未配置返回 `runtime_xml_unavailable` / `tree_definition_unavailable`，provider 失败返回 `runtime_xml_error` / `tree_definition_error`。`playact2-monitor` 本身不依赖 XML crate。

### 3.7 端口值录制与回放

- 录制开启期间，每个 tick 的端口值更新保存为 `RecordedPortValues { elapsed_us, tick_seq, values }`，使用独立计数/字节预算（沿用 `limit`/`byte_limit` 配置但独立计数，不影响既有事件/审计限制）。`start_recording` 清空、`stop_recording` 保留、`get_port_values_recording` 取回。
- `PortValuesReplayState`（`Monitor::replay_port_values()`）按顺序应用记录，保留每个 `(node, port)` 最新值并维护 `tick_sequence`/`elapsed_us`/`records_applied`；现有 `ReplayState`/`AuditRecording` 保持不变。

### 3.8 端口值过滤、节流与主动拉取

- `set_port_value_filter { nodes?, ports?, min_interval_ms? }` 按连接生效：`None` 表示不限（全部节点/端口）；节点/端口列表上限 1024 项、单个端口名上限 1024 字节；`min_interval_ms` 上限 24 小时。过滤作用于快照（订阅、修改过滤、`get_port_values`、重同步）和增量。
- 配置 `min_interval_ms` 后，匹配的增量按 `(node, port)` 合并并在间隔边界刷新（最新值/`tick_seq` 生效），限制推送频率但不停止 Monitor 采集。
- `get_port_values` 按需拉取过滤后的 `port_values_snapshot`（重连、滞后恢复或树替换后使用）。

### 3.9 在线树替换

- `replace_tree_definition { request_id?, xml, preserve_blackboard }` 排队整树替换，在宿主 tick 边界（`before_tick` / `apply_pending_commands`）应用，不能在节点 hook 内执行（`Halt`/`ReplaceTree` 都等到边界）。
- 宿主注册 `Monitor::set_tree_rebuilder(Fn(String) -> Result<Tree, String>)`（例如用 `XmlLoader` 解析 XML 并通过 `Factory` 实例化）。成功时 Monitor 自动挂载观察者、可选恢复旧黑板、替换树、刷新树快照/元数据/黑板并清空端口值镜像，返回 `command_result { key: "tree", ok: true }`；失败保留旧树并返回 `ok: false` 与 `error`。新树的节点 ID 与 tick 序列重新开始。

### 3.10 脚本行断点

- `add_breakpoint` 支持 `{kind:"script_line", node?, line, column?}`。脚本节点通过 `NodeContext::script_breakpoint` → `Observer::on_script_breakpoint` 上报行检查点（`playact2-script` 使用 Rhai debugger 按行设置断点）。命中时暂停在脚本求值中，置 `paused = true`，广播 `script_breakpoint_hit { id, node, line, column?, message }` + `control_state`，并阻塞当前 tick 直到 `resume` 或 `step`（暂停期间排队的命令在下一个宿主 tick 边界应用）。核心 `NodeContext`/`Observer` 钩子均为默认空实现，自定义上下文与观察者不受影响。

## 4. 接入方式

```rust
let monitor = Monitor::new();
let mut tree = TreeBuilder::new()
    .with_observer(Box::new(monitor.observer()))
    .build(root)?;
monitor.set_tree_snapshot(tree.tree_snapshot());
monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

let config = MonitorServerConfig::loopback(1667);
let server = MonitorServer::bind(config, monitor).await?;
tokio::spawn(server.run());
```

- `Monitor::observer()` 实现 `Observer`：在 tick 线程内同步更新镜像状态（节点状态、黑板、静态树元数据、宿主发布的节点模型与端口解析值）并通过
  `tokio::sync::broadcast`（默认容量 1024）转发事件；慢客户端触发 `events_lagged` 错误消息。
  可通过 `Monitor::with_buffer_capacities(event_capacity, control_capacity)` 自定义事件流/控制通知缓冲容量（默认 1024/256，0 会被钳制为 1）。
  `MonitorObserver::on_tree_structure` 与 `on_blackboard_snapshot` 自动发布结构元数据及初始/运行期黑板快照，且通过 `wants_port_values()` 始终请求端口采集；不会因为暂无订阅者而停止采集。节点模型用 `monitor.set_node_models(factory.node_models())` 发布，XML 端用 `set_runtime_xml_provider` / `set_tree_definition_provider`，树替换用 `set_tree_rebuilder`。
- 快照：`tree_snapshot()` / `blackboard_snapshot()` 返回由初始快照 + 后续事件维护的只读视图。
- 关闭：`MonitorServer::run_with_shutdown(shutdown_future)` 在 `shutdown` future 完成时返回 `Ok(())`
  并释放监听套接字、不再接受新连接，同时中止并回收所有活动连接任务（`run()` 等价于永不完成的 shutdown）。
- 注意：每次成功的黑板修改都会发出 `BlackboardChanged` 事件——包括 `NodeContext::blackboard_mut()` /
  `Tree::blackboard_mut()` 守卫写入、端口 `Output`/`InOut::set`、`SetBlackboard`/`UnsetBlackboard` 节点、
  `playact2-script` 的脚本节点/条件脚本写入、monitor 在线编辑，以及 `Tree::set_blackboard` / `remove_blackboard` /
  `unset_blackboard` / `copy_blackboard_entry` / `clear_blackboard` / `restore_blackboard`——因此镜像会跟踪所有写入；
  若只需本进程内订阅，仍可使用 `Blackboard::subscribe_entry`。

### 4.1 审计测试覆盖

`tests/audit_recording.rs`（2）：初始快照/时间戳/tick 耗时/控制审计与 `AuditReplay`/JSON 往返；
`tests/protocol_audit.rs`（1）：`get_audit_recording`/`audit_recording`/`timestamped_event`/`event_timestamps`/`heartbeat` 线格式与 schema；
`tests/audit_server.rs`（4）：协议获取审计录制、实时时间戳事件流、心跳、握手超时关闭。

## 5. 连接生命周期

1. 客户端连接 WebSocket（明文 `ws://` 或启用 TLS 后的 `wss://`）。
2. 服务器等待第一条文本消息：解析失败 → `invalid_message` 并关闭；`protocol_version` 不是 `1` →
   `unsupported_protocol_version` 并关闭；非 `hello` → `hello_expected` 并关闭；
   静态 token 或自定义鉴权校验失败 → `unauthorized` 并关闭。
3. 服务器先订阅事件广播与控制通知，再发送 `welcome` 与初始 `control_state`（避免丢失握手后立即发生的事件）。
4. 之后并行处理客户端请求与事件/控制通知推送；非法 JSON 返回 `invalid_message` 但保持连接；
   未知请求类型同样通过 `invalid_message` 报告。
5. 客户端关闭或传输错误时连接任务结束。

## 6. 宿主 tick 循环集成

```rust
while monitor.before_tick(&mut tree) {
    tree.tick_once()?;
    // 可自行 sleep 控制节奏
}
```

- `before_tick(&mut tree) -> bool`：
  1. 应用队列中的在线黑板编辑（`apply_pending_commands`）；
  2. 若 `paused`：等待 `step` 许可或 `resume`；同时仍会响应新到的黑板编辑（唤醒并先应用再继续等待）；
  3. 为当前 `node_before_tick` 断点目标节点安装运行期暂停 hook（每节点仅安装一次，动态新增的断点在下一次通过门控时挂载）；
  4. 返回 `false` 表示收到 `request_shutdown()`，宿主应退出循环。
- 不使用交互控制时无需改变宿主代码（`MonitorObserver` 仍可独立工作），只是暂停/单步不会生效。
- `pause`/`step` 在 tick 边界生效；一个正在执行的 tick 不会被中断。

## 7. 断点语义

事件断点在 `MonitorObserver` 收到观察者事件时求值：
- `node_state`：匹配 `NodeStateChanged` 的节点与**新状态**；
- `node_error`：匹配 `NodeError` 事件（`node` 省略表示任意节点）；
- `blackboard_changed`：匹配 `BlackboardChanged` 事件（写入或删除；`key` 省略表示任意 key）。
命中后：将控制状态置为 `paused = true`，广播对应的 `breakpoint_hit` / `blackboard_breakpoint_hit` 与新的 `control_state`；
宿主在下一个 tick 边界阻塞。
- `port_value`：在 tick 结束时收到端口解析值后求值（`node`/`type_name`/`value` 省略表示任意；`value` 与编码后的 JSON `MonitorValue` 比较）；命中广播 `port_value_breakpoint_hit` 并暂停下一个 tick（不打断当前 tick）。
- `script_line`：在脚本节点求值过程中通过脚本检查点钩子求值（`node`/`column` 可选）；命中广播 `script_breakpoint_hit` 并阻塞当前 tick，直到 `resume` 或 `step`（暂停期间排队的命令在下一个宿主 tick 边界应用）。

节点断点由运行期 `Hook` 在节点 `before_tick`/`after_tick` 阶段求值（依托核心 `Tree::add_hook`，见
[运行期 Guard/Hook 注入](runtime-injection.zh-CN.md)）：
- `node_before_tick { node }`：在节点执行 `tick` **之前**暂停（消息 `node N before tick`），此时节点状态仍为上一状态。
- `node_after_tick { node }`：在节点 `tick` 返回后、`after_tick` hook 阶段暂停（消息 `node N after tick`），
  此时节点 `tick` 已执行但状态转换与父节点返回尚未发生（`host` 的 `tick_once` 尚未完成）；
  注意 guard 以 `Failure`/`Success` 短路时也会进入 `after_tick` hook 阶段，因此同样可命中该断点。
- hook 由 `Monitor::before_tick` 按当前断点列表自动挂载（每节点仅安装一次，动态新增断点在下一次通过门控时挂载）；
  宿主必须通过 `before_tick(&mut tree)` 循环驱动才会生效。
- 命中时：置 `paused = true`，广播 `breakpoint_hit` 与 `control_state`，并阻塞当前节点/ tick。
- `step` 消费一次许可后仅放行当前断点（继续完成该节点/tick）；`resume` 解除暂停并继续运行。
  断点保持启用时，之后每次该节点经过对应阶段都会再次命中。
- 删除断点不会自动解除已经命中的阻塞等待，需要 `resume` 或 `step` 才继续。
- 同一节点重复命中多个断点 id 时全部上报；不存在的节点 id 会被忽略（不挂 hook、不暂停）。
- hook 在每棵树/节点上只安装一次；`Monitor` 与单棵树配合使用。`request_shutdown()` 会唤醒阻塞中的 hook。

## 8. 在线黑板编辑语义

- 支持的值类型：`bool`、`i8`/`i16`/`i32`/`i64`、`u8`/`u16`/`u32`/`u64`、`f32`/`f64`、`string`，
  以及已注册 `MonitorValueCodec` 的自定义类型（`value_type` 与 codec 的 `type_name()` 匹配；`JsonValueCodec<T>` 为 `std::any::type_name::<T>()`）。
- `value_type` 省略时按黑板已有条目的类型推断（内置原始类型或已注册 codec）；新 key 必须显式提供 `value_type`。
- 未注册 codec 的自定义类型不支持在线编辑（返回失败结果，错误说明不支持的类型）。
- 编辑通过 `Tree::set_blackboard` 写入（类型不匹配会失败）；成功后会通知树上的其他观察者
  `BlackboardChanged(Written)` 事件（已挂载 `Monitor::observer()` 时同步更新监控镜像；未挂载时由监控补同步）并返回 `command_result(ok=true)`。
- 删除（`unset_blackboard`）：通过 `Tree::unset_blackboard` 删除任意类型条目并通知树观察者
  `BlackboardChanged(Removed)`；条目存在时返回 `command_result(ok=true)`；条目不存在时返回 `command_result(ok=false)`，
  `error` 包含 `does not exist`，且不产生黑板事件。
- 清空（`clear_blackboard`）：调用 `Tree::clear_blackboard` 清空全部条目并按排序后的 key 顺序为每个被移除条目
  通知树观察者 `BlackboardChanged(Removed)`，随后返回 `command_result(ok=true, key="*")`；空黑板清空同样成功且不产生事件。
- 若未创建/未挂载 `MonitorObserver`（包括调用过 `Monitor::observer()` 但未加入树的情况），排队命令仍通过 `Tree` 黑板方法执行并通知树上其他观察者，
  监控镜像通过命令应用后的事件/快照同步（不会重复处理已由 `MonitorObserver` 接收的事件）。
- 在线中止（`halt`）：`node` 省略时调用 `Tree::halt()`，否则调用 `Tree::halt_node(NodeId)`；仅在宿主 tick 边界
  （`before_tick` / `apply_pending_commands`，包括暂停在 tick 边界时）应用并返回 `command_result`。
  若命令在节点 hook 暂停等待期间入队，会保留到当前 tick 结束后的下一次 `before_tick` 再应用（hook 内不会中止当前 tick）。
  挂载 `MonitorObserver` 时状态变化通过 `node_state_changed` 实时广播；未挂载时根据中止前后节点状态差异补发
  `node_state_changed` 事件并同步更新监控快照。
- 命令排入队列后由宿主线程在 `before_tick` / `apply_pending_commands` 中应用，因此是线程安全的
  （Tree 始终只在宿主线程访问）；当宿主暂停在节点前/后断点 hook 内时，hook 等待循环会立即取出并应用
  排队中的非 `halt` 编辑（通过节点上下文写入黑板并发出观察者事件与 `command_result`），无需先 `resume`/`step`；
  `halt` 保留到 tick 边界，且排在 `halt` 之后的编辑命令仍会立即应用。未挂载 `MonitorObserver` 时，hook 内应用的编辑
  也会同步更新监控镜像并向监控事件流补发 `BlackboardChanged`。

## 9. 录制与限制

- `start_recording` 清空缓冲区并记录后续 `ObserverEvent`（转成 `MonitorEvent`）；`stop_recording` 保留内容；
  `get_recording` 返回副本。
- 录制缓冲默认事件上限为 100000 条，同时有默认 64 MiB 字节预算与 100000 条命令预算；
  可通过 `Monitor::set_recording_limit(Some(n))`、`set_recording_byte_limit`、`set_recording_command_limit`
  调整（达到上限后后续事件/命令不再追加，直到下一次 `start_recording` 清空；`None` 恢复对应限制为不限制，
  对已录制内容不截断）。离线回放与状态重建见第 11 节。
- 已知限制：未注册 `MonitorValueCodec` 的自定义类型黑板值与端口解析值仅上报类型名，不带值；
  服务端不持久化事件历史，订阅者重连后需重新 `get_tree` / `get_tree_metadata` / `get_blackboard` / `get_node_models`，再执行 `subscribe_port_values` 或 `get_port_values` 获取快照。端口值录制独立于 `AuditRecording`/`ReplayState`；XML/定义依赖宿主 provider；脚本断点暂停在 tick 内部，黑板编辑命令延迟到下一个 tick 边界应用；在线树替换要求宿主注册 rebuilder，并会重置节点 ID/tick 序列。

## 10. 测试覆盖

- `tests/protocol.rs`（7）：客户端/服务器 envelope（含 `protocol_version: 1`）与消息往返、核心快照/事件转换、JSON Schema 内容、服务器配置鉴权校验。
- `tests/protocol_interactive.rs`（4）：统一后的交互消息类型与标签、断点条件序列化、Schema 覆盖交互消息。
- `tests/server.rs`（6）：握手与快照请求、状态事件流、握手错误（版本不符/非 hello/非法 JSON）、token 鉴权、非法消息保持连接、无快照错误。
- `tests/interactive_control.rs`（6）：暂停/单步/恢复门控（真实线程）、pending steps 清零、
  状态断点与错误断点暂停通知、黑板类型推断/显式类型/错误路径、录制开始/停止/清空。
- `tests/interactive_server.rs`（9）：握手与能力/快照、暂停-单步-恢复-在线编辑端到端、
  在线删除黑板条目端到端、在线清空黑板端到端、事件断点命中暂停与删除/继续、节点 tick 前断点端到端、
  节点 tick 后断点端到端、录制命令端到端、鉴权与错误处理。
- `tests/node_breakpoint.rs`（4）：节点前断点执行前阻塞与单步/恢复、运行中新增断点生效、
  缺失节点忽略、`node_before_tick` 线格式与 schema。
- `tests/node_after_breakpoint.rs`（3）：节点后断点在 tick 完成前阻塞与单步/恢复、
  缺失节点忽略、`node_after_tick` 线格式与 schema。
- `tests/hook_blackboard_edit.rs`（1）：暂停在节点断点 hook 内时在线黑板编辑立即应用并更新监控镜像。
- `tests/hook_command_order.rs`（1）：hook 暂停期间先排队 `halt` 再排队黑板编辑时，编辑仍立即应用、`halt` 延后到 tick 边界。
- `tests/unattached_halt_events.rs`（1）：未挂载 `MonitorObserver` 时应用 `halt` 仍向监控事件流补发 `node_state_changed` 并同步快照。
- `tests/unattached_hook_edit_events.rs`（1）：未挂载 `MonitorObserver` 时在节点 hook 暂停期间应用的黑板编辑仍更新监控快照并广播 `BlackboardChanged`。
- `tests/blackboard_unset.rs`（2）：排队删除命令成功/缺失报错与快照更新、`unset_blackboard` 线格式与 schema。
- `tests/blackboard_clear_command.rs`（2）：排队清空命令移除全部条目与结果、`clear_blackboard` 线格式与 schema。
- `tests/observer_propagation.rs`（2）：在线编辑/删除/清空通知树上的其他观察者、未挂载监控观察者时仍更新监控镜像。
- `tests/value_codec.rs`（3）：自定义 JSON codec 编码快照/事件/录制、在线编辑类型推断与显式 `value_type`/错误路径、节点 hook 暂停期间编辑自定义类型。
- `tests/halt_command.rs`（3）：排队整树中止并更新快照/结果、排队指定节点中止与越界节点报错、`halt` 线格式与 schema。
- `tests/blackboard_breakpoint.rs`（3）：指定 key 黑板变更断点暂停与通知、任意 key 匹配写入/删除、`blackboard_changed` 条件与 `blackboard_breakpoint_hit` 线格式及 schema。
- `tests/server_extensions.rs`（2）：WebSocket 端到端 `halt` 命令（单步运行后中止并看到快照回到 `Idle`）、WebSocket 端到端黑板变更断点命中消息与控制状态暂停。
- `tests/recording_limit.rs`（2）：`set_recording_limit` 上限截断与 `start_recording` 清空/`None` 取消上限、跨多个 tick 达上限后停止追加。
- `tests/event_capacity.rs`（2）：自定义广播缓冲容量触发 `Lagged` 计数、容量 0 被钳制为 1。
- `tests/port_values_stream.rs`（5）：元数据/端口值协议线格式与 schema 往返；无订阅者时持续采集与订阅后流式推送；WebSocket 元数据 + 订阅快照/增量/取消订阅；自定义 codec 编码；多树 `select_tree` 订阅迁移。
- `tests/custom_auth.rs`（3）：自定义鉴权读取握手头/Cookie/查询参数/`hello` token 与拒绝消息；非 loopback 自定义鉴权配置；`with_port`/`port` 自定义端口配置。
- `tests/node_models.rs`（3）：节点模型线格式/schema 往返；初始黑板自动发布 + `set_node_models`；WebSocket `get_node_models`。
- `tests/port_recording.rs`（3）：端口值录制/回放状态与上限；线格式/schema；服务端 `get_port_values_recording`。
- `tests/runtime_xml_provider.rs`（2）：XML/定义协议往返/schema；provider 已配置/未配置/错误响应。
- `tests/port_breakpoints.rs`（3）：`port_value` 断点往返/schema；匹配暂停与命中；不匹配不暂停。
- `tests/port_value_filter.rs`（3）：过滤协议往返/schema；节点/端口过滤与 `get_port_values` 语义；`min_interval_ms` 合并。
- `tests/tree_replacement.rs`（3）：替换协议/schema；整树替换状态/黑板/端口重置；失败保留旧树及未配置 rebuilder 报错。
- `tests/script_breakpoints.rs`（3）：脚本行断点协议/schema；tick 内暂停并恢复；不匹配行不暂停。
- 核心 `playact2/tests/resolved_ports.rs`（3）、`initial_blackboard_snapshot.rs`（1）与 `playact2-script/tests/script_breakpoints.rs`（3）：端口采集、初始黑板钩子与脚本行检查点。
- `tests/observer_propagation_untracked.rs`（1）：创建过 `Monitor::observer()` 但未挂载到树时，在线编辑仍通知其他树观察者并同步监控镜像。
- `tests/tls_server.rs`（3）：自签名证书 `with_tls_pem` 的 `wss://` 握手与 welcome、非法 PEM 返回 `MonitorError::Tls`、`with_tls_files` 从文件加载及缺失文件报错。
- `tests/server_shutdown.rs`（2）：关闭后任务结束且端口释放、已就绪 shutdown 立即返回；
  `tests/server_shutdown_connections.rs`（1）：关闭时活动客户端连接被中止/关闭。

## 11. 录制回放（离线状态重建）

`playact2-monitor` 提供 `Replay` / `ReplayState`，把录制或导出的 `MonitorEvent` 序列回放为可逐步检查的状态：

```rust
use playact2_monitor::{Monitor, Replay};

let mut replay = monitor.replay_recording();       // 或 Replay::new(events) / Replay::from_slice(&events)
replay.step();                                     // 应用一个事件，返回 Some(&MonitorEvent)；末尾返回 None
assert!(replay.seek(replay.event_count() / 2));    // 跳转到第 N 个已应用事件（越界返回 false）
let state = replay.state();
replay.rewind();                                   // 回到开头（清空状态）
replay.finish();                                   // 应用剩余全部事件
```

`ReplayState`（`Default + PartialEq + Clone`）字段：
- `tick_sequence: u64`：最近 `tree_tick_started` / `tree_tick_finished` 的序号；
- `root_state: Option<MonitorNodeState>`：最近 `tree_tick_finished` 的根状态；
- `nodes: BTreeMap<u32, MonitorNodeState>`：按 `node_state_changed` 重建的节点状态；
- `blackboard: BTreeMap<String, MonitorValue>`：`written` 覆盖、`removed` 删除后的黑板值；
- `errors: Vec<ReplayNodeError>`：按顺序累积的 `node_error`（`node` + `message`）；
- `events_applied: usize`：已应用事件数。

`ReplayState::apply(&event)` / `ReplayState::from_events(&events)` 可直接用于无游标的一次性重建。
回放仅处理事件流状态重建，不重新执行树或发送网络命令。

回放测试 `tests/replay.rs`（3 个）：逐步应用事件与状态字段校验、`seek`/`rewind`/`finish` 前缀状态一致性、
`Monitor` 真实录制（`sequence` + `AlwaysSuccess` + `SetBlackboard`）回放结果与 live tree 最终状态/黑板/快照一致。

录制持久化：`Replay::to_json()` / `Replay::from_json(json)` 以 `MonitorEvent` JSON 数组读写事件，
`Replay::to_json_file(path)` / `Replay::from_json_file(path)` 读写文件；解析失败返回
`std::io::ErrorKind::InvalidData`，文件错误保留 `io::Error` 类型（如 `NotFound`）。
测试 `tests/replay_persistence.rs`（2 个）：JSON 文本往返/非法 JSON 错误、JSON 文件往返/缺失文件错误。
