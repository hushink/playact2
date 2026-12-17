//! 装饰器节点：Inverter、ForceSuccess、ForceFailure、Repeat、RetryUntilSuccessful、SubTree
//! （语义对照 BehaviorTree.CPP 4.11.2）。

use crate::api::{Node, NodeContext, NodeError, NodeKind, Status, TickOutcome};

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
