//! Decorator nodes: Inverter, ForceSuccess, ForceFailure, Repeat, RetryUntilSuccessful, SubTree
//! (semantics aligned with BehaviorTree.CPP 4.11.2).

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::api::{
    Error, FromPortValues, Input, Key, Node, NodeContext, NodeError, NodeKind, NodeManifest,
    NodeManifestInfo, Output, PortDirection, PortError, PortManifest, PortValue, PortValueDef,
    Status, TickOutcome, port_value, resolve_port_pointer, validate_ports,
};
use crate::builtin::{SharedQueue, required_key_port};

/// Decorator that swaps the child's `Success` and `Failure` results.
#[derive(Debug, Default)]
pub struct Inverter;

impl Inverter {
    pub fn new() -> Self {
        Self
    }
}

impl Node for Inverter {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let outcome = match ctx.tick_child(0) {
            Ok(outcome) => outcome,
            Err(err) => {
                let _ = ctx.halt_child(0);
                return Err(err);
            }
        };
        match outcome {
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

/// Decorator that maps any terminal child result to `Success`.
#[derive(Debug, Default)]
pub struct ForceSuccess;

impl ForceSuccess {
    pub fn new() -> Self {
        Self
    }
}

impl Node for ForceSuccess {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let outcome = match ctx.tick_child(0) {
            Ok(outcome) => outcome,
            Err(err) => {
                let _ = ctx.halt_child(0);
                return Err(err);
            }
        };
        match outcome {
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

/// Decorator that maps any terminal child result to `Failure`.
#[derive(Debug, Default)]
pub struct ForceFailure;

impl ForceFailure {
    pub fn new() -> Self {
        Self
    }
}

impl Node for ForceFailure {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let outcome = match ctx.tick_child(0) {
            Ok(outcome) => outcome,
            Err(err) => {
                let _ = ctx.halt_child(0);
                return Err(err);
            }
        };
        match outcome {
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

/// Decorator that repeats the child until it succeeds `num_cycles` times (`-1` = infinite).
#[derive(Debug)]
pub struct Repeat {
    pub(crate) num_cycles: Input<i32>,
    repeat_count: i32,
}

impl Repeat {
    /// `num_cycles` of -1 means infinite looping (use with asynchronous/interruptible children).
    pub fn new(num_cycles: i32) -> Self {
        Self {
            num_cycles: Input::new(Key::new("num_cycles")).with_default(num_cycles),
            repeat_count: 0,
        }
    }

    /// Reads `num_cycles` from a blackboard key instead of the literal constructor value.
    pub fn with_num_cycles_key(mut self, key: impl Into<String>) -> Self {
        self.num_cycles.set_key(Key::new(key.into()));
        self.num_cycles.clear_default();
        self
    }
}

impl Node for Repeat {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let num_cycles = self.num_cycles.get(ctx)?;
        loop {
            let do_loop = self.repeat_count < num_cycles || num_cycles == -1;
            if !do_loop {
                break;
            }
            let outcome = match ctx.tick_child(0) {
                Ok(outcome) => outcome,
                Err(err) => {
                    self.repeat_count = 0;
                    let _ = ctx.halt_child(0);
                    return Err(err);
                }
            };
            match outcome {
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

/// Decorator that retries a failing child until it succeeds or `num_attempts` are exhausted (`-1` = infinite).
#[derive(Debug)]
pub struct RetryUntilSuccessful {
    pub(crate) max_attempts: Input<i32>,
    try_count: i32,
}

impl RetryUntilSuccessful {
    /// `num_attempts` of -1 means retry indefinitely (use with asynchronous/interruptible children).
    pub fn new(num_attempts: i32) -> Self {
        Self {
            max_attempts: Input::new(Key::new("num_attempts")).with_default(num_attempts),
            try_count: 0,
        }
    }

    /// Reads `num_attempts` from a blackboard key instead of the literal constructor value.
    pub fn with_num_attempts_key(mut self, key: impl Into<String>) -> Self {
        self.max_attempts.set_key(Key::new(key.into()));
        self.max_attempts.clear_default();
        self
    }
}

impl Node for RetryUntilSuccessful {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let mut max_attempts = self.max_attempts.get(ctx)?;
        loop {
            let do_loop = self.try_count < max_attempts || max_attempts == -1;
            if !do_loop {
                break;
            }
            let outcome = match ctx.tick_child(0) {
                Ok(outcome) => outcome,
                Err(err) => {
                    self.try_count = 0;
                    let _ = ctx.halt_child(0);
                    return Err(err);
                }
            };
            match outcome {
                TickOutcome::Success => {
                    self.try_count = 0;
                    ctx.halt_child(0)?;
                    return Ok(Status::Success);
                }
                TickOutcome::Failure => {
                    self.try_count += 1;
                    ctx.halt_child(0)?;
                    max_attempts = self.max_attempts.get(ctx)?;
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

/// Subtree boundary decorator around an expanded subtree; forwards the child's status unchanged.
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
        let outcome = match ctx.tick_child(0) {
            Ok(outcome) => outcome,
            Err(err) => {
                let _ = ctx.halt_child(0);
                return Err(err);
            }
        };
        match outcome {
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

/// Runs the child once; after completion, skips by default or repeatedly returns the first completion status if configured.
#[derive(Debug)]
pub struct RunOnce {
    pub(crate) then_skip: Input<bool>,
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
            then_skip: Input::new(Key::new("then_skip")).with_default(then_skip),
            already_ticked: false,
            returned_status: None,
        }
    }

    /// Reads `then_skip` from a blackboard key instead of the literal constructor value.
    pub fn with_then_skip_key(mut self, key: impl Into<String>) -> Self {
        self.then_skip.set_key(Key::new(key.into()));
        self.then_skip.clear_default();
        self
    }
}

impl Node for RunOnce {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if self.already_ticked {
            let then_skip = self.then_skip.get(ctx)?;
            return Ok(if then_skip {
                Status::Skipped
            } else {
                self.returned_status.unwrap_or(Status::Skipped)
            });
        }
        let outcome = match ctx.tick_child(0) {
            Ok(outcome) => outcome,
            Err(err) => {
                let _ = ctx.halt_child(0);
                return Err(err);
            }
        };
        match outcome {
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

/// Keeps ticking the child: resets and returns Running when the child returns Success, and returns Failure when it returns Failure.
#[derive(Debug, Default)]
pub struct KeepRunningUntilFailure;

impl KeepRunningUntilFailure {
    pub fn new() -> Self {
        Self
    }
}

impl Node for KeepRunningUntilFailure {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let outcome = match ctx.tick_child(0) {
            Ok(outcome) => outcome,
            Err(err) => {
                let _ = ctx.halt_child(0);
                return Err(err);
            }
        };
        match outcome {
            TickOutcome::Failure => {
                ctx.halt_child(0)?;
                Ok(Status::Failure)
            }
            TickOutcome::Success => {
                ctx.halt_child(0)?;
                Ok(Status::Running)
            }
            TickOutcome::Running => Ok(Status::Running),
            TickOutcome::Skipped => Ok(Status::Running),
        }
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

/// Timeout decorator: uses the injected `Clock` to check for a timeout at tick boundaries and halts the child (in the synchronous model it cannot preempt an in-progress tick).
#[derive(Debug)]
pub struct Timeout {
    pub(crate) msec: Input<u64>,
    started_at: Option<Instant>,
}

impl Timeout {
    pub fn new(msec: u64) -> Self {
        Self {
            msec: Input::new(Key::new("msec")).with_default(msec),
            started_at: None,
        }
    }

    /// Reads `msec` from a blackboard key instead of the literal constructor value.
    pub fn with_msec_key(mut self, key: impl Into<String>) -> Self {
        self.msec.set_key(Key::new(key.into()));
        self.msec.clear_default();
        self
    }
}

impl Node for Timeout {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let msec = self.msec.get(ctx)?;
        let now = ctx.clock().now();
        let start = if msec > 0 {
            let start = self.started_at.get_or_insert(now);
            if now < *start {
                *start = now;
            }
            Some(*start)
        } else {
            self.started_at = None;
            None
        };
        if let Some(start) = start
            && now.duration_since(start) >= Duration::from_millis(msec)
        {
            self.started_at = None;
            ctx.halt_child(0)?;
            return Ok(Status::Failure);
        }
        let outcome = match ctx.tick_child(0) {
            Ok(outcome) => outcome,
            Err(err) => {
                self.started_at = None;
                let _ = ctx.halt_child(0);
                return Err(err);
            }
        };
        match outcome {
            TickOutcome::Running => {
                let now = ctx.clock().now();
                if let Some(start) = start {
                    if now < start {
                        self.started_at = Some(now);
                        return Ok(Status::Running);
                    }
                    if now.duration_since(start) >= Duration::from_millis(msec) {
                        self.started_at = None;
                        ctx.halt_child(0)?;
                        return Ok(Status::Failure);
                    }
                }
                Ok(Status::Running)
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

/// Delay decorator: waits `msec` before first ticking the child (based on the injected `Clock`).
#[derive(Debug)]
pub struct Delay {
    pub(crate) msec: Input<u64>,
    started_at: Option<Instant>,
}

impl Delay {
    pub fn new(msec: u64) -> Self {
        Self {
            msec: Input::new(Key::new("delay_msec")).with_default(msec),
            started_at: None,
        }
    }

    /// Reads `delay_msec` from a blackboard key instead of the literal constructor value.
    pub fn with_delay_msec_key(mut self, key: impl Into<String>) -> Self {
        self.msec.set_key(Key::new(key.into()));
        self.msec.clear_default();
        self
    }
}

impl Node for Delay {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let msec = self.msec.get(ctx)?;
        let now = ctx.clock().now();
        if msec == 0 {
            self.started_at = None;
        } else {
            let start = self.started_at.get_or_insert(now);
            if now < *start {
                *start = now;
            }
            if now.duration_since(*start) < Duration::from_millis(msec) {
                return Ok(Status::Running);
            }
        }
        let outcome = match ctx.tick_child(0) {
            Ok(outcome) => outcome,
            Err(err) => {
                self.started_at = None;
                let _ = ctx.halt_child(0);
                return Err(err);
            }
        };
        match outcome {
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
            let outcome = match ctx.tick_child(0) {
                Ok(outcome) => outcome,
                Err(err) => {
                    self.still_executing_child = false;
                    let _ = ctx.halt_child(0);
                    return Err(err);
                }
            };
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

        let outcome = match ctx.tick_child(0) {
            Ok(outcome) => outcome,
            Err(err) => {
                self.still_executing_child = false;
                let _ = ctx.halt_child(0);
                return Err(err);
            }
        };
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
        /// Decorator that ticks its child only when the tracked blackboard entry was updated.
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

#[derive(Debug)]
enum QueueSource<T> {
    Static(VecDeque<T>),
    Key(String),
}

enum Working<T> {
    Local(VecDeque<T>),
    Shared(SharedQueue<T>),
}

#[derive(Debug, Clone)]
enum IfEmptySource {
    Literal(Status),
    Key(String),
}

struct LoopBase<T: Clone + Send + Sync + 'static> {
    source: QueueSource<T>,
    value: Output<T>,
    if_empty: IfEmptySource,
    working: Option<Working<T>>,
    child_running: bool,
    active: bool,
}

fn parse_queue_text<T: PortValue>(text: &str) -> Result<VecDeque<T>, String> {
    if text.is_empty() {
        return Ok(VecDeque::new());
    }
    text.split(';')
        .map(|part| crate::api::parse_port_text::<T>(part))
        .collect::<Result<VecDeque<T>, String>>()
}

fn parse_if_empty_status(raw: &str) -> Result<Status, String> {
    match raw {
        "SUCCESS" => Ok(Status::Success),
        "FAILURE" => Ok(Status::Failure),
        "SKIPPED" => Ok(Status::Skipped),
        other => Err(format!(
            "cannot convert '{other}' to an if_empty status; expected SUCCESS, FAILURE, or SKIPPED"
        )),
    }
}

fn code_loop_ports(queue: &str, value_key: &str) -> Vec<PortValueDef> {
    let value = if resolve_port_pointer(value_key, "value").is_some() {
        value_key.to_string()
    } else {
        format!("{{{value_key}}}")
    };
    vec![
        PortValueDef {
            port: "queue".to_string(),
            value: queue.to_string(),
        },
        PortValueDef {
            port: "value".to_string(),
            value,
        },
    ]
}

impl<T> LoopBase<T>
where
    T: PortValue + Clone + Send + Sync + 'static,
{
    fn from_code_parts(
        queue: &str,
        value_key: &str,
        manifest: NodeManifestInfo,
    ) -> Result<Self, Error> {
        Self::from_ports(&code_loop_ports(queue, value_key), manifest)
    }

    fn from_ports(ports: &[PortValueDef], manifest: NodeManifestInfo) -> Result<Self, Error> {
        validate_ports(manifest, ports)?;
        let raw_queue = port_value(ports, "queue").ok_or_else(|| {
            Error::from(PortError::MissingRequired {
                port: "queue".to_string(),
            })
        })?;
        let source = match resolve_port_pointer(raw_queue, "queue") {
            Some(key_name) => QueueSource::Key(key_name.to_string()),
            None => QueueSource::Static(parse_queue_text::<T>(raw_queue).map_err(|message| {
                Error::Port(PortError::ParseFailed {
                    port: "queue".to_string(),
                    message,
                })
            })?),
        };
        let raw_value = port_value(ports, "value").ok_or_else(|| {
            Error::from(PortError::MissingRequired {
                port: "value".to_string(),
            })
        })?;
        let key_name = resolve_port_pointer(raw_value, "value").ok_or_else(|| {
            Error::from(PortError::LiteralNotAllowed {
                port: "value".to_string(),
            })
        })?;
        let value = Output::new(Key::<T>::new(key_name.to_string())).with_logical_name("value");
        let if_empty = match port_value(ports, "if_empty") {
            None => IfEmptySource::Literal(Status::Success),
            Some(raw) => match resolve_port_pointer(raw, "if_empty") {
                Some(key_name) => IfEmptySource::Key(key_name.to_string()),
                None => IfEmptySource::Literal(parse_if_empty_status(raw).map_err(|message| {
                    Error::Port(PortError::ParseFailed {
                        port: "if_empty".to_string(),
                        message,
                    })
                })?),
            },
        };
        Ok(Self {
            source,
            value,
            if_empty,
            working: None,
            child_running: false,
            active: false,
        })
    }

    fn start(&mut self, ctx: &dyn NodeContext) -> Result<(), NodeError> {
        self.working = match &self.source {
            QueueSource::Static(items) => Some(Working::Local(items.clone())),
            QueueSource::Key(key) => match ctx.blackboard().get_view(key) {
                None => None,
                Some(view) => {
                    if let Some(queue) = view.downcast_ref::<SharedQueue<T>>() {
                        Some(Working::Shared(Arc::clone(queue)))
                    } else if let Some(items) = view.downcast_ref::<Vec<T>>() {
                        Some(Working::Local(items.iter().cloned().collect()))
                    } else if let Some(text) = view.downcast_ref::<String>() {
                        let parsed = parse_queue_text::<T>(text).map_err(|message| {
                            NodeError::new(format!(
                                "LoopNode: cannot parse queue string for '{key}': {message}"
                            ))
                        })?;
                        Some(Working::Local(parsed))
                    } else {
                        return Err(NodeError::new(format!(
                            "LoopNode: port 'queue' key '{key}' has unsupported type '{}'; \
                             expected SharedQueue<{}>, Vec<{}>, or String",
                            view.type_name(),
                            std::any::type_name::<T>(),
                            std::any::type_name::<T>()
                        )));
                    }
                }
            },
        };
        Ok(())
    }

    fn pop(&mut self) -> Result<Option<T>, NodeError> {
        match self.working.as_mut() {
            None => Ok(None),
            Some(Working::Local(items)) => Ok(items.pop_front()),
            Some(Working::Shared(queue)) => {
                let mut guard = queue
                    .lock()
                    .map_err(|_| NodeError::new("LoopNode: shared queue mutex poisoned"))?;
                Ok(guard.pop_front())
            }
        }
    }

    fn push_front(&mut self, item: T) {
        match self.working.as_mut() {
            None => {}
            Some(Working::Local(items)) => items.push_front(item),
            Some(Working::Shared(queue)) => {
                if let Ok(mut guard) = queue.lock() {
                    guard.push_front(item);
                }
            }
        }
    }

    fn reset_activation(&mut self) {
        self.active = false;
        self.child_running = false;
        self.working = None;
    }

    fn resolve_if_empty(&self, ctx: &dyn NodeContext) -> Result<Status, NodeError> {
        match &self.if_empty {
            IfEmptySource::Literal(status) => Ok(*status),
            IfEmptySource::Key(key) => {
                let Some(view) = ctx.blackboard().get_view(key) else {
                    return Err(NodeError::new(format!(
                        "LoopNode: if_empty key '{key}' not found in blackboard"
                    )));
                };
                let Some(text) = view.downcast_ref::<String>() else {
                    return Err(NodeError::new(format!(
                        "LoopNode: if_empty key '{key}' has unsupported type '{}'; expected String",
                        view.type_name()
                    )));
                };
                parse_if_empty_status(text).map_err(NodeError::new)
            }
        }
    }

    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if !self.active {
            self.child_running = false;
            self.start(ctx)?;
            self.active = true;
        }

        if !self.child_running {
            if let Some(value) = self.pop()? {
                if let Err(err) = self.value.set(ctx, value.clone()) {
                    self.push_front(value);
                    return Err(err.into());
                }
            } else {
                let status = self.resolve_if_empty(ctx)?;
                self.reset_activation();
                return Ok(status);
            }
        }

        let outcome = match ctx.tick_child(0) {
            Ok(outcome) => outcome,
            Err(err) => {
                self.reset_activation();
                let _ = ctx.halt_child(0);
                return Err(err);
            }
        };
        self.child_running = outcome == TickOutcome::Running;
        match outcome {
            TickOutcome::Running => Ok(Status::Running),
            TickOutcome::Failure => {
                ctx.halt_child(0)?;
                self.reset_activation();
                Ok(Status::Failure)
            }
            TickOutcome::Success => {
                ctx.halt_child(0)?;
                Ok(Status::Running)
            }
            TickOutcome::Skipped => Ok(Status::Running),
        }
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.reset_activation();
        ctx.halt_child(0)
    }
}

macro_rules! loop_node {
    ($name:ident, $ty:ty) => {
        /// Loop decorator that iterates over a queue of elements, ticking its child for each element.
        pub struct $name(LoopBase<$ty>);

        impl $name {
            /// Creates a loop from a code-level queue string (`"1;2;3"` or `"{queue_key}"`) and output key name.
            pub fn new(
                queue: impl Into<String>,
                value_key: impl Into<String>,
            ) -> Result<Self, Error> {
                let queue = queue.into();
                let value_key = value_key.into();
                LoopBase::<$ty>::from_code_parts(&queue, &value_key, Self::MANIFEST).map(Self)
            }

            /// Sets the status returned when the queue is empty.
            pub fn with_if_empty(mut self, status: Status) -> Self {
                self.0.if_empty = IfEmptySource::Literal(status);
                self
            }

            /// Reads the empty-queue status from a blackboard `String` key.
            pub fn with_if_empty_key(mut self, key: impl Into<String>) -> Self {
                self.0.if_empty = IfEmptySource::Key(key.into());
                self
            }

            pub(crate) fn from_ports(
                ports: &[PortValueDef],
                manifest: NodeManifestInfo,
            ) -> Result<Self, Error> {
                LoopBase::<$ty>::from_ports(ports, manifest).map(Self)
            }
        }

        impl Node for $name {
            fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
                self.0.tick(ctx)
            }

            fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
                self.0.halt(ctx)
            }

            fn kind(&self) -> NodeKind {
                NodeKind::Decorator
            }
        }
    };
}

loop_node!(LoopInt, i32);
loop_node!(LoopBool, bool);
loop_node!(LoopDouble, f64);
loop_node!(LoopString, String);

/// Generic loop decorator over any [`PortValue`] element type.
///
/// Register under a custom name with `Factory::register_ports_as::<LoopNode<T>>("LoopPose")`
/// (the default manifest name is `LoopNode`). Behavior matches `LoopInt`/`LoopString`.
pub struct LoopNode<T: Clone + Send + Sync + 'static>(LoopBase<T>);

impl<T> LoopNode<T>
where
    T: PortValue + Clone + Send + Sync + 'static,
{
    /// Creates a loop from a code-level queue string (`"1;2;3"` or `"{queue_key}"`) and output key name.
    pub fn new(queue: impl Into<String>, value_key: impl Into<String>) -> Result<Self, Error> {
        let queue = queue.into();
        let value_key = value_key.into();
        LoopBase::<T>::from_code_parts(&queue, &value_key, Self::MANIFEST).map(Self)
    }

    /// Sets the status returned when the queue is empty.
    pub fn with_if_empty(mut self, status: Status) -> Self {
        self.0.if_empty = IfEmptySource::Literal(status);
        self
    }

    /// Reads the empty-queue status from a blackboard `String` key.
    pub fn with_if_empty_key(mut self, key: impl Into<String>) -> Self {
        self.0.if_empty = IfEmptySource::Key(key.into());
        self
    }

    pub(crate) fn from_ports(
        ports: &[PortValueDef],
        manifest: NodeManifestInfo,
    ) -> Result<Self, Error> {
        LoopBase::<T>::from_ports(ports, manifest).map(Self)
    }
}

impl<T> Node for LoopNode<T>
where
    T: PortValue + Clone + Send + Sync + 'static,
{
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.0.tick(ctx)
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.0.halt(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

impl<T> NodeManifest for LoopNode<T>
where
    T: PortValue + Clone + Send + Sync + 'static,
{
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "LoopNode",
        NodeKind::Decorator,
        &[
            PortManifest::convertible::<String>("queue", PortDirection::InOut)
                .description("Semicolon-separated items or a {blackboard_key} pointer"),
            PortManifest::convertible::<String>("if_empty", PortDirection::Input)
                .default_value("SUCCESS")
                .description(
                    "Status returned when the queue is empty: SUCCESS, FAILURE or SKIPPED",
                ),
            PortManifest::convertible::<T>("value", PortDirection::Output)
                .description("Current element of the queue"),
        ],
    )
    .description("Iterates over a queue of values, ticking the child for each element");
}

impl<T> FromPortValues for LoopNode<T>
where
    T: PortValue + Clone + Send + Sync + 'static,
{
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        Self::from_ports(ports, Self::MANIFEST)
    }
}
