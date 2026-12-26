//! Headless ManualSelector control node: selects a child or returns a status directly via a port or blackboard.

use crate::api::ValueView;
use crate::api::{
    BuildError, Error, Input, Key, Node, NodeContext, NodeError, NodeKind, NodeManifestInfo,
    PortValueDef, Status, TickOutcome, configure_input, port_value, resolve_port_pointer,
    validate_ports,
};
use crate::builtin::reset_children;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Selection {
    Child(usize),
    Status(Status),
}

#[derive(Debug, Clone)]
enum SelectionSource {
    Missing,
    Literal(String),
    Key(String),
}

/// Headless implementation of the upstream `ManualSelector`: since the library has no terminal UI dependency,
/// selection is provided as a literal `selection` port value or a `{key}` blackboard pointer.
#[derive(Debug)]
pub struct ManualSelector {
    pub(crate) repeat_last_selection: Input<bool>,
    selection: SelectionSource,
    previous: Option<Selection>,
    running_child: Option<usize>,
}

impl ManualSelector {
    pub fn new(repeat_last_selection: bool) -> Self {
        Self {
            repeat_last_selection: Input::new(Key::new("repeat_last_selection"))
                .with_default(repeat_last_selection),
            selection: SelectionSource::Missing,
            previous: None,
            running_child: None,
        }
    }

    /// Sets the selection source from a literal or a `{key}` pointer.
    pub fn with_selection(mut self, selection: impl Into<String>) -> Self {
        let raw = selection.into();
        self.selection = match resolve_port_pointer(&raw, "selection") {
            Some(key) => SelectionSource::Key(key.to_string()),
            None => SelectionSource::Literal(raw),
        };
        self
    }

    /// Binds the selection source directly to a blackboard key.
    pub fn with_selection_key(mut self, key: impl Into<String>) -> Self {
        self.selection = SelectionSource::Key(key.into());
        self
    }

    /// Reads `repeat_last_selection` from a blackboard key instead of the literal constructor value.
    pub fn with_repeat_last_selection_key(mut self, key: impl Into<String>) -> Self {
        self.repeat_last_selection.set_key(Key::new(key.into()));
        self.repeat_last_selection.clear_default();
        self
    }

    pub(crate) fn from_ports(
        ports: &[PortValueDef],
        manifest: NodeManifestInfo,
    ) -> Result<Self, Error> {
        validate_ports(manifest, ports)?;
        let mut node = Self::new(false);
        configure_input(
            &mut node.repeat_last_selection,
            manifest,
            ports,
            "repeat_last_selection",
        )?;
        if let Some(raw) = port_value(ports, "selection") {
            node.selection = match resolve_port_pointer(raw, "selection") {
                Some(key) => SelectionSource::Key(key.to_string()),
                None => SelectionSource::Literal(raw.to_string()),
            };
        }
        Ok(node)
    }

    fn resolve_selection(&self, ctx: &dyn NodeContext) -> Result<Selection, NodeError> {
        match &self.selection {
            SelectionSource::Missing => Err(NodeError::new(
                "ManualSelector requires a 'selection' port (child index, SUCCESS/FAILURE/RUNNING/SKIPPED, or {blackboard_key})",
            )),
            SelectionSource::Literal(text) => parse_selection_text(text).map_err(NodeError::new),
            SelectionSource::Key(key) => {
                let Some(view) = ctx.blackboard().get_view(key) else {
                    return Err(NodeError::new(format!(
                        "ManualSelector selection key '{key}' not found in blackboard"
                    )));
                };
                parse_selection_view(view, key).map_err(NodeError::new)
            }
        }
    }

    fn halt_running_child(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        if let Some(index) = self.running_child.take() {
            ctx.halt_child(index)?;
        }
        Ok(())
    }
}

fn parse_selection_text(text: &str) -> Result<Selection, String> {
    let trimmed = text.trim();
    match trimmed.to_ascii_uppercase().as_str() {
        "SUCCESS" => return Ok(Selection::Status(Status::Success)),
        "FAILURE" => return Ok(Selection::Status(Status::Failure)),
        "RUNNING" => return Ok(Selection::Status(Status::Running)),
        "SKIPPED" => return Ok(Selection::Status(Status::Skipped)),
        _ => {}
    }
    if let Ok(index) = trimmed.parse::<usize>() {
        return Ok(Selection::Child(index));
    }
    if let Ok(value) = trimmed.parse::<i64>() {
        return usize::try_from(value)
            .map(Selection::Child)
            .map_err(|_| format!("ManualSelector selection index {value} must be non-negative"));
    }
    Err(format!(
        "ManualSelector cannot parse selection '{trimmed}'; expected a child index or \
         SUCCESS/FAILURE/RUNNING/SKIPPED"
    ))
}

fn validate_selection(selection: Selection, children_count: usize) -> Result<(), NodeError> {
    match selection {
        Selection::Status(_) => Ok(()),
        Selection::Child(index) if index < children_count => Ok(()),
        Selection::Child(index) => Err(NodeError::new(format!(
            "ManualSelector selection index {index} out of range (children: {children_count})"
        ))),
    }
}

fn parse_selection_index(value: i128) -> Result<Selection, String> {
    if value < 0 {
        return Err(format!(
            "ManualSelector selection index {value} must be non-negative"
        ));
    }
    usize::try_from(value)
        .map(Selection::Child)
        .map_err(|_| format!("ManualSelector selection index {value} out of range"))
}

fn parse_selection_view(view: &ValueView, key: &str) -> Result<Selection, String> {
    if let Some(text) = view.downcast_ref::<String>() {
        return parse_selection_text(text);
    }
    macro_rules! read_int {
        ($($ty:ty),* $(,)?) => {
            $(
                if let Some(value) = view.downcast_ref::<$ty>() {
                    return parse_selection_index(i128::from(*value));
                }
            )*
        };
    }
    read_int!(i8, i16, i32, i64, u8, u16, u32, u64);
    Err(format!(
        "ManualSelector selection key '{key}' has unsupported type '{}'",
        view.type_name()
    ))
}

impl Node for ManualSelector {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let repeat_last = self.repeat_last_selection.get(ctx)?;
        let children_count = ctx.child_count();
        let selection = if repeat_last {
            if let Some(previous) = self.previous {
                previous
            } else {
                let current = self.resolve_selection(ctx)?;
                validate_selection(current, children_count)?;
                self.previous = Some(current);
                current
            }
        } else {
            let current = self.resolve_selection(ctx)?;
            validate_selection(current, children_count)?;
            self.previous = Some(current);
            current
        };

        match selection {
            Selection::Status(status) => {
                self.halt_running_child(ctx)?;
                if status != Status::Running {
                    reset_children(ctx)?;
                }
                Ok(status)
            }
            Selection::Child(index) => {
                if let Some(running) = self.running_child
                    && running != index
                {
                    ctx.halt_child(running)?;
                    self.running_child = None;
                }
                let outcome = ctx.tick_child(index)?;
                match outcome {
                    TickOutcome::Running => {
                        self.running_child = Some(index);
                        Ok(Status::Running)
                    }
                    TickOutcome::Success | TickOutcome::Failure | TickOutcome::Skipped => {
                        self.running_child = None;
                        reset_children(ctx)?;
                        Ok(Status::from(outcome))
                    }
                }
            }
        }
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.halt_running_child(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Control
    }

    fn validate_children(&self, _child_count: usize) -> Result<(), BuildError> {
        Ok(())
    }
}
