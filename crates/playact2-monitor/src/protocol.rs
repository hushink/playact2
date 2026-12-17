//! 自有监控协议 v1 的线格式类型与 JSON Schema 契约（WebSocket 文本帧 + JSON）。

use playact2::{
    BlackboardChangeKind, BlackboardSnapshot, NodeKind, NodeState, ObserverEvent, TreeSnapshot,
    ValueView,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 当前协议版本。
pub const PROTOCOL_VERSION: u32 = 1;

/// 服务器在 `Welcome` 中声明的能力。
pub const CAPABILITIES: &[&str] = &[
    "tree_snapshot",
    "state_stream",
    "blackboard_snapshot",
    "blackboard_changes",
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
    /// 错误（code 为稳定的机器可读标识）。
    Error { code: String, message: String },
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

/// 生成协议 v1 的版本化 JSON Schema 契约（client + server 两部分）。
pub fn protocol_schema() -> Value {
    let client = schemars::schema_for!(ClientEnvelope).to_value();
    let server = schemars::schema_for!(ServerEnvelope).to_value();
    serde_json::json!({
        "protocol_version": PROTOCOL_VERSION,
        "client": client,
        "server": server,
    })
}
