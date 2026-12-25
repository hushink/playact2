//! Queue-consuming nodes: `PopFromQueue<T>`, `QueueSize<T>`, `ConsumeQueue<T>`.
//!
//! Like the upstream template nodes, these are not added to `register_builtins` by default; register them
//! on demand under a custom name with `Factory::register_ports_as::<T>("CustomName")`.

use crate::api::{
    Error, FromPortValues, Input, Key, Node, NodeContext, NodeError, NodeKind, NodeManifest,
    NodeManifestInfo, Output, PortDirection, PortError, PortManifest, PortValueDef, Status,
    TickOutcome, port_value, resolve_port_pointer, validate_ports,
};
use crate::builtin::SharedQueue;

fn required_pointer_key(ports: &[PortValueDef], port_name: &str) -> Result<String, Error> {
    let raw = port_value(ports, port_name).ok_or_else(|| {
        Error::from(PortError::MissingRequired {
            port: port_name.to_string(),
        })
    })?;
    resolve_port_pointer(raw, port_name)
        .map(|key| key.to_string())
        .ok_or_else(|| {
            Error::from(PortError::LiteralNotAllowed {
                port: port_name.to_string(),
            })
        })
}

fn lock_error() -> NodeError {
    NodeError::new("queue mutex poisoned")
}

/// Pops the front element from a shared queue into `popped_item`; returns `Failure` if the queue is missing or empty.
pub struct PopFromQueue<T: Clone + Send + Sync + 'static> {
    queue: Input<SharedQueue<T>>,
    popped_item: Output<T>,
}

impl<T: Clone + Send + Sync + 'static> PopFromQueue<T> {
    pub fn new(queue_key: impl Into<String>, output_key: impl Into<String>) -> Self {
        Self {
            queue: Input::new(Key::new(queue_key.into()))
                .optional()
                .with_logical_name("queue"),
            popped_item: Output::new(Key::new(output_key.into())).with_logical_name("popped_item"),
        }
    }
}

impl<T: Clone + Send + Sync + 'static> Node for PopFromQueue<T> {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let Some(queue) = self.queue.get_optional(ctx)? else {
            return Ok(Status::Failure);
        };
        let item = {
            let mut guard = queue.lock().map_err(|_| lock_error())?;
            guard.pop_front()
        };
        let Some(item) = item else {
            return Ok(Status::Failure);
        };
        if let Err(err) = self.popped_item.set(ctx, item.clone()) {
            if let Ok(mut guard) = queue.lock() {
                guard.push_front(item);
            }
            return Err(err.into());
        }
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

impl<T: Clone + Send + Sync + 'static> NodeManifest for PopFromQueue<T> {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "PopFromQueue",
        NodeKind::Action,
        &[
            PortManifest::new::<SharedQueue<T>>("queue", PortDirection::Input)
                .description("Blackboard pointer to a SharedQueue<T>"),
            PortManifest::new::<T>("popped_item", PortDirection::Output)
                .description("Item popped from the front of the queue"),
        ],
    )
    .description("Pops the front item from a shared queue into popped_item");
}

impl<T: Clone + Send + Sync + 'static> FromPortValues for PopFromQueue<T> {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let queue_key = required_pointer_key(ports, "queue")?;
        let output_key = required_pointer_key(ports, "popped_item")?;
        Ok(Self {
            queue: Input::new(Key::new(queue_key))
                .optional()
                .with_logical_name("queue"),
            popped_item: Output::new(Key::new(output_key)).with_logical_name("popped_item"),
        })
    }
}

/// Reads the shared queue length into `size` (`i32`); returns `Failure` if the queue is missing or empty.
pub struct QueueSize<T: Clone + Send + Sync + 'static> {
    queue: Input<SharedQueue<T>>,
    size: Output<i32>,
}

impl<T: Clone + Send + Sync + 'static> QueueSize<T> {
    pub fn new(queue_key: impl Into<String>, size_key: impl Into<String>) -> Self {
        Self {
            queue: Input::new(Key::new(queue_key.into()))
                .optional()
                .with_logical_name("queue"),
            size: Output::new(Key::new(size_key.into())).with_logical_name("size"),
        }
    }
}

impl<T: Clone + Send + Sync + 'static> Node for QueueSize<T> {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let Some(queue) = self.queue.get_optional(ctx)? else {
            return Ok(Status::Failure);
        };
        let len = {
            let guard = queue.lock().map_err(|_| lock_error())?;
            guard.len()
        };
        if len == 0 {
            return Ok(Status::Failure);
        }
        let size = i32::try_from(len).map_err(|_| NodeError::new("queue size exceeds i32::MAX"))?;
        self.size.set(ctx, size)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

impl<T: Clone + Send + Sync + 'static> NodeManifest for QueueSize<T> {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "QueueSize",
        NodeKind::Action,
        &[
            PortManifest::new::<SharedQueue<T>>("queue", PortDirection::Input)
                .description("Blackboard pointer to a SharedQueue<T>"),
            PortManifest::convertible::<i32>("size", PortDirection::Output)
                .description("Current number of items in the queue"),
        ],
    )
    .description("Writes the current queue size into size");
}

impl<T: Clone + Send + Sync + 'static> FromPortValues for QueueSize<T> {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let queue_key = required_pointer_key(ports, "queue")?;
        let size_key = required_pointer_key(ports, "size")?;
        Ok(Self {
            queue: Input::new(Key::new(queue_key))
                .optional()
                .with_logical_name("queue"),
            size: Output::new(Key::new(size_key)).with_logical_name("size"),
        })
    }
}

/// Repeatedly pops elements from a shared queue and ticks the child (pausing while the child is `Running`) until the queue is exhausted;
/// returns `Success` when the queue is empty or missing (or the child's last result).
pub struct ConsumeQueue<T: Clone + Send + Sync + 'static> {
    queue: Input<SharedQueue<T>>,
    popped_item: Output<T>,
    running_child: bool,
}

impl<T: Clone + Send + Sync + 'static> ConsumeQueue<T> {
    pub fn new(queue_key: impl Into<String>, output_key: impl Into<String>) -> Self {
        Self {
            queue: Input::new(Key::new(queue_key.into()))
                .optional()
                .with_logical_name("queue"),
            popped_item: Output::new(Key::new(output_key.into())).with_logical_name("popped_item"),
            running_child: false,
        }
    }
}

impl<T: Clone + Send + Sync + 'static> Node for ConsumeQueue<T> {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let mut status_to_return = Status::Success;

        if self.running_child {
            let outcome = ctx.tick_child(0)?;
            self.running_child = outcome == TickOutcome::Running;
            if self.running_child {
                return Ok(Status::Running);
            }
            ctx.halt_child(0)?;
            if outcome == TickOutcome::Failure {
                return Ok(Status::Failure);
            }
            status_to_return = Status::from(outcome);
        }

        let Some(queue) = self.queue.get_optional(ctx)? else {
            return Ok(status_to_return);
        };

        loop {
            let item = {
                let mut guard = queue.lock().map_err(|_| lock_error())?;
                guard.pop_front()
            };
            let Some(item) = item else {
                break;
            };
            if let Err(err) = self.popped_item.set(ctx, item.clone()) {
                if let Ok(mut guard) = queue.lock() {
                    guard.push_front(item);
                }
                return Err(err.into());
            }
            let outcome = ctx.tick_child(0)?;
            self.running_child = outcome == TickOutcome::Running;
            if self.running_child {
                return Ok(Status::Running);
            }
            ctx.halt_child(0)?;
            if outcome == TickOutcome::Failure {
                return Ok(Status::Failure);
            }
            status_to_return = Status::from(outcome);
        }

        Ok(status_to_return)
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.running_child = false;
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

impl<T: Clone + Send + Sync + 'static> NodeManifest for ConsumeQueue<T> {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "ConsumeQueue",
        NodeKind::Decorator,
        &[
            PortManifest::new::<SharedQueue<T>>("queue", PortDirection::Input)
                .description("Blackboard pointer to a SharedQueue<T>"),
            PortManifest::new::<T>("popped_item", PortDirection::Output)
                .description("Item popped from the front of the queue"),
        ],
    )
    .description("Consumes a shared queue by ticking the child for each item");
}

impl<T: Clone + Send + Sync + 'static> FromPortValues for ConsumeQueue<T> {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let queue_key = required_pointer_key(ports, "queue")?;
        let output_key = required_pointer_key(ports, "popped_item")?;
        Ok(Self {
            queue: Input::new(Key::new(queue_key))
                .optional()
                .with_logical_name("queue"),
            popped_item: Output::new(Key::new(output_key)).with_logical_name("popped_item"),
            running_child: false,
        })
    }
}
