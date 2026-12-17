//! 控制流节点：Sequence、Fallback、ReactiveSequence、ReactiveFallback、Parallel、
//! IfThenElse、WhileDoElse（语义对照 BehaviorTree.CPP 4.11.2）。

use std::collections::HashSet;

use crate::api::{BuildError, Node, NodeContext, NodeError, NodeKind, Status, TickOutcome};
use crate::builtin::{children_constraint, reset_children};

#[derive(Debug, Default)]
pub struct Sequence {
    current_child_idx: usize,
    skipped_count: usize,
}

impl Sequence {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Node for Sequence {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        while self.current_child_idx < children_count {
            match ctx.tick_child(self.current_child_idx)? {
                TickOutcome::Running => return Ok(Status::Running),
                TickOutcome::Failure => {
                    reset_children(ctx)?;
                    self.current_child_idx = 0;
                    self.skipped_count = 0;
                    return Ok(Status::Failure);
                }
                TickOutcome::Success => self.current_child_idx += 1,
                TickOutcome::Skipped => {
                    self.current_child_idx += 1;
                    self.skipped_count += 1;
                }
            }
        }
        let all_skipped = self.skipped_count == children_count;
        if self.current_child_idx == children_count {
            reset_children(ctx)?;
            self.current_child_idx = 0;
            self.skipped_count = 0;
        }
        Ok(if all_skipped {
            Status::Skipped
        } else {
            Status::Success
        })
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.current_child_idx = 0;
        self.skipped_count = 0;
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }
}

#[derive(Debug, Default)]
pub struct Fallback {
    current_child_idx: usize,
    skipped_count: usize,
}

impl Fallback {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Node for Fallback {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        while self.current_child_idx < children_count {
            match ctx.tick_child(self.current_child_idx)? {
                TickOutcome::Running => return Ok(Status::Running),
                TickOutcome::Success => {
                    reset_children(ctx)?;
                    self.current_child_idx = 0;
                    self.skipped_count = 0;
                    return Ok(Status::Success);
                }
                TickOutcome::Failure => self.current_child_idx += 1,
                TickOutcome::Skipped => {
                    self.current_child_idx += 1;
                    self.skipped_count += 1;
                }
            }
        }
        let all_skipped = self.skipped_count == children_count;
        if self.current_child_idx == children_count {
            reset_children(ctx)?;
            self.current_child_idx = 0;
            self.skipped_count = 0;
        }
        Ok(if all_skipped {
            Status::Skipped
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.current_child_idx = 0;
        self.skipped_count = 0;
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }
}

#[derive(Debug, Default)]
pub struct ReactiveSequence;

impl ReactiveSequence {
    pub fn new() -> Self {
        Self
    }
}

impl Node for ReactiveSequence {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        let mut all_skipped = true;
        for index in 0..children_count {
            let outcome = ctx.tick_child(index)?;
            all_skipped &= outcome == TickOutcome::Skipped;
            match outcome {
                TickOutcome::Running => {
                    for other in 0..children_count {
                        if other != index {
                            ctx.halt_child(other)?;
                        }
                    }
                    return Ok(Status::Running);
                }
                TickOutcome::Failure => {
                    reset_children(ctx)?;
                    return Ok(Status::Failure);
                }
                TickOutcome::Success => {}
                TickOutcome::Skipped => ctx.halt_child(index)?,
            }
        }
        reset_children(ctx)?;
        Ok(if all_skipped {
            Status::Skipped
        } else {
            Status::Success
        })
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }
}

#[derive(Debug, Default)]
pub struct ReactiveFallback;

impl ReactiveFallback {
    pub fn new() -> Self {
        Self
    }
}

impl Node for ReactiveFallback {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        let mut all_skipped = true;
        for index in 0..children_count {
            let outcome = ctx.tick_child(index)?;
            all_skipped &= outcome == TickOutcome::Skipped;
            match outcome {
                TickOutcome::Running => {
                    for other in 0..children_count {
                        if other != index {
                            ctx.halt_child(other)?;
                        }
                    }
                    return Ok(Status::Running);
                }
                TickOutcome::Success => {
                    reset_children(ctx)?;
                    return Ok(Status::Success);
                }
                TickOutcome::Failure => {}
                TickOutcome::Skipped => ctx.halt_child(index)?,
            }
        }
        reset_children(ctx)?;
        Ok(if all_skipped {
            Status::Skipped
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }
}

#[derive(Debug)]
pub struct Parallel {
    success_threshold: i32,
    failure_threshold: i32,
    completed: HashSet<usize>,
    success_count: usize,
    failure_count: usize,
}

impl Default for Parallel {
    fn default() -> Self {
        Self::new(-1, 1)
    }
}

impl Parallel {
    /// `success_count` 与 `failure_count` 采用上游 Python 风格负索引语义（-1 等价于子节点数）。
    pub fn new(success_count: i32, failure_count: i32) -> Self {
        Self {
            success_threshold: success_count,
            failure_threshold: failure_count,
            completed: HashSet::new(),
            success_count: 0,
            failure_count: 0,
        }
    }

    fn success_threshold(&self, children_count: usize) -> usize {
        if self.success_threshold < 0 {
            (children_count as i32 + self.success_threshold + 1).max(0) as usize
        } else {
            self.success_threshold as usize
        }
    }

    fn failure_threshold(&self, children_count: usize) -> usize {
        if self.failure_threshold < 0 {
            (children_count as i32 + self.failure_threshold + 1).max(0) as usize
        } else {
            self.failure_threshold as usize
        }
    }

    fn clear(&mut self) {
        self.completed.clear();
        self.success_count = 0;
        self.failure_count = 0;
    }
}

impl Node for Parallel {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        let required_success = self.success_threshold(children_count);
        let required_failure = self.failure_threshold(children_count);
        if children_count < required_success {
            return Err(NodeError::new(
                "Number of children is less than threshold. Can never succeed.",
            ));
        }
        if children_count < required_failure {
            return Err(NodeError::new(
                "Number of children is less than threshold. Can never fail.",
            ));
        }

        let mut skipped_count = 0usize;
        for index in 0..children_count {
            if !self.completed.contains(&index) {
                match ctx.tick_child(index)? {
                    TickOutcome::Skipped => skipped_count += 1,
                    TickOutcome::Success => {
                        self.completed.insert(index);
                        self.success_count += 1;
                    }
                    TickOutcome::Failure => {
                        self.completed.insert(index);
                        self.failure_count += 1;
                    }
                    TickOutcome::Running => {}
                }
            }

            if self.success_count >= required_success
                || (self.success_threshold < 0
                    && self.success_count + skipped_count >= required_success)
            {
                self.clear();
                reset_children(ctx)?;
                return Ok(Status::Success);
            }

            if (children_count - self.failure_count) < required_success
                || self.failure_count == required_failure
            {
                self.clear();
                reset_children(ctx)?;
                return Ok(Status::Failure);
            }
        }

        Ok(if skipped_count == children_count {
            Status::Skipped
        } else {
            Status::Running
        })
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.clear();
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }
}

#[derive(Debug, Default)]
pub struct IfThenElse {
    child_idx: usize,
}

impl IfThenElse {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Node for IfThenElse {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();

        if self.child_idx == 0 {
            match ctx.tick_child(0)? {
                TickOutcome::Running => return Ok(Status::Running),
                TickOutcome::Skipped => {
                    reset_children(ctx)?;
                    return Ok(Status::Skipped);
                }
                TickOutcome::Success => self.child_idx = 1,
                TickOutcome::Failure => {
                    if children_count == 3 {
                        self.child_idx = 2;
                    } else {
                        reset_children(ctx)?;
                        return Ok(Status::Failure);
                    }
                }
            }
        }

        if self.child_idx > 0 {
            let outcome = ctx.tick_child(self.child_idx)?;
            if outcome == TickOutcome::Running {
                return Ok(Status::Running);
            }
            reset_children(ctx)?;
            self.child_idx = 0;
            return Ok(Status::from(outcome));
        }

        Err(NodeError::new(
            "IfThenElse: unexpected internal state (child_idx = 0 after dispatch)",
        ))
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.child_idx = 0;
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }

    fn validate_children(&self, child_count: usize) -> Result<(), BuildError> {
        children_constraint("IfThenElse", child_count, &[2, 3])
    }
}

#[derive(Debug, Default)]
pub struct WhileDoElse;

impl WhileDoElse {
    pub fn new() -> Self {
        Self
    }
}

impl Node for WhileDoElse {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        let condition = ctx.tick_child(0)?;
        match condition {
            TickOutcome::Running => return Ok(Status::Running),
            TickOutcome::Skipped => {
                reset_children(ctx)?;
                return Ok(Status::Skipped);
            }
            _ => {}
        }

        let status = match condition {
            TickOutcome::Success => {
                if children_count == 3 {
                    ctx.halt_child(2)?;
                }
                ctx.tick_child(1)?
            }
            TickOutcome::Failure => {
                if children_count == 3 {
                    ctx.halt_child(1)?;
                    ctx.tick_child(2)?
                } else {
                    TickOutcome::Failure
                }
            }
            TickOutcome::Running | TickOutcome::Skipped => unreachable!(),
        };

        if status == TickOutcome::Running {
            return Ok(Status::Running);
        }
        reset_children(ctx)?;
        Ok(Status::from(status))
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }

    fn validate_children(&self, child_count: usize) -> Result<(), BuildError> {
        children_constraint("WhileDoElse", child_count, &[2, 3])
    }
}

/// 前 N-1 个子节点按 Sequence 执行，任一失败时停止并执行最后一个 catch 子节点；
/// 无论 catch 结果如何，整体返回 Failure。
#[derive(Debug, Default)]
pub struct TryCatch {
    catch_on_halt: bool,
    current_child_idx: usize,
    skipped_count: usize,
    in_catch: bool,
}

impl TryCatch {
    pub fn new(catch_on_halt: bool) -> Self {
        Self {
            catch_on_halt,
            current_child_idx: 0,
            skipped_count: 0,
            in_catch: false,
        }
    }
}

impl Node for TryCatch {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let children_count = ctx.child_count();
        let try_count = children_count - 1;

        if self.in_catch {
            let catch_child = ctx.tick_child(children_count - 1)?;
            if catch_child == TickOutcome::Running {
                return Ok(Status::Running);
            }
            reset_children(ctx)?;
            self.current_child_idx = 0;
            self.skipped_count = 0;
            self.in_catch = false;
            return Ok(Status::Failure);
        }

        while self.current_child_idx < try_count {
            match ctx.tick_child(self.current_child_idx)? {
                TickOutcome::Running => return Ok(Status::Running),
                TickOutcome::Failure => {
                    reset_children(ctx)?;
                    self.current_child_idx = 0;
                    self.skipped_count = 0;
                    self.in_catch = true;
                    let catch_child = ctx.tick_child(children_count - 1)?;
                    if catch_child == TickOutcome::Running {
                        return Ok(Status::Running);
                    }
                    reset_children(ctx)?;
                    self.current_child_idx = 0;
                    self.skipped_count = 0;
                    self.in_catch = false;
                    return Ok(Status::Failure);
                }
                TickOutcome::Success => self.current_child_idx += 1,
                TickOutcome::Skipped => {
                    self.current_child_idx += 1;
                    self.skipped_count += 1;
                }
            }
        }

        let all_skipped = self.skipped_count == try_count;
        reset_children(ctx)?;
        self.current_child_idx = 0;
        self.skipped_count = 0;
        Ok(if all_skipped {
            Status::Skipped
        } else {
            Status::Success
        })
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        let children_count = ctx.child_count();
        if self.catch_on_halt && !self.in_catch && children_count >= 2 {
            let try_count = children_count - 1;
            for index in 0..try_count {
                ctx.halt_child(index)?;
            }
            let catch_status = ctx.tick_child(children_count - 1)?;
            if catch_status == TickOutcome::Running {
                ctx.halt_child(children_count - 1)?;
            }
        }
        self.current_child_idx = 0;
        self.skipped_count = 0;
        self.in_catch = false;
        reset_children(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }

    fn validate_children(&self, child_count: usize) -> Result<(), BuildError> {
        if child_count >= 2 {
            Ok(())
        } else {
            Err(BuildError::new(format!(
                "TryCatch node must have at least 2 children, got {child_count}"
            )))
        }
    }
}
