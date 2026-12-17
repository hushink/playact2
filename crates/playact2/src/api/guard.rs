//! 前置守卫与后置钩子：Rust 原生、类型安全的前后置条件机制。

use crate::api::error::NodeError;
use crate::api::node::NodeContext;
use crate::api::status::Status;

/// 前置守卫的判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardOutcome {
    /// 继续执行节点 tick。
    Continue,
    /// 跳过本次 tick（节点状态记为 `Skipped`）。
    Skip,
    /// 以 `Failure` 短路本次 tick。
    Failure,
}

/// 前置守卫：在每次 tick 前求值，可短路节点执行。
pub trait Guard: Send + 'static {
    fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError>;
}

/// 后置钩子：在 tick 前后与 halt 后回调（默认空实现）。
pub trait Hook: Send + 'static {
    /// tick 之前（guard 未短路时）调用。
    fn before_tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    /// 节点 tick 返回 `Ok(status)` 后调用。
    fn after_tick(&mut self, _ctx: &mut dyn NodeContext, _status: Status) -> Result<(), NodeError> {
        Ok(())
    }

    /// 运行中的节点成功 halt 后调用。
    fn after_halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }
}
