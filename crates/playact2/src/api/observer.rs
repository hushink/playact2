//! 同步观察者回调与事件类型。

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::api::manifest::NodeKind;
use crate::api::node::NodeId;
use crate::api::status::{NodeState, Status};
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

/// 事件附带的引擎时钟时间元数据。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventMeta {
    /// 事件发生时注入时钟的 `Instant`。
    pub timestamp: Instant,
    /// 自 `Tree` 构建以来的引擎时钟耗时。
    pub elapsed: Duration,
    /// 仅 `TreeTickFinished` 事件携带本次根 tick 耗时；其他事件为 `None`。
    pub tick_duration: Option<Duration>,
}

/// 节点 tick 监视回调收到的信息。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickMonitorInfo {
    pub node: NodeId,
    /// 节点 `tick()` 返回的原始状态（post-tick hook 覆盖前）。
    pub status: Status,
    /// 本次节点 `tick()` 的引擎时钟耗时。
    pub duration: Duration,
    /// tick 结束时的引擎时钟时刻。
    pub timestamp: Instant,
    /// 所属树 tick 序号。
    pub tick_seq: u64,
}

/// 同步观察者回调 trait；由引擎在事件发生时同步调用。
pub trait Observer {
    fn on_event(&mut self, event: &ObserverEvent);

    /// 带引擎时钟元数据的回调；默认转发到 [`Observer::on_event`]。
    fn on_event_with_meta(&mut self, event: &ObserverEvent, _meta: &EventMeta) {
        self.on_event(event);
    }

    /// 树构建完成或运行期追加观察者时收到当前树快照（默认忽略）。
    fn on_tree_snapshot(&mut self, _snapshot: &TreeSnapshot) {}

    /// 刷出缓冲（默认无操作）。
    fn flush(&mut self) {}

    /// 观察者是否仍然有效（内部用于清理已取消的订阅；默认恒为真）。
    fn is_alive(&self) -> bool {
        true
    }
}

type ClearCallback = Rc<dyn Fn()>;

/// 逐节点状态订阅句柄；`cancel()` 或 `Drop` 后不再收到回调。
pub struct StatusSubscription {
    id: u64,
    active: Arc<AtomicBool>,
    clear: ClearCallback,
}

impl fmt::Debug for StatusSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StatusSubscription")
            .field("id", &self.id)
            .finish()
    }
}

impl StatusSubscription {
    pub(crate) fn new(id: u64, active: Arc<AtomicBool>, clear: ClearCallback) -> Self {
        Self { id, active, clear }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.active.store(false, Ordering::SeqCst);
        (self.clear)();
    }
}

impl Drop for StatusSubscription {
    fn drop(&mut self) {
        self.cancel();
    }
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
