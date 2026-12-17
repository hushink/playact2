//! 叶子动作节点：AlwaysSuccess、AlwaysFailure、Sleep。

use std::time::{Duration, Instant};

use crate::api::{Node, NodeContext, NodeError, NodeKind, Status};

#[derive(Debug, Default)]
pub struct AlwaysSuccess;

impl AlwaysSuccess {
    pub fn new() -> Self {
        Self
    }
}

impl Node for AlwaysSuccess {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[derive(Debug, Default)]
pub struct AlwaysFailure;

impl AlwaysFailure {
    pub fn new() -> Self {
        Self
    }
}

impl Node for AlwaysFailure {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Failure)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[derive(Debug)]
pub struct Sleep {
    msec: u64,
    started_at: Option<Instant>,
}

impl Sleep {
    pub fn new(msec: u64) -> Self {
        Self {
            msec,
            started_at: None,
        }
    }
}

impl Node for Sleep {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if self.msec == 0 {
            return Ok(Status::Success);
        }
        let now = ctx.clock().now();
        match self.started_at {
            None => {
                self.started_at = Some(now);
                Ok(Status::Running)
            }
            Some(start) => {
                if now.duration_since(start) >= Duration::from_millis(self.msec) {
                    self.started_at = None;
                    Ok(Status::Success)
                } else {
                    Ok(Status::Running)
                }
            }
        }
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.started_at = None;
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}
