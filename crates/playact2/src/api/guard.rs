//! 前置守卫与后置钩子：Rust 原生、类型安全的前后置条件机制。

use std::time::Duration;

use crate::api::error::{Error, NodeError};
use crate::api::loader::{PostconditionKind, PreconditionKind};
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
    /// 以 `Success` 短路本次 tick。
    Success,
}

/// 守卫求值时机。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardScope {
    /// 每次 tick 都求值（包括节点处于 Running 时）；对应上游 `_while`。
    Always,
    /// 仅在节点未处于 Running 时求值（每次激活一次）；对应 `_failureIf` 等。
    ActivationOnly,
}

/// 前置守卫：在每次 tick 前求值，可短路节点执行。
pub trait Guard: Send + 'static {
    fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError>;

    /// 求值时机，默认每次 tick 都求值。
    fn scope(&self) -> GuardScope {
        GuardScope::Always
    }
}

/// 运行期追加守卫的句柄标识（由 `Tree::add_guard` 返回，用于 `Tree::remove_guard`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GuardId(pub u64);

impl GuardId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// 运行期追加钩子的句柄标识（由 `Tree::add_hook` 返回，用于 `Tree::remove_hook`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HookId(pub u64);

impl HookId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// 脚本条件编译器：把 NodeDef 保留属性（`_failureIf` 等）编译为 Guard / Hook。
///
/// 核心库不依赖脚本引擎；由调用方通过 `Factory::set_condition_compiler` 注入实现
/// （例如 `playact2_script::ScriptConditionCompiler`）。
pub trait ConditionCompiler: Send + Sync {
    fn compile_precondition(
        &self,
        kind: PreconditionKind,
        script: &str,
    ) -> Result<Box<dyn Guard>, Error>;

    fn compile_postcondition(
        &self,
        kind: PostconditionKind,
        script: &str,
    ) -> Result<Box<dyn Hook>, Error>;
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

    /// 节点 tick 后回调，可覆盖本次状态（默认调用 [`Hook::after_tick`] 且不覆盖）。
    fn after_tick_override(
        &mut self,
        ctx: &mut dyn NodeContext,
        status: Status,
    ) -> Result<Option<Status>, NodeError> {
        self.after_tick(ctx, status)?;
        Ok(None)
    }

    /// 带本次节点 tick 耗时的后置回调；默认转发到 [`Hook::after_tick_override`]。
    fn after_tick_with_duration(
        &mut self,
        ctx: &mut dyn NodeContext,
        status: Status,
        _duration: Duration,
    ) -> Result<Option<Status>, NodeError> {
        self.after_tick_override(ctx, status)
    }

    /// 运行中的节点成功 halt 后调用。
    fn after_halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }
}
