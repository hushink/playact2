//! 监控协议 v2：在 v1 只读能力之上增加交互控制
//! （暂停/恢复/单步、事件断点、在线黑板编辑、事件录制）。

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::protocol::{
    MonitorBlackboardSnapshot, MonitorEvent, MonitorNodeState, MonitorTreeSnapshot,
};

/// 交互式监控协议版本。
pub const PROTOCOL_VERSION_V2: u32 = 2;

/// v2 服务器在 `Welcome` 中声明的能力。
pub const CAPABILITIES_V2: &[&str] = &[
    "tree_snapshot",
    "state_stream",
    "blackboard_snapshot",
    "blackboard_changes",
    "interactive",
    "control",
    "breakpoints",
    "blackboard_edit",
    "recording",
];

/// 客户端 → 服务器 v2 envelope。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClientEnvelopeV2 {
    pub protocol_version: u32,
    pub message: ClientMessageV2,
}

/// 客户端 v2 请求消息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessageV2 {
    Hello {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
    },
    GetTree,
    GetBlackboard,
    Pause,
    Resume,
    Step,
    AddBreakpoint {
        id: String,
        condition: BreakpointCondition,
    },
    RemoveBreakpoint {
        id: String,
    },
    /// 在线修改黑板值（在宿主线程的两次 tick 之间应用）。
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

/// 在线黑板编辑结果通知。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CommandResultInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    pub key: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// 控制面通知（用于 `Monitor::subscribe_control` 与 v2 服务器的消息转换）。
#[derive(Debug, Clone, PartialEq)]
pub enum ControlNotification {
    State(ControlStateInfo),
    BreakpointHit(BreakpointHitInfo),
    BlackboardBreakpointHit(BlackboardBreakpointHitInfo),
    CommandResult(CommandResultInfo),
}

/// 服务器 → 客户端 v2 envelope。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ServerEnvelopeV2 {
    pub protocol_version: u32,
    pub message: ServerMessageV2,
}

/// 服务器 v2 推送/响应消息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessageV2 {
    Welcome {
        server_version: String,
        capabilities: Vec<String>,
    },
    TreeSnapshot {
        tree: MonitorTreeSnapshot,
    },
    BlackboardSnapshot {
        blackboard: MonitorBlackboardSnapshot,
    },
    Event {
        event: MonitorEvent,
    },
    ControlState {
        paused: bool,
        pending_steps: u32,
        recording: bool,
        breakpoints: Vec<BreakpointInfo>,
    },
    BreakpointHit {
        id: String,
        node: u32,
        message: String,
    },
    BlackboardBreakpointHit {
        id: String,
        key: String,
        message: String,
    },
    CommandResult {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        key: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Recording {
        events: Vec<MonitorEvent>,
    },
    Error {
        code: String,
        message: String,
    },
}

impl ServerMessageV2 {
    pub(crate) fn from_control(notification: ControlNotification) -> Self {
        match notification {
            ControlNotification::State(state) => ServerMessageV2::ControlState {
                paused: state.paused,
                pending_steps: state.pending_steps,
                recording: state.recording,
                breakpoints: state.breakpoints,
            },
            ControlNotification::BreakpointHit(hit) => ServerMessageV2::BreakpointHit {
                id: hit.id,
                node: hit.node,
                message: hit.message,
            },
            ControlNotification::BlackboardBreakpointHit(hit) => {
                ServerMessageV2::BlackboardBreakpointHit {
                    id: hit.id,
                    key: hit.key,
                    message: hit.message,
                }
            }
            ControlNotification::CommandResult(result) => ServerMessageV2::CommandResult {
                request_id: result.request_id,
                key: result.key,
                ok: result.ok,
                error: result.error,
            },
        }
    }
}

/// 生成协议 v2 的版本化 JSON Schema 契约（client + server 两部分）。
pub fn protocol_schema_v2() -> Value {
    let client = schemars::schema_for!(ClientEnvelopeV2).to_value();
    let server = schemars::schema_for!(ServerEnvelopeV2).to_value();
    serde_json::json!({
        "protocol_version": PROTOCOL_VERSION_V2,
        "capabilities": CAPABILITIES_V2,
        "client": client,
        "server": server,
    })
}
