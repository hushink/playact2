//! Leaf action nodes: AlwaysSuccess, AlwaysFailure, Sleep, SetBlackboard, UnsetBlackboard, WasEntryUpdated.

use std::time::{Duration, Instant};

use crate::api::{
    BlackboardChange, Error, Input, Key, Node, NodeContext, NodeError, NodeKind, NodeManifestInfo,
    ObserverEvent, PortError, PortValue, PortValueDef, Status, ValueView, port_value,
    resolve_port_pointer, validate_ports,
};
use crate::builtin::{configure_string_input, required_key_port};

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
    pub(crate) msec: Input<u64>,
    started_at: Option<Instant>,
}

impl Sleep {
    pub fn new(msec: u64) -> Self {
        Self {
            msec: Input::new(Key::new("msec")).with_default(msec),
            started_at: None,
        }
    }
}

impl Node for Sleep {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let msec = self.msec.get(ctx)?;
        if msec == 0 {
            self.started_at = None;
            return Ok(Status::Success);
        }
        let now = ctx.clock().now();
        match self.started_at {
            None => {
                self.started_at = Some(now);
                Ok(Status::Running)
            }
            Some(start) => {
                if now < start {
                    self.started_at = Some(now);
                    return Ok(Status::Running);
                }
                if now.duration_since(start) >= Duration::from_millis(msec) {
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

#[derive(Debug)]
enum ValueSource {
    Pointer(String),
    Literal(String),
}

/// Writes `value` to (or copies it into) the `output_key` blackboard entry.
///
/// When `value` is `{source_key}`, copies the source entry along with its type; when it is a literal, writes it to the target entry:
/// creates a `String` if the target does not exist, or parses the literal using the target's current type if it does (supports built-in `PortValue` types).
#[derive(Debug)]
pub struct SetBlackboard {
    output_key: Input<String>,
    source: ValueSource,
}

impl SetBlackboard {
    /// Creates a node from an output entry name and a value (`{source_key}` or a literal).
    pub fn new(output_key: impl Into<String>, value: impl Into<String>) -> Self {
        let raw = value.into();
        let source = match resolve_port_pointer(&raw, "value") {
            Some(key_name) => ValueSource::Pointer(key_name.to_string()),
            None => ValueSource::Literal(raw),
        };
        let output_key = Input::new(Key::new("output_key")).with_default(output_key.into());
        Self { output_key, source }
    }

    pub(crate) fn from_ports(
        ports: &[PortValueDef],
        manifest: NodeManifestInfo,
    ) -> Result<Self, Error> {
        validate_ports(manifest, ports)?;
        let raw_value = port_value(ports, "value").ok_or_else(|| {
            Error::from(PortError::MissingRequired {
                port: "value".to_string(),
            })
        })?;
        let source = match resolve_port_pointer(raw_value, "value") {
            Some(key_name) => ValueSource::Pointer(key_name.to_string()),
            None => ValueSource::Literal(raw_value.to_string()),
        };
        let mut output_key = Input::new(Key::new("output_key"));
        configure_string_input(&mut output_key, manifest, ports, "output_key")?;
        Ok(Self { output_key, source })
    }
}

fn notify_written(ctx: &mut dyn NodeContext, target: &str) {
    if let Some(view) = ctx.blackboard().get_view(target).cloned() {
        ctx.notify(ObserverEvent::BlackboardChanged(BlackboardChange::written(
            target, view,
        )));
    }
}

fn copy_pointer(ctx: &mut dyn NodeContext, source: &str, target: &str) -> Result<(), NodeError> {
    let copied = {
        let blackboard = ctx.blackboard_mut();
        blackboard
            .copy_entry(source, target)
            .map_err(|error| NodeError::from(Error::from(error)))?
    };
    if !copied {
        return Err(NodeError::new(format!(
            "Can't find the port referred by [value]: '{source}'"
        )));
    }
    notify_written(ctx, target);
    Ok(())
}

#[derive(Clone, Copy)]
enum LiteralTarget {
    Bool,
    I8,
    I16,
    I32,
    I64,
    I128,
    Isize,
    U8,
    U16,
    U32,
    U64,
    U128,
    Usize,
    F32,
    F64,
    String,
    Custom(&'static str),
}

fn literal_target(view: &ValueView) -> LiteralTarget {
    if view.is::<bool>() {
        LiteralTarget::Bool
    } else if view.is::<i8>() {
        LiteralTarget::I8
    } else if view.is::<i16>() {
        LiteralTarget::I16
    } else if view.is::<i32>() {
        LiteralTarget::I32
    } else if view.is::<i64>() {
        LiteralTarget::I64
    } else if view.is::<i128>() {
        LiteralTarget::I128
    } else if view.is::<isize>() {
        LiteralTarget::Isize
    } else if view.is::<u8>() {
        LiteralTarget::U8
    } else if view.is::<u16>() {
        LiteralTarget::U16
    } else if view.is::<u32>() {
        LiteralTarget::U32
    } else if view.is::<u64>() {
        LiteralTarget::U64
    } else if view.is::<u128>() {
        LiteralTarget::U128
    } else if view.is::<usize>() {
        LiteralTarget::Usize
    } else if view.is::<f32>() {
        LiteralTarget::F32
    } else if view.is::<f64>() {
        LiteralTarget::F64
    } else if view.is::<String>() {
        LiteralTarget::String
    } else {
        LiteralTarget::Custom(view.type_name())
    }
}

fn set_typed_literal<T>(
    ctx: &mut dyn NodeContext,
    target: &str,
    text: &str,
) -> Result<(), NodeError>
where
    T: PortValue + Clone + Send + Sync + 'static,
{
    let parsed = crate::api::parse_port_text::<T>(text).map_err(|message| {
        NodeError::new(format!(
            "Can't convert string [{text}] to type [{}]: {message}",
            std::any::type_name::<T>()
        ))
    })?;
    ctx.blackboard_mut()
        .set(&Key::<T>::new(target.to_string()), parsed)
        .map_err(|error| NodeError::from(Error::from(error)))?;
    Ok(())
}

fn set_literal(ctx: &mut dyn NodeContext, target: &str, text: &str) -> Result<(), NodeError> {
    let existing = ctx.blackboard().get_view(target).map(literal_target);
    match existing {
        None | Some(LiteralTarget::String) => {
            ctx.blackboard_mut()
                .set(&Key::<String>::new(target.to_string()), text.to_string())
                .map_err(|error| NodeError::from(Error::from(error)))?;
        }
        Some(LiteralTarget::Bool) => set_typed_literal::<bool>(ctx, target, text)?,
        Some(LiteralTarget::I8) => set_typed_literal::<i8>(ctx, target, text)?,
        Some(LiteralTarget::I16) => set_typed_literal::<i16>(ctx, target, text)?,
        Some(LiteralTarget::I32) => set_typed_literal::<i32>(ctx, target, text)?,
        Some(LiteralTarget::I64) => set_typed_literal::<i64>(ctx, target, text)?,
        Some(LiteralTarget::I128) => set_typed_literal::<i128>(ctx, target, text)?,
        Some(LiteralTarget::Isize) => set_typed_literal::<isize>(ctx, target, text)?,
        Some(LiteralTarget::U8) => set_typed_literal::<u8>(ctx, target, text)?,
        Some(LiteralTarget::U16) => set_typed_literal::<u16>(ctx, target, text)?,
        Some(LiteralTarget::U32) => set_typed_literal::<u32>(ctx, target, text)?,
        Some(LiteralTarget::U64) => set_typed_literal::<u64>(ctx, target, text)?,
        Some(LiteralTarget::U128) => set_typed_literal::<u128>(ctx, target, text)?,
        Some(LiteralTarget::Usize) => set_typed_literal::<usize>(ctx, target, text)?,
        Some(LiteralTarget::F32) => set_typed_literal::<f32>(ctx, target, text)?,
        Some(LiteralTarget::F64) => set_typed_literal::<f64>(ctx, target, text)?,
        Some(LiteralTarget::Custom(type_name)) => {
            return Err(NodeError::new(format!(
                "Can't convert string [{text}] to type [{type_name}] for blackboard key '{target}'"
            )));
        }
    }
    notify_written(ctx, target);
    Ok(())
}

impl Node for SetBlackboard {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let target = self.output_key.get(ctx)?;
        let target = crate::api::canonical_key(&target).to_string();
        match &self.source {
            ValueSource::Pointer(source) => copy_pointer(ctx, source, &target)?,
            ValueSource::Literal(text) => set_literal(ctx, &target, text)?,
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

/// Removes the specified blackboard entry; returns `Success` even if the entry does not exist.
#[derive(Debug)]
pub struct UnsetBlackboard {
    key: Input<String>,
}

impl UnsetBlackboard {
    /// Creates a node from an entry name.
    pub fn new(key: impl Into<String>) -> Self {
        let mut input = Input::new(Key::new("key"));
        input.set_default(key.into());
        Self { key: input }
    }

    pub(crate) fn from_ports(
        ports: &[PortValueDef],
        manifest: NodeManifestInfo,
    ) -> Result<Self, Error> {
        validate_ports(manifest, ports)?;
        let mut key = Input::new(Key::new("key"));
        configure_string_input(&mut key, manifest, ports, "key")?;
        Ok(Self { key })
    }
}

impl Node for UnsetBlackboard {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let key = self.key.get(ctx)?;
        let key = crate::api::canonical_key(&key).to_string();
        let removed = ctx.blackboard_mut().unset(&key);
        if removed {
            ctx.notify(ObserverEvent::BlackboardChanged(BlackboardChange::removed(
                key,
            )));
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

/// Returns `Success` if the entry has been written since this node's previous tick; otherwise (or if the entry does not exist) returns `Failure`.
#[derive(Debug)]
pub struct WasEntryUpdated {
    entry_key: String,
    sequence_id: u64,
}

impl WasEntryUpdated {
    pub fn new(entry: impl Into<String>) -> Self {
        Self {
            entry_key: entry.into(),
            sequence_id: 0,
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

impl Node for WasEntryUpdated {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let Some(current_id) = ctx.blackboard().sequence_id(&self.entry_key) else {
            return Ok(Status::Failure);
        };
        let previous_id = self.sequence_id;
        self.sequence_id = current_id;
        Ok(if previous_id != current_id {
            Status::Success
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}
