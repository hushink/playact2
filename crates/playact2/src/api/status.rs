//! 状态类型：节点返回值 `Status`、引擎状态 `NodeState`、子节点调用结果 `TickOutcome`。

/// 节点 `tick()` 的返回值。
///
/// 不允许返回 `Idle`（引擎态）；包含 `Skipped` 是为了让复合节点像上游一样
/// 向上传播"全部子节点被跳过"的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    Success,
    Failure,
    Running,
    Skipped,
}

/// 引擎维护的节点状态，默认 `Idle`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NodeState {
    #[default]
    Idle,
    Running,
    Success,
    Failure,
    /// 由守卫短路触发；节点 `tick()` 本身不可能产生该状态。
    Skipped,
}

impl NodeState {
    /// 与上游 `isStatusActive` 一致：非 Idle 且非 Skipped。
    pub const fn is_active(self) -> bool {
        !matches!(self, NodeState::Idle | NodeState::Skipped)
    }

    /// 终态：Success 或 Failure。
    pub const fn is_completed(self) -> bool {
        matches!(self, NodeState::Success | NodeState::Failure)
    }
}

impl From<Status> for NodeState {
    fn from(status: Status) -> Self {
        match status {
            Status::Success => NodeState::Success,
            Status::Failure => NodeState::Failure,
            Status::Running => NodeState::Running,
            Status::Skipped => NodeState::Skipped,
        }
    }
}

/// 引擎调用子节点（`NodeContext::tick_child`）得到的结果。
///
/// 节点本身只能返回 [`Status`]；`Skipped` 仅由引擎的守卫短路产生。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TickOutcome {
    Running,
    Success,
    Failure,
    Skipped,
}

impl TickOutcome {
    /// 映射到执行后的节点状态。
    pub const fn state(self) -> NodeState {
        match self {
            TickOutcome::Running => NodeState::Running,
            TickOutcome::Success => NodeState::Success,
            TickOutcome::Failure => NodeState::Failure,
            TickOutcome::Skipped => NodeState::Skipped,
        }
    }
}

impl From<Status> for TickOutcome {
    fn from(status: Status) -> Self {
        match status {
            Status::Success => TickOutcome::Success,
            Status::Failure => TickOutcome::Failure,
            Status::Running => TickOutcome::Running,
            Status::Skipped => TickOutcome::Skipped,
        }
    }
}

impl From<TickOutcome> for Status {
    fn from(outcome: TickOutcome) -> Self {
        match outcome {
            TickOutcome::Success => Status::Success,
            TickOutcome::Failure => Status::Failure,
            TickOutcome::Running => Status::Running,
            TickOutcome::Skipped => Status::Skipped,
        }
    }
}
