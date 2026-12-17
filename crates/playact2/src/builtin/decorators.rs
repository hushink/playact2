//! 装饰器节点：Inverter、ForceSuccess、ForceFailure、Repeat、RetryUntilSuccessful、SubTree
//! （语义对照 BehaviorTree.CPP 4.11.2）。

use std::time::{Duration, Instant};

use crate::api::{
    Error, Node, NodeContext, NodeError, NodeKind, NodeManifestInfo, PortValueDef, Status,
    TickOutcome, validate_ports,
};
use crate::builtin::required_key_port;

#[derive(Debug, Default)]
pub struct Inverter;

impl Inverter {
    pub fn new() -> Self {
        Self
    }
}

impl Node for Inverter {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        match ctx.tick_child(0)? {
            TickOutcome::Success => {
                ctx.halt_child(0)?;
                Ok(Status::Failure)
            }
            TickOutcome::Failure => {
                ctx.halt_child(0)?;
                Ok(Status::Success)
            }
            TickOutcome::Running => Ok(Status::Running),
            TickOutcome::Skipped => Ok(Status::Skipped),
        }
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

#[derive(Debug, Default)]
pub struct ForceSuccess;

impl ForceSuccess {
    pub fn new() -> Self {
        Self
    }
}

impl Node for ForceSuccess {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        match ctx.tick_child(0)? {
            TickOutcome::Success | TickOutcome::Failure => {
                ctx.halt_child(0)?;
                Ok(Status::Success)
            }
            TickOutcome::Running => Ok(Status::Running),
            TickOutcome::Skipped => Ok(Status::Skipped),
        }
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

#[derive(Debug, Default)]
pub struct ForceFailure;

impl ForceFailure {
    pub fn new() -> Self {
        Self
    }
}

impl Node for ForceFailure {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        match ctx.tick_child(0)? {
            TickOutcome::Success | TickOutcome::Failure => {
                ctx.halt_child(0)?;
                Ok(Status::Failure)
            }
            TickOutcome::Running => Ok(Status::Running),
            TickOutcome::Skipped => Ok(Status::Skipped),
        }
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

#[derive(Debug)]
pub struct Repeat {
    num_cycles: i32,
    repeat_count: i32,
}

impl Repeat {
    /// `num_cycles` 为 -1 表示无限循环（需配合异步/可中断子节点使用）。
    pub fn new(num_cycles: i32) -> Self {
        Self {
            num_cycles,
            repeat_count: 0,
        }
    }
}

impl Node for Repeat {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        loop {
            let do_loop = self.repeat_count < self.num_cycles || self.num_cycles == -1;
            if !do_loop {
                break;
            }
            match ctx.tick_child(0)? {
                TickOutcome::Success => {
                    self.repeat_count += 1;
                    ctx.halt_child(0)?;
                }
                TickOutcome::Failure => {
                    self.repeat_count = 0;
                    ctx.halt_child(0)?;
                    return Ok(Status::Failure);
                }
                TickOutcome::Running => return Ok(Status::Running),
                TickOutcome::Skipped => {
                    ctx.halt_child(0)?;
                    return Ok(Status::Skipped);
                }
            }
        }
        self.repeat_count = 0;
        Ok(Status::Success)
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.repeat_count = 0;
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

#[derive(Debug)]
pub struct RetryUntilSuccessful {
    max_attempts: i32,
    try_count: i32,
}

impl RetryUntilSuccessful {
    /// `num_attempts` 为 -1 表示无限重试（需配合异步/可中断子节点使用）。
    pub fn new(num_attempts: i32) -> Self {
        Self {
            max_attempts: num_attempts,
            try_count: 0,
        }
    }
}

impl Node for RetryUntilSuccessful {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        loop {
            let do_loop = self.try_count < self.max_attempts || self.max_attempts == -1;
            if !do_loop {
                break;
            }
            match ctx.tick_child(0)? {
                TickOutcome::Success => {
                    self.try_count = 0;
                    ctx.halt_child(0)?;
                    return Ok(Status::Success);
                }
                TickOutcome::Failure => {
                    self.try_count += 1;
                    ctx.halt_child(0)?;
                }
                TickOutcome::Running => return Ok(Status::Running),
                TickOutcome::Skipped => {
                    ctx.halt_child(0)?;
                    return Ok(Status::Skipped);
                }
            }
        }
        self.try_count = 0;
        Ok(Status::Failure)
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.try_count = 0;
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

#[derive(Debug)]
pub struct SubTree {
    subtree_id: String,
}

impl SubTree {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            subtree_id: id.into(),
        }
    }

    pub fn subtree_id(&self) -> &str {
        &self.subtree_id
    }
}

impl Node for SubTree {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        match ctx.tick_child(0)? {
            TickOutcome::Success => {
                ctx.halt_child(0)?;
                Ok(Status::Success)
            }
            TickOutcome::Failure => {
                ctx.halt_child(0)?;
                Ok(Status::Failure)
            }
            TickOutcome::Running => Ok(Status::Running),
            TickOutcome::Skipped => Ok(Status::Skipped),
        }
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

/// 只执行一次子节点；完成后默认跳过，或按配置重复返回首次完成的状态。
#[derive(Debug)]
pub struct RunOnce {
    then_skip: bool,
    already_ticked: bool,
    returned_status: Option<Status>,
}

impl Default for RunOnce {
    fn default() -> Self {
        Self::new(true)
    }
}

impl RunOnce {
    pub fn new(then_skip: bool) -> Self {
        Self {
            then_skip,
            already_ticked: false,
            returned_status: None,
        }
    }
}

impl Node for RunOnce {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if self.already_ticked {
            return Ok(if self.then_skip {
                Status::Skipped
            } else {
                self.returned_status.unwrap_or(Status::Skipped)
            });
        }
        match ctx.tick_child(0)? {
            TickOutcome::Running => Ok(Status::Running),
            TickOutcome::Success => {
                self.already_ticked = true;
                self.returned_status = Some(Status::Success);
                ctx.halt_child(0)?;
                Ok(Status::Success)
            }
            TickOutcome::Failure => {
                self.already_ticked = true;
                self.returned_status = Some(Status::Failure);
                ctx.halt_child(0)?;
                Ok(Status::Failure)
            }
            TickOutcome::Skipped => Ok(Status::Skipped),
        }
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

/// 持续 tick 子节点：子节点 Success 时复位并返回 Running，Failure 时返回 Failure。
#[derive(Debug, Default)]
pub struct KeepRunningUntilFailure;

impl KeepRunningUntilFailure {
    pub fn new() -> Self {
        Self
    }
}

impl Node for KeepRunningUntilFailure {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        match ctx.tick_child(0)? {
            TickOutcome::Failure => {
                ctx.halt_child(0)?;
                Ok(Status::Failure)
            }
            TickOutcome::Success => {
                ctx.halt_child(0)?;
                Ok(Status::Running)
            }
            TickOutcome::Running => Ok(Status::Running),
            TickOutcome::Skipped => Ok(Status::Skipped),
        }
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

/// 超时装饰器：基于注入的 `Clock` 在 tick 边界检查超时并 halt 子节点（同步模型中不能抢占正在执行的 tick）。
#[derive(Debug)]
pub struct Timeout {
    msec: u64,
    started_at: Option<Instant>,
}

impl Timeout {
    pub fn new(msec: u64) -> Self {
        Self {
            msec,
            started_at: None,
        }
    }
}

impl Node for Timeout {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let now = ctx.clock().now();
        let start = *self.started_at.get_or_insert(now);
        if self.msec > 0 && now.duration_since(start) >= Duration::from_millis(self.msec) {
            self.started_at = None;
            ctx.halt_child(0)?;
            return Ok(Status::Failure);
        }
        match ctx.tick_child(0)? {
            TickOutcome::Running => {
                let now = ctx.clock().now();
                if self.msec > 0 && now.duration_since(start) >= Duration::from_millis(self.msec) {
                    self.started_at = None;
                    ctx.halt_child(0)?;
                    Ok(Status::Failure)
                } else {
                    Ok(Status::Running)
                }
            }
            TickOutcome::Success => {
                self.started_at = None;
                ctx.halt_child(0)?;
                Ok(Status::Success)
            }
            TickOutcome::Failure => {
                self.started_at = None;
                ctx.halt_child(0)?;
                Ok(Status::Failure)
            }
            TickOutcome::Skipped => {
                self.started_at = None;
                Ok(Status::Skipped)
            }
        }
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.started_at = None;
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

/// 延迟装饰器：等待 `msec` 后才首次 tick 子节点（基于注入的 `Clock`）。
#[derive(Debug)]
pub struct Delay {
    msec: u64,
    started_at: Option<Instant>,
}

impl Delay {
    pub fn new(msec: u64) -> Self {
        Self {
            msec,
            started_at: None,
        }
    }
}

impl Node for Delay {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let now = ctx.clock().now();
        let start = *self.started_at.get_or_insert(now);
        if self.msec > 0 && now.duration_since(start) < Duration::from_millis(self.msec) {
            return Ok(Status::Running);
        }
        match ctx.tick_child(0)? {
            TickOutcome::Running => Ok(Status::Running),
            TickOutcome::Success => {
                self.started_at = None;
                ctx.halt_child(0)?;
                Ok(Status::Success)
            }
            TickOutcome::Failure => {
                self.started_at = None;
                ctx.halt_child(0)?;
                Ok(Status::Failure)
            }
            TickOutcome::Skipped => {
                self.started_at = None;
                Ok(Status::Skipped)
            }
        }
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.started_at = None;
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

#[derive(Debug)]
struct EntryUpdatedDecorator {
    entry_key: String,
    sequence_id: u64,
    still_executing_child: bool,
    if_not_updated: Status,
}

impl EntryUpdatedDecorator {
    fn new(entry_key: String, if_not_updated: Status) -> Self {
        Self {
            entry_key,
            sequence_id: 0,
            still_executing_child: false,
            if_not_updated,
        }
    }

    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if self.still_executing_child {
            let outcome = ctx.tick_child(0)?;
            self.still_executing_child = outcome == TickOutcome::Running;
            return Ok(Status::from(outcome));
        }

        let Some(current_id) = ctx.blackboard().sequence_id(&self.entry_key) else {
            return Ok(self.if_not_updated);
        };
        let previous_id = self.sequence_id;
        self.sequence_id = current_id;
        if previous_id == current_id {
            return Ok(self.if_not_updated);
        }

        let outcome = ctx.tick_child(0)?;
        self.still_executing_child = outcome == TickOutcome::Running;
        Ok(Status::from(outcome))
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.still_executing_child = false;
        ctx.halt_child(0)
    }
}

macro_rules! entry_updated_decorator {
    ($name:ident, $status:expr) => {
        #[derive(Debug)]
        pub struct $name {
            inner: EntryUpdatedDecorator,
        }

        impl $name {
            pub fn new(entry: impl Into<String>) -> Self {
                Self {
                    inner: EntryUpdatedDecorator::new(entry.into(), $status),
                }
            }

            pub(crate) fn from_ports(
                ports: &[PortValueDef],
                manifest: NodeManifestInfo,
            ) -> Result<Self, Error> {
                validate_ports(manifest, ports)?;
                Ok(Self::new(required_key_port(ports, "entry")?))
            }
        }

        impl Node for $name {
            fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
                self.inner.tick(ctx)
            }

            fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
                self.inner.halt(ctx)
            }

            fn kind(&self) -> NodeKind {
                NodeKind::Decorator
            }
        }
    };
}

entry_updated_decorator!(SkipUnlessUpdated, Status::Skipped);
entry_updated_decorator!(WaitValueUpdate, Status::Running);
