//! Strongly typed ports: `Input<T>` / `Output<T>` / `InOut<T>`, and the port text conversion capability `PortValue`.

use std::fmt;

use crate::api::blackboard::BlackboardSubscription;
use crate::api::error::{Error, PortError};
use crate::api::key::Key;
use crate::api::node::NodeContext;
use crate::api::observer::PortValueSource;
use crate::api::value::ValueView;

/// Port direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PortDirection {
    Input,
    Output,
    InOut,
}

impl fmt::Display for PortDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PortDirection::Input => "input",
            PortDirection::Output => "output",
            PortDirection::InOut => "inout",
        })
    }
}

/// Text conversion capability for port types (used by external format loaders).
pub trait PortValue: Sized + Send + Sync + 'static {
    /// Parses from text.
    fn from_port_str(text: &str) -> Result<Self, String>;

    /// Converts to text.
    fn to_port_str(&self) -> Result<String, String>;

    /// Parses the payload of an upstream `json:`-prefixed literal (upstream `convertFromString<T>`
    /// JSON convention). Defaults to [`PortValue::from_port_str`]; override for JSON object/array
    /// payloads such as `json:{"x":9,"y":10}`.
    fn from_port_json(text: &str) -> Result<Self, String> {
        Self::from_port_str(text)
    }
}

/// Parses port text, routing the upstream `json:` prefix to [`PortValue::from_port_json`].
pub fn parse_port_text<T: PortValue>(text: &str) -> Result<T, String> {
    match text.strip_prefix("json:") {
        Some(payload) => T::from_port_json(payload),
        None => T::from_port_str(text),
    }
}

impl PortValue for String {
    fn from_port_str(text: &str) -> Result<Self, String> {
        Ok(text.to_string())
    }

    fn to_port_str(&self) -> Result<String, String> {
        Ok(self.clone())
    }
}

impl PortValue for bool {
    /// Matches upstream `convertFromString<bool>`: accepts `0/1`, `true/TRUE/True`, `false/FALSE/False`.
    fn from_port_str(text: &str) -> Result<Self, String> {
        match text {
            "1" | "true" | "TRUE" | "True" => Ok(true),
            "0" | "false" | "FALSE" | "False" => Ok(false),
            other => Err(format!("cannot parse '{other}' as bool")),
        }
    }

    fn to_port_str(&self) -> Result<String, String> {
        Ok(if *self { "true" } else { "false" }.to_string())
    }
}

macro_rules! impl_port_value_via_parse {
    ($($ty:ty),* $(,)?) => {
        $(
            impl PortValue for $ty {
                fn from_port_str(text: &str) -> Result<Self, String> {
                    text.parse::<$ty>().map_err(|err| err.to_string())
                }

                fn to_port_str(&self) -> Result<String, String> {
                    Ok(self.to_string())
                }
            }
        )*
    };
}

impl_port_value_via_parse!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64
);

/// Strongly typed input port.
///
/// The return type of `get()` is uniquely determined by `T`; using the wrong type fails to compile:
///
/// ```compile_fail
/// use playact2::{Input, Key, NodeContext};
///
/// fn use_it(ctx: &dyn NodeContext, input: Input<u32>) {
///     let _: String = input.get(ctx).unwrap();
/// }
/// ```
///
/// The blackboard key bound to the port must be a `Key<T>` of the same type, otherwise it fails to compile:
///
/// ```compile_fail
/// use playact2::{Input, Key};
///
/// let _ = Input::<u32>::new(Key::<f64>::new("x"));
/// ```
///
/// Default value literals for built-in types in `#[derive(BTNode)]` are checked at compile time; invalid defaults fail to compile:
///
/// ```compile_fail
/// use playact2::*;
///
/// #[derive(BTNode)]
/// struct InvalidDefault {
///     #[port(input, default = "abc")]
///     count: Input<u32>,
/// }
/// ```
pub struct Input<T: Clone + Send + Sync + 'static> {
    key: Key<T>,
    logical_name: String,
    required: bool,
    default: Option<T>,
    default_error: Option<String>,
    parser: Option<PortParser<T>>,
}

type PortParser<T> = fn(&str) -> Result<T, String>;

impl<T: Clone + Send + Sync + 'static> Input<T> {
    /// Creates a required input port (no default value).
    pub fn new(key: Key<T>) -> Self {
        let logical_name = key.name().to_string();
        Self {
            key,
            logical_name,
            required: true,
            default: None,
            default_error: None,
            parser: None,
        }
    }

    /// Sets the logical port name used when reporting resolved port values (defaults to the key name).
    pub fn with_logical_name(mut self, name: impl Into<String>) -> Self {
        self.logical_name = name.into();
        self
    }

    /// Sets the logical port name used when reporting resolved port values.
    pub fn set_logical_name(&mut self, name: impl Into<String>) {
        self.logical_name = name.into();
    }

    /// Logical port name (unaffected by pointer remapping).
    pub fn logical_name(&self) -> &str {
        &self.logical_name
    }

    /// Sets the text parser used when the bound blackboard entry holds a `String` (upstream
    /// `convertFromString` behavior). Built-in numeric/`bool` types convert without a parser.
    pub fn with_parser(mut self, parser: fn(&str) -> Result<T, String>) -> Self {
        self.parser = Some(parser);
        self
    }

    /// Sets the text parser used when the bound blackboard entry holds a `String`.
    pub fn set_parser(&mut self, parser: fn(&str) -> Result<T, String>) {
        self.parser = Some(parser);
    }

    fn read_blackboard(
        &self,
        ctx: &dyn NodeContext,
    ) -> Result<Option<(T, PortValueSource)>, Error> {
        match ctx.blackboard().get(&self.key) {
            Ok(Some(value)) => Ok(Some((value, PortValueSource::Blackboard))),
            Ok(None) => Ok(None),
            Err(err) => {
                let Some(converted) = ctx
                    .blackboard()
                    .get_view(self.key.name())
                    .and_then(|view| convert_string_view::<T>(view, self.parser))
                else {
                    return Err(err.into());
                };
                converted
                    .map(|value| Some((value, PortValueSource::Blackboard)))
                    .map_err(|message| {
                        Error::from(PortError::ParseFailed {
                            port: self.key.name().to_string(),
                            message,
                        })
                    })
            }
        }
    }

    fn record_resolved(
        &self,
        ctx: &dyn NodeContext,
        direction: PortDirection,
        value: &T,
        source: PortValueSource,
    ) {
        if ctx.port_capture_enabled() {
            ctx.record_resolved_port(
                &self.logical_name,
                self.key.name(),
                direction,
                ValueView::new(value.clone()),
                source,
            );
        }
    }

    /// Marks the port as optional.
    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    /// Sets the default value (used when the blackboard has no value).
    pub fn with_default(mut self, value: T) -> Self {
        self.default = Some(value);
        self.default_error = None;
        self
    }

    /// Sets the default value from a parse result; on parse failure, retains the error and reports it on read instead of panicking.
    pub fn with_default_result(mut self, result: Result<T, String>) -> Self {
        match result {
            Ok(value) => {
                self.default = Some(value);
                self.default_error = None;
            }
            Err(message) => {
                self.default = None;
                self.default_error = Some(message);
            }
        }
        self
    }

    pub fn key(&self) -> &Key<T> {
        &self.key
    }

    pub fn is_required(&self) -> bool {
        self.required
    }

    pub fn default_value(&self) -> Option<&T> {
        self.default.as_ref()
    }

    fn default_error(&self) -> Option<Error> {
        self.default_error.as_ref().map(|message| {
            PortError::ParseFailed {
                port: self.key.name().to_string(),
                message: message.clone(),
            }
            .into()
        })
    }

    /// Rebinds the blackboard key (keeping the required/default configuration).
    pub fn set_key(&mut self, key: Key<T>) {
        self.key = key;
    }

    /// Sets the default value.
    pub fn set_default(&mut self, value: T) {
        self.default = Some(value);
        self.default_error = None;
    }

    /// Clears the default value (used when a required port is remapped to a blackboard pointer to avoid silent fallback).
    pub(crate) fn clear_default(&mut self) {
        self.default = None;
        self.default_error = None;
    }

    /// Subscribes to writes/removals of the blackboard key bound to this input port.
    ///
    /// The callback receives the latest value (`Some`) or `None` when the key is removed or holds
    /// another type; it runs synchronously on the writing thread. Drop the returned handle to unsubscribe.
    pub fn subscribe<F>(&self, ctx: &dyn NodeContext, callback: F) -> BlackboardSubscription
    where
        F: FnMut(Option<&T>) + Send + 'static,
    {
        ctx.blackboard().subscribe_key(&self.key, callback)
    }

    /// Reads the value: blackboard value if present, otherwise the default value, otherwise `PortError::MissingValue`.
    ///
    /// A blackboard entry holding a `String` is converted through the parser (built-in numeric/`bool`
    /// types convert automatically; other types need `with_parser` / manifest `PortValue`).
    pub fn get(&self, ctx: &dyn NodeContext) -> Result<T, Error> {
        self.get_with_direction(ctx, PortDirection::Input)
    }

    pub(crate) fn get_with_direction(
        &self,
        ctx: &dyn NodeContext,
        direction: PortDirection,
    ) -> Result<T, Error> {
        let (value, source) = if let Some(found) = self.read_blackboard(ctx)? {
            found
        } else if let Some(default) = &self.default {
            (default.clone(), PortValueSource::Default)
        } else if let Some(err) = self.default_error() {
            return Err(err);
        } else {
            return Err(PortError::MissingValue {
                port: self.key.name().to_string(),
            }
            .into());
        };
        self.record_resolved(ctx, direction, &value, source);
        Ok(value)
    }

    /// Reads an optional value: value/default -> `Some`; absent and optional -> `None`; absent and required -> `MissingRequired`.
    pub fn get_optional(&self, ctx: &dyn NodeContext) -> Result<Option<T>, Error> {
        self.get_optional_with_direction(ctx, PortDirection::Input)
    }

    pub(crate) fn get_optional_with_direction(
        &self,
        ctx: &dyn NodeContext,
        direction: PortDirection,
    ) -> Result<Option<T>, Error> {
        let (value, source) = if let Some(found) = self.read_blackboard(ctx)? {
            found
        } else if let Some(default) = &self.default {
            (default.clone(), PortValueSource::Default)
        } else if let Some(err) = self.default_error() {
            return Err(err);
        } else if self.required {
            return Err(PortError::MissingRequired {
                port: self.key.name().to_string(),
            }
            .into());
        } else {
            return Ok(None);
        };
        self.record_resolved(ctx, direction, &value, source);
        Ok(Some(value))
    }
}

impl<T: Clone + Send + Sync + 'static> fmt::Debug for Input<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Input")
            .field("key", &self.key)
            .field("required", &self.required)
            .field("has_default", &self.default.is_some())
            .field("has_default_error", &self.default_error.is_some())
            .field("has_parser", &self.parser.is_some())
            .finish()
    }
}

/// Strongly typed output port.
pub struct Output<T: Clone + Send + Sync + 'static> {
    key: Key<T>,
    logical_name: String,
    required: bool,
}

impl<T: Clone + Send + Sync + 'static> Output<T> {
    /// Creates a required output port.
    pub fn new(key: Key<T>) -> Self {
        let logical_name = key.name().to_string();
        Self {
            key,
            logical_name,
            required: true,
        }
    }

    /// Sets the logical port name used when reporting resolved port values (defaults to the key name).
    pub fn with_logical_name(mut self, name: impl Into<String>) -> Self {
        self.logical_name = name.into();
        self
    }

    /// Sets the logical port name used when reporting resolved port values.
    pub fn set_logical_name(&mut self, name: impl Into<String>) {
        self.logical_name = name.into();
    }

    /// Logical port name (unaffected by pointer remapping).
    pub fn logical_name(&self) -> &str {
        &self.logical_name
    }

    /// Marks the port as optional.
    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    pub fn key(&self) -> &Key<T> {
        &self.key
    }

    pub fn is_required(&self) -> bool {
        self.required
    }

    /// Rebinds the blackboard key.
    pub fn set_key(&mut self, key: Key<T>) {
        self.key = key;
    }

    fn write(&self, ctx: &mut dyn NodeContext, value: T) -> Result<(), Error> {
        ctx.blackboard_mut().set(&self.key, value)?;
        Ok(())
    }

    /// Writes to the blackboard and emits a `BlackboardChanged(Written)` observer event.
    pub fn set(&self, ctx: &mut dyn NodeContext, value: T) -> Result<(), Error> {
        let captured = ctx
            .port_capture_enabled()
            .then(|| ValueView::new(value.clone()));
        self.write(ctx, value)?;
        if let Some(view) = captured {
            ctx.record_resolved_port(
                &self.logical_name,
                self.key.name(),
                PortDirection::Output,
                view,
                PortValueSource::Written,
            );
        }
        Ok(())
    }
}

impl<T: Clone + Send + Sync + 'static> fmt::Debug for Output<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Output")
            .field("key", &self.key)
            .field("required", &self.required)
            .finish()
    }
}

/// Strongly typed bidirectional port (readable and writable).
pub struct InOut<T: Clone + Send + Sync + 'static> {
    input: Input<T>,
    output: Output<T>,
}

impl<T: Clone + Send + Sync + 'static> InOut<T> {
    /// Creates a required bidirectional port.
    pub fn new(key: Key<T>) -> Self {
        let output_key = key.clone();
        Self {
            input: Input::new(key),
            output: Output::new(output_key),
        }
    }

    /// Marks the port as optional.
    pub fn optional(mut self) -> Self {
        self.input = self.input.optional();
        self.output = self.output.optional();
        self
    }

    /// Sets the default value (used for reads when the blackboard has no value).
    pub fn with_default(mut self, value: T) -> Self {
        self.input = self.input.with_default(value);
        self
    }

    /// Sets the default value from a parse result; on parse failure, the error is reported on read.
    pub fn with_default_result(mut self, result: Result<T, String>) -> Self {
        self.input = self.input.with_default_result(result);
        self
    }

    pub fn key(&self) -> &Key<T> {
        self.input.key()
    }

    pub fn is_required(&self) -> bool {
        self.input.is_required()
    }

    pub fn default_value(&self) -> Option<&T> {
        self.input.default_value()
    }

    /// Rebinds the blackboard key.
    pub fn set_key(&mut self, key: Key<T>) {
        self.input.set_key(key.clone());
        self.output.set_key(key);
    }

    /// Sets the logical port name used when reporting resolved port values.
    pub fn with_logical_name(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        self.input.set_logical_name(name.clone());
        self.output.set_logical_name(name);
        self
    }

    /// Sets the logical port name used when reporting resolved port values.
    pub fn set_logical_name(&mut self, name: impl Into<String>) {
        let name = name.into();
        self.input.set_logical_name(name.clone());
        self.output.set_logical_name(name);
    }

    /// Logical port name (unaffected by pointer remapping).
    pub fn logical_name(&self) -> &str {
        self.input.logical_name()
    }

    /// Sets the default value.
    pub fn set_default(&mut self, value: T) {
        self.input.set_default(value);
    }

    /// Sets the text parser used when the bound blackboard entry holds a `String`.
    pub fn with_parser(mut self, parser: fn(&str) -> Result<T, String>) -> Self {
        self.input.set_parser(parser);
        self
    }

    /// Sets the text parser used when the bound blackboard entry holds a `String`.
    pub fn set_parser(&mut self, parser: fn(&str) -> Result<T, String>) {
        self.input.set_parser(parser);
    }

    /// Subscribes to writes/removals of the blackboard key bound to this in/out port.
    pub fn subscribe<F>(&self, ctx: &dyn NodeContext, callback: F) -> BlackboardSubscription
    where
        F: FnMut(Option<&T>) + Send + 'static,
    {
        self.input.subscribe(ctx, callback)
    }

    pub fn get(&self, ctx: &dyn NodeContext) -> Result<T, Error> {
        self.input.get_with_direction(ctx, PortDirection::InOut)
    }

    pub fn get_optional(&self, ctx: &dyn NodeContext) -> Result<Option<T>, Error> {
        self.input
            .get_optional_with_direction(ctx, PortDirection::InOut)
    }

    /// Writes to the blackboard and emits an observer event.
    pub fn set(&self, ctx: &mut dyn NodeContext, value: T) -> Result<(), Error> {
        let captured = ctx
            .port_capture_enabled()
            .then(|| ValueView::new(value.clone()));
        self.output.write(ctx, value)?;
        if let Some(view) = captured {
            ctx.record_resolved_port(
                self.input.logical_name(),
                self.input.key().name(),
                PortDirection::InOut,
                view,
                PortValueSource::Written,
            );
        }
        Ok(())
    }

    /// Reads the current value, applies `update` to it, then writes the result back to the
    /// blackboard and emits an observer event.
    pub fn modify<F>(&self, ctx: &mut dyn NodeContext, update: F) -> Result<(), Error>
    where
        F: FnOnce(&mut T),
    {
        let mut value = self.get(ctx)?;
        update(&mut value);
        self.set(ctx, value)
    }
}

impl<T: Clone + Send + Sync + 'static> fmt::Debug for InOut<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InOut")
            .field("key", &self.key())
            .field("required", &self.is_required())
            .field("has_default", &self.default_value().is_some())
            .finish()
    }
}

/// Converts a `String` blackboard entry into `T` when possible (explicit parser first, then built-in
/// numeric/`bool` conversions). Returns `None` for other stored types or unconvertible custom types.
pub(crate) fn convert_string_view<T: Clone + Send + Sync + 'static>(
    view: &ValueView,
    parser: Option<PortParser<T>>,
) -> Option<Result<T, String>> {
    let text = view.downcast_ref::<String>()?.as_str();
    if let Some(parse) = parser {
        return Some(parse(text));
    }
    convert_builtin_string::<T>(text)
}

fn convert_builtin_string<T: 'static>(text: &str) -> Option<Result<T, String>> {
    macro_rules! convert {
        ($($ty:ty),* $(,)?) => {
            $(
                if std::any::TypeId::of::<T>() == std::any::TypeId::of::<$ty>() {
                    return Some(match parse_port_text::<$ty>(text) {
                        Ok(value) => {
                            let boxed: Box<dyn std::any::Any> = Box::new(value);
                            boxed
                                .downcast::<T>()
                                .map(|value| *value)
                                .map_err(|_| "conversion produced an unexpected type".to_string())
                        }
                        Err(message) => Err(message),
                    });
                }
            )*
        };
    }
    convert!(
        i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64, bool
    );
    None
}
