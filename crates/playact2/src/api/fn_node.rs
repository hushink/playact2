//! Closure-backed nodes (`FnNode`) for ergonomic inline node creation.

use std::fmt;

use crate::api::error::NodeError;
use crate::api::manifest::NodeKind;
use crate::api::node::{Node, NodeContext};
use crate::api::status::Status;

type HaltFn = Box<dyn FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send>;

/// Generic closure-backed node.
///
/// The tick closure may capture mutable per-node state (`FnMut`) without `Arc`/`Mutex`. For
/// `Decorator` nodes the closure is responsible for ticking the child (`ctx.tick_child(0)`); halt
/// still delegates to the child by default (and to all children for `Control`). An optional custom
/// halt closure runs after the default child halting.
pub struct FnNode<F> {
    kind: NodeKind,
    tick: F,
    halt: Option<HaltFn>,
}

impl<F> FnNode<F>
where
    F: FnMut(&mut dyn NodeContext) -> Result<Status, NodeError> + Send + 'static,
{
    /// Wraps a tick closure with the given node kind.
    pub fn new(kind: NodeKind, tick: F) -> Self {
        Self {
            kind,
            tick,
            halt: None,
        }
    }

    /// Wraps an Action leaf node closure.
    pub fn action(tick: F) -> Self {
        Self::new(NodeKind::Action, tick)
    }

    /// Wraps a Condition leaf node closure.
    pub fn condition(tick: F) -> Self {
        Self::new(NodeKind::Condition, tick)
    }

    /// Attaches a custom halt closure (runs after default child halting for decorator/control kinds).
    pub fn with_halt<H>(mut self, halt: H) -> Self
    where
        H: FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send + 'static,
    {
        self.halt = Some(Box::new(halt));
        self
    }
}

impl<F> Node for FnNode<F>
where
    F: FnMut(&mut dyn NodeContext) -> Result<Status, NodeError> + Send + 'static,
{
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        (self.tick)(ctx)
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        let default_result = match self.kind {
            NodeKind::Decorator => ctx.halt_child(0),
            NodeKind::Control => {
                let mut first_error = None;
                for index in 0..ctx.child_count() {
                    if let Err(err) = ctx.halt_child(index)
                        && first_error.is_none()
                    {
                        first_error = Some(err);
                    }
                }
                match first_error {
                    Some(err) => Err(err),
                    None => Ok(()),
                }
            }
            NodeKind::Action | NodeKind::Condition => Ok(()),
        };
        let custom_result = match &mut self.halt {
            Some(halt) => halt(ctx),
            None => Ok(()),
        };
        default_result.and(custom_result)
    }

    fn kind(&self) -> NodeKind {
        self.kind
    }
}

impl<F> fmt::Debug for FnNode<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FnNode")
            .field("kind", &self.kind)
            .field("has_halt", &self.halt.is_some())
            .finish()
    }
}
