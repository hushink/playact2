//! 节点唯一契约 `Node`、节点分类 trait、`NodeContext` 抽象与 `NodeId`。

use crate::api::blackboard::Blackboard;
use crate::api::clock::Clock;
use crate::api::error::{BuildError, NodeError};
use crate::api::executor::Executor;
use crate::api::manifest::NodeKind;
use crate::api::observer::ObserverEvent;
use crate::api::status::{Status, TickOutcome};

/// 节点在引擎 arena 中的索引。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

impl NodeId {
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// 所有节点的唯一契约（对象安全）。
///
/// 状态机（Idle/Running/...）与 halt 传播由引擎管理，节点只实现 `tick` 与 `halt`。
pub trait Node: Send + 'static {
    /// 执行一次 tick：只能返回 `Running` / `Success` / `Failure`。
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError>;

    /// 中止正在运行的工作（仅当引擎判定节点处于 `Running` 时调用）。
    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError>;

    /// 节点分类，应与 manifest 的 `kind` 一致。
    fn kind(&self) -> NodeKind;

    /// 构建期子节点数量校验（默认按分类：叶子 0、装饰器 1、控制节点至少 1）。
    /// 需要更严格约束的控制节点应覆盖本方法。
    fn validate_children(&self, child_count: usize) -> Result<(), BuildError> {
        match self.kind() {
            NodeKind::Action | NodeKind::Condition => {
                if child_count != 0 {
                    return Err(BuildError::new(format!(
                        "leaf node must not have children, got {child_count}"
                    )));
                }
            }
            NodeKind::Decorator => {
                if child_count != 1 {
                    return Err(BuildError::new(format!(
                        "decorator node must have exactly 1 child, got {child_count}"
                    )));
                }
            }
            NodeKind::Control => {
                if child_count == 0 {
                    return Err(BuildError::new("control node must have at least 1 child"));
                }
            }
        }
        Ok(())
    }
}

/// 控制节点标记：子节点数量由具体控制节点决定。
pub trait ControlNode: Node {}

/// 装饰器节点标记：恰有一个子节点。
pub trait DecoratorNode: Node {}

/// 叶子节点标记：没有子节点。
pub trait LeafNode: Node {}

/// 动作节点标记（叶子节点）。
pub trait ActionNode: LeafNode {}

/// 条件节点标记（叶子节点）。
pub trait ConditionNode: LeafNode {}

/// 引擎提供给节点的运行期上下文（对象安全）。
///
/// 真实实现由运行时提供；测试可用 mock 实现。
pub trait NodeContext {
    /// 当前节点索引。
    fn node_id(&self) -> NodeId;

    /// 节点实例名。
    fn name(&self) -> &str;

    /// 节点完整路径（含子树层级）。
    fn full_path(&self) -> &str;

    /// 子节点数量。
    fn child_count(&self) -> usize;

    /// 触发子节点完整 tick 流程；越界返回 [`NodeError`]。
    fn tick_child(&mut self, index: usize) -> Result<TickOutcome, NodeError>;

    /// 中止并复位子节点；越界返回 [`NodeError`]。
    fn halt_child(&mut self, index: usize) -> Result<(), NodeError>;

    /// 只读访问黑板。
    fn blackboard(&self) -> &Blackboard;

    /// 可变访问黑板（直接写入不会自动发出观察者事件）。
    fn blackboard_mut(&mut self) -> &mut Blackboard;

    /// 转发事件给所有观察者。
    fn notify(&mut self, event: ObserverEvent);

    /// 注入的时钟。
    fn clock(&self) -> &dyn Clock;

    /// 注入的执行器。
    fn executor(&self) -> &dyn Executor;

    /// 当前 tick 序号（与观察者事件中的 `tick_seq` 一致；自定义/测试上下文默认返回 0）。
    fn tick_seq(&self) -> u64 {
        0
    }
}
