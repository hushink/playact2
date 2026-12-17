//! playact2 自有监控协议的线格式类型与 JSON Schema 契约（WebSocket 文本帧 + JSON）。
//! 当前统一为协议版本 1（每条 envelope 携带 `protocol_version`）。

use playact2::{
    BlackboardChangeKind, BlackboardSnapshot, NodeKind, NodeState, ObserverEvent, TreeSnapshot,
    ValueView,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::replay::{AuditRecording, RecordedMonitorEvent};

/// 当前协议版本（开发阶段统一为 1）。
pub const PROTOCOL_VERSION: u32 = 1;

/// 服务器在 `Welcome` 中声明的能力。
pub const CAPABILITIES: &[&str] = &[
    "tree_snapshot",
    "state_stream",
    "blackboard_snapshot",
    "blackboard_changes",
    "interactive",
    "control",
    "breakpoints",
    "blackboard_edit",
    "recording",
    "audit_recording",
    "event_timestamps",
    "heartbeat",
];

/// 客户端 → 服务器 envelope（每条消息携带协议版本）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClientEnvelope {
    pub protocol_version: u32,
    pub message: ClientMessage,
}

/// 客户端请求消息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// 握手；非 loopback 连接必须提供 token。
    Hello {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
    },
    /// 请求树结构与当前节点状态快照。
    GetTree,
    /// 请求黑板只读快照。
    GetBlackboard,
    /// 暂停：下一次宿主 `before_tick` 阻塞（不中断正在进行的 tick）。
    Pause,
    /// 恢复运行并清空未消费的单步许可。
    Resume,
    /// 单步：允许一次 tick（未暂停时先暂停再允许一次）。
    Step,
    /// 添加/更新断点。
    AddBreakpoint {
        id: String,
        condition: BreakpointCondition,
    },
    /// 删除断点；不存在返回 `unknown_breakpoint` 错误。
    RemoveBreakpoint {
        id: String,
    },
    /// 在线修改黑板值（在宿主 tick 之间或节点 hook 暂停时应用）。
    SetBlackboard {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        key: String,
        value: Value,
        /// 目标类型：`bool`/`i8`..`i64`/`u8`..`u64`/`f32`/`f64`/`string`；
        /// 省略时按已有条目的类型推断（新 key 必须显式指定）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value_type: Option<String>,
    },
    /// 在线删除黑板条目（在宿主 tick 边界或节点 hook 暂停等待时应用）。
    UnsetBlackboard {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        key: String,
    },
    /// 在线清空黑板全部条目（`command_result.key` 固定为 `"*"`）。
    ClearBlackboard {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
    },
    /// 在线中止整棵树或指定节点（在宿主 tick 边界应用；`node` 省略表示整棵树）。
    /// `command_result.key` 为 `"*"`（整棵树）或节点编号。
    Halt {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<u32>,
    },
    StartRecording,
    StopRecording,
    GetRecording,
    /// 获取带时间戳、初始快照与控制命令审计的完整录制文档。
    GetAuditRecording,
    /// 切换实时事件流是否携带时间元数据（开启后改为推送 `timestamped_event`）。
    SetEventTimestamps {
        enabled: bool,
    },
}

/// 断点触发条件（事件断点在观察者事件到达时求值；`node_before_tick` 由运行期 hook 在节点 tick 前求值）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BreakpointCondition {
    /// 指定节点进入指定状态（命中后暂停下一次 tick）。
    NodeState { node: u32, state: MonitorNodeState },
    /// 节点执行出错（`node` 省略表示任意节点）。
    NodeError {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<u32>,
    },
    /// 指定节点即将 tick 前暂停（需宿主通过 `Monitor::before_tick` 驱动以挂载 hook）。
    NodeBeforeTick { node: u32 },
    /// 指定节点 tick 返回后（`after_tick` hook 阶段、状态更新前）暂停。
    NodeAfterTick { node: u32 },
    /// 黑板条目变更（`key` 省略表示任意 key）；命中后暂停下一次 tick。
    BlackboardChanged {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
    },
}

/// 断点定义。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BreakpointInfo {
    pub id: String,
    pub condition: BreakpointCondition,
}

/// 控制状态快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ControlStateInfo {
    pub paused: bool,
    pub pending_steps: u32,
    pub recording: bool,
    pub breakpoints: Vec<BreakpointInfo>,
}

/// 断点命中通知。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BreakpointHitInfo {
    pub id: String,
    pub node: u32,
    pub message: String,
}

/// 黑板变更断点命中通知。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlackboardBreakpointHitInfo {
    pub id: String,
    pub key: String,
    pub message: String,
}

/// 在线黑板编辑/中止结果通知。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CommandResultInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    pub key: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// 控制面通知（用于 `Monitor::subscribe_control` 与服务器的消息转换）。
#[derive(Debug, Clone, PartialEq)]
pub enum ControlNotification {
    State(ControlStateInfo),
    BreakpointHit(BreakpointHitInfo),
    BlackboardBreakpointHit(BlackboardBreakpointHitInfo),
    CommandResult(CommandResultInfo),
}

/// 服务器 → 客户端 envelope（每条消息携带协议版本）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ServerEnvelope {
    pub protocol_version: u32,
    pub message: ServerMessage,
}

/// 服务器推送/响应消息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// 握手成功。
    Welcome {
        server_version: String,
        capabilities: Vec<String>,
    },
    /// 树结构与节点状态快照。
    TreeSnapshot { tree: MonitorTreeSnapshot },
    /// 黑板只读快照。
    BlackboardSnapshot {
        blackboard: MonitorBlackboardSnapshot,
    },
    /// 实时观察者事件。
    Event { event: MonitorEvent },
    /// 控制状态。
    ControlState {
        paused: bool,
        pending_steps: u32,
        recording: bool,
        breakpoints: Vec<BreakpointInfo>,
    },
    /// 断点命中通知。
    BreakpointHit {
        id: String,
        node: u32,
        message: String,
    },
    /// 黑板变更断点命中通知。
    BlackboardBreakpointHit {
        id: String,
        key: String,
        message: String,
    },
    /// 在线黑板编辑/中止结果。
    CommandResult {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        key: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// 录制事件列表。
    Recording { events: Vec<MonitorEvent> },
    /// 完整审计录制文档（初始快照 + 带时间戳事件 + 控制命令审计）。
    AuditRecording { recording: AuditRecording },
    /// 带时间戳与 tick 耗时的实时事件（客户端开启 `SetEventTimestamps` 后发送）。
    TimestampedEvent { record: RecordedMonitorEvent },
    /// 对 `SetEventTimestamps` 的确认。
    EventTimestamps { enabled: bool },
    /// 服务器心跳（启用 `with_heartbeat_interval` 时周期性发送）。
    Heartbeat { elapsed_ms: u64 },
    /// 错误（code 为稳定的机器可读标识）。
    Error { code: String, message: String },
}

impl ServerMessage {
    pub(crate) fn from_control(notification: ControlNotification) -> Self {
        match notification {
            ControlNotification::State(state) => ServerMessage::ControlState {
                paused: state.paused,
                pending_steps: state.pending_steps,
                recording: state.recording,
                breakpoints: state.breakpoints,
            },
            ControlNotification::BreakpointHit(hit) => ServerMessage::BreakpointHit {
                id: hit.id,
                node: hit.node,
                message: hit.message,
            },
            ControlNotification::BlackboardBreakpointHit(hit) => {
                ServerMessage::BlackboardBreakpointHit {
                    id: hit.id,
                    key: hit.key,
                    message: hit.message,
                }
            }
            ControlNotification::CommandResult(result) => ServerMessage::CommandResult {
                request_id: result.request_id,
                key: result.key,
                ok: result.ok,
                error: result.error,
            },
        }
    }
}

/// 节点的线上分类枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MonitorNodeKind {
    Action,
    Condition,
    Control,
    Decorator,
}

impl From<NodeKind> for MonitorNodeKind {
    fn from(kind: NodeKind) -> Self {
        match kind {
            NodeKind::Action => MonitorNodeKind::Action,
            NodeKind::Condition => MonitorNodeKind::Condition,
            NodeKind::Control => MonitorNodeKind::Control,
            NodeKind::Decorator => MonitorNodeKind::Decorator,
        }
    }
}

/// 节点的线上状态枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MonitorNodeState {
    Idle,
    Running,
    Success,
    Failure,
    Skipped,
}

impl From<NodeState> for MonitorNodeState {
    fn from(state: NodeState) -> Self {
        match state {
            NodeState::Idle => MonitorNodeState::Idle,
            NodeState::Running => MonitorNodeState::Running,
            NodeState::Success => MonitorNodeState::Success,
            NodeState::Failure => MonitorNodeState::Failure,
            NodeState::Skipped => MonitorNodeState::Skipped,
        }
    }
}

/// 树的只读快照（线上格式）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MonitorTreeSnapshot {
    pub root: u32,
    pub nodes: Vec<MonitorNodeSnapshot>,
}

impl From<TreeSnapshot> for MonitorTreeSnapshot {
    fn from(snapshot: TreeSnapshot) -> Self {
        Self {
            root: snapshot.root.raw(),
            nodes: snapshot
                .nodes
                .into_iter()
                .map(|node| MonitorNodeSnapshot {
                    id: node.id.raw(),
                    name: node.name,
                    full_path: node.full_path,
                    kind: node.kind.into(),
                    state: node.state.into(),
                    children: node.children.into_iter().map(|id| id.raw()).collect(),
                })
                .collect(),
        }
    }
}

/// 单个节点的线上快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MonitorNodeSnapshot {
    pub id: u32,
    pub name: String,
    pub full_path: String,
    pub kind: MonitorNodeKind,
    pub state: MonitorNodeState,
    pub children: Vec<u32>,
}

/// 黑板值的只读表示：始终带类型名；原始类型与字符串附带 JSON 值，其它类型 `value` 为 `None`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MonitorValue {
    pub type_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

impl MonitorValue {
    pub fn from_value_view(view: &ValueView) -> Self {
        Self {
            type_name: view.type_name().to_string(),
            value: primitive_json(view),
        }
    }
}

impl From<&ValueView> for MonitorValue {
    fn from(view: &ValueView) -> Self {
        Self::from_value_view(view)
    }
}

fn primitive_json(view: &ValueView) -> Option<Value> {
    macro_rules! check {
        ($($ty:ty),* $(,)?) => {
            $(
                if let Some(value) = view.downcast_ref::<$ty>() {
                    return serde_json::to_value(value).ok();
                }
            )*
        };
    }
    check!(bool, String, i8, i16, i32, i64, u8, u16, u32, u64, f32, f64);
    None
}

/// 黑板条目的线上格式。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MonitorBlackboardEntry {
    pub key: String,
    pub value: MonitorValue,
}

/// 黑板只读快照（按 key 排序）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct MonitorBlackboardSnapshot {
    pub entries: Vec<MonitorBlackboardEntry>,
}

impl From<BlackboardSnapshot> for MonitorBlackboardSnapshot {
    fn from(snapshot: BlackboardSnapshot) -> Self {
        Self {
            entries: snapshot
                .entries
                .into_iter()
                .map(|(key, view)| MonitorBlackboardEntry {
                    key,
                    value: MonitorValue::from_value_view(&view),
                })
                .collect(),
        }
    }
}

/// 黑板变更的线上格式。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MonitorBlackboardChange {
    Written { value: MonitorValue },
    Removed,
}

/// 实时观察者事件的线上格式。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MonitorEvent {
    NodeStateChanged {
        node: u32,
        old: MonitorNodeState,
        new: MonitorNodeState,
        tick_seq: u64,
    },
    TreeTickStarted {
        sequence: u64,
    },
    TreeTickFinished {
        sequence: u64,
        root_state: MonitorNodeState,
    },
    BlackboardChanged {
        key: String,
        change: MonitorBlackboardChange,
    },
    NodeError {
        node: u32,
        message: String,
    },
}

impl MonitorEvent {
    pub(crate) fn from_observer_with(
        event: ObserverEvent,
        mut monitor_value: impl FnMut(&ValueView) -> MonitorValue,
    ) -> Self {
        match event {
            ObserverEvent::NodeStateChanged(change) => MonitorEvent::NodeStateChanged {
                node: change.node.raw(),
                old: change.old.into(),
                new: change.new.into(),
                tick_seq: change.tick_seq,
            },
            ObserverEvent::TreeTickStarted { sequence } => {
                MonitorEvent::TreeTickStarted { sequence }
            }
            ObserverEvent::TreeTickFinished {
                sequence,
                root_state,
            } => MonitorEvent::TreeTickFinished {
                sequence,
                root_state: root_state.into(),
            },
            ObserverEvent::BlackboardChanged(change) => MonitorEvent::BlackboardChanged {
                key: change.key,
                change: match change.kind {
                    BlackboardChangeKind::Written(view) => MonitorBlackboardChange::Written {
                        value: monitor_value(&view),
                    },
                    BlackboardChangeKind::Removed => MonitorBlackboardChange::Removed,
                },
            },
            ObserverEvent::NodeError(error) => MonitorEvent::NodeError {
                node: error.node.raw(),
                message: error.message,
            },
        }
    }
}

impl From<ObserverEvent> for MonitorEvent {
    fn from(event: ObserverEvent) -> Self {
        Self::from_observer_with(event, MonitorValue::from_value_view)
    }
}

/// 生成协议的 JSON Schema 契约（能力列表 + client + server）。
pub fn protocol_schema() -> Value {
    let client = schemars::schema_for!(ClientEnvelope).to_value();
    let server = schemars::schema_for!(ServerEnvelope).to_value();
    serde_json::json!({
        "protocol_version": PROTOCOL_VERSION,
        "capabilities": CAPABILITIES,
        "client": client,
        "server": server,
    })
}
