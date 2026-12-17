//! 同步观察者回调与事件类型。

use crate::api::manifest::NodeKind;
use crate::api::node::NodeId;
use crate::api::status::NodeState;
use crate::api::value::ValueView;

/// 节点状态转换事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeStateChange {
    pub node: NodeId,
    pub old: NodeState,
    pub new: NodeState,
    pub tick_seq: u64,
}

/// 黑板变更种类。
#[derive(Debug, Clone)]
pub enum BlackboardChangeKind {
    Written(ValueView),
    Removed,
}

/// 黑板变更事件。
#[derive(Debug, Clone)]
pub struct BlackboardChange {
    pub key: String,
    pub kind: BlackboardChangeKind,
}

impl BlackboardChange {
    pub fn written(key: impl Into<String>, value: ValueView) -> Self {
        Self {
            key: key.into(),
            kind: BlackboardChangeKind::Written(value),
        }
    }

    pub fn removed(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            kind: BlackboardChangeKind::Removed,
        }
    }
}

/// 节点执行错误事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeErrorEvent {
    pub node: NodeId,
    pub message: String,
}

/// 引擎发出的观察者事件。
#[derive(Debug, Clone)]
pub enum ObserverEvent {
    NodeStateChanged(NodeStateChange),
    TreeTickStarted {
        sequence: u64,
    },
    TreeTickFinished {
        sequence: u64,
        root_state: NodeState,
    },
    BlackboardChanged(BlackboardChange),
    NodeError(NodeErrorEvent),
}

/// 同步观察者回调 trait；由引擎在事件发生时同步调用。
pub trait Observer {
    fn on_event(&mut self, event: &ObserverEvent);
}

/// 运行期追加观察者的句柄标识（由 `Tree::add_observer` 返回，用于 `Tree::remove_observer`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObserverId(pub u64);

impl ObserverId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// 单个节点的只读快照。
#[derive(Debug, Clone)]
pub struct NodeSnapshot {
    pub id: NodeId,
    pub name: String,
    pub full_path: String,
    pub kind: NodeKind,
    pub state: NodeState,
    pub children: Vec<NodeId>,
}

/// 整棵树的只读快照。
#[derive(Debug, Clone)]
pub struct TreeSnapshot {
    pub root: NodeId,
    pub nodes: Vec<NodeSnapshot>,
}
