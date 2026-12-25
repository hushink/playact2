//! Script variable environment abstraction and an adapter backed by a playact2 `Blackboard`.

use playact2::{
    Blackboard, BlackboardChange, BlackboardError, BlackboardMut, Key, NodeContext, ValueView,
};

use crate::{ScriptEnums, ScriptError, ScriptFunctions, ScriptValue};

/// Script variable environment: reads and writes variables by name (backed by host containers such as blackboards/enum tables).
pub trait ScriptEnv {
    /// Reads a variable; returns `Ok(None)` if it does not exist.
    fn get(&self, name: &str) -> Result<Option<ScriptValue>, ScriptError>;

    /// Writes a variable; returns an error if it already exists with an incompatible type.
    fn set(&mut self, name: &str, value: &ScriptValue) -> Result<(), ScriptError>;

    /// Looks up an enum constant value (used when the variable does not exist); no enum table by default.
    fn get_enum(&self, _name: &str) -> Option<i64> {
        None
    }

    /// Calls an environment custom function; returning `None` means it does not exist (continues with unknown function reporting).
    /// Built-in functions (`abs`/`min`/`max`/`int`/`double`/`string`) take precedence; only unknown function names fall back to this method.
    fn call_function(
        &mut self,
        _name: &str,
        _args: &[ScriptValue],
    ) -> Option<Result<ScriptValue, ScriptError>> {
        None
    }

    /// Called at script execution checkpoints; returning an error aborts evaluation.
    fn script_breakpoint(
        &mut self,
        _line: usize,
        _column: Option<usize>,
    ) -> Result<(), ScriptError> {
        Ok(())
    }
}

/// Uses the playact2 typed blackboard as the script variable environment.
///
/// Reads support `bool`, integers of all widths, `f32`/`f64`, and `String`; writes preserve the native type of existing entries
/// (e.g. `i32` is written back as `i32`, erroring on overflow), while new entries are created as `i64`/`f64`/`String`;
/// custom types are unsupported (reads and writes return an error). Optionally carries a [`ScriptEnums`] as a read-only constant table.
pub struct BlackboardEnv<'a> {
    blackboard: BlackboardMut<'a>,
    enums: Option<&'a ScriptEnums>,
    functions: Option<std::sync::Arc<ScriptFunctions>>,
    changes: Vec<BlackboardChange>,
    record_changes: bool,
}

impl<'a> BlackboardEnv<'a> {
    /// Wraps a standalone blackboard (writes are recorded for [`BlackboardEnv::take_changes`]; no observer events).
    pub fn new(blackboard: &'a mut Blackboard) -> Self {
        Self {
            blackboard: BlackboardMut::untracked(blackboard),
            enums: None,
            functions: None,
            changes: Vec::new(),
            record_changes: true,
        }
    }

    /// Wraps a tracked blackboard guard from `NodeContext::blackboard_mut` (writes emit observer events immediately).
    pub fn from_guard(blackboard: BlackboardMut<'a>) -> Self {
        Self {
            blackboard,
            enums: None,
            functions: None,
            changes: Vec::new(),
            record_changes: false,
        }
    }

    /// Blackboard environment carrying an enum constant table.
    pub fn with_enums(blackboard: &'a mut Blackboard, enums: &'a ScriptEnums) -> Self {
        Self {
            blackboard: BlackboardMut::untracked(blackboard),
            enums: Some(enums),
            functions: None,
            changes: Vec::new(),
            record_changes: true,
        }
    }

    /// Tracked-guard variant of [`BlackboardEnv::with_enums`].
    pub fn with_enums_from_guard(blackboard: BlackboardMut<'a>, enums: &'a ScriptEnums) -> Self {
        Self {
            blackboard,
            enums: Some(enums),
            functions: None,
            changes: Vec::new(),
            record_changes: false,
        }
    }

    /// Binds a shared custom function table (built-in function names take precedence).
    pub fn with_functions(mut self, functions: std::sync::Arc<ScriptFunctions>) -> Self {
        self.functions = Some(functions);
        self
    }

    /// Takes and clears the blackboard write changes recorded during this environment evaluation.
    pub fn take_changes(&mut self) -> Vec<BlackboardChange> {
        std::mem::take(&mut self.changes)
    }

    fn set_value<T>(&mut self, name: &str, value: T) -> Result<(), ScriptError>
    where
        T: Clone + Send + Sync + 'static,
    {
        let result = self.blackboard.set(&Key::<T>::new(name.to_string()), value);
        self.finish_write(name, result)
    }

    fn finish_write(
        &mut self,
        name: &str,
        result: Result<(), BlackboardError>,
    ) -> Result<(), ScriptError> {
        result.map_err(|error| map_bb_error(name, error))?;
        if self.record_changes
            && let Some(view) = self.blackboard.get_view(name).cloned()
        {
            self.changes.push(BlackboardChange::written(name, view));
        }
        Ok(())
    }
}

fn view_to_script(view: &ValueView, name: &str) -> Result<ScriptValue, ScriptError> {
    if let Some(value) = view.downcast_ref::<bool>() {
        return Ok(ScriptValue::Int(i64::from(*value)));
    }
    macro_rules! read_int {
        ($($ty:ty),* $(,)?) => {
            $(
                if let Some(value) = view.downcast_ref::<$ty>() {
                    let Some(converted) = i64::try_from(*value).ok() else {
                        return Err(ScriptError::eval(format!(
                            "variable '{name}' value does not fit in a 64-bit integer"
                        )));
                    };
                    return Ok(ScriptValue::Int(converted));
                }
            )*
        };
    }
    read_int!(
        i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize
    );
    if let Some(value) = view.downcast_ref::<f32>() {
        return Ok(ScriptValue::Double(*value as f64));
    }
    if let Some(value) = view.downcast_ref::<f64>() {
        return Ok(ScriptValue::Double(*value));
    }
    if let Some(value) = view.downcast_ref::<String>() {
        return Ok(ScriptValue::String(value.clone()));
    }
    Err(ScriptError::eval(format!(
        "variable '{name}' has unsupported type '{}'",
        view.type_name()
    )))
}

enum ExistingKind {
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
    Unsupported(&'static str),
}

fn existing_kind(view: &ValueView) -> ExistingKind {
    if view.is::<bool>() {
        ExistingKind::Bool
    } else if view.is::<i8>() {
        ExistingKind::I8
    } else if view.is::<i16>() {
        ExistingKind::I16
    } else if view.is::<i32>() {
        ExistingKind::I32
    } else if view.is::<i64>() {
        ExistingKind::I64
    } else if view.is::<i128>() {
        ExistingKind::I128
    } else if view.is::<isize>() {
        ExistingKind::Isize
    } else if view.is::<u8>() {
        ExistingKind::U8
    } else if view.is::<u16>() {
        ExistingKind::U16
    } else if view.is::<u32>() {
        ExistingKind::U32
    } else if view.is::<u64>() {
        ExistingKind::U64
    } else if view.is::<u128>() {
        ExistingKind::U128
    } else if view.is::<usize>() {
        ExistingKind::Usize
    } else if view.is::<f32>() {
        ExistingKind::F32
    } else if view.is::<f64>() {
        ExistingKind::F64
    } else if view.is::<String>() {
        ExistingKind::String
    } else {
        ExistingKind::Unsupported(view.type_name())
    }
}

fn type_mismatch(name: &str, expected: &str, value: &ScriptValue) -> ScriptError {
    ScriptError::eval(format!(
        "type mismatch for variable '{name}': expected {expected}, got {}",
        value.type_name()
    ))
}

fn map_bb_error(name: &str, error: BlackboardError) -> ScriptError {
    ScriptError::eval(format!("failed to set variable '{name}': {error}"))
}

impl ScriptEnv for BlackboardEnv<'_> {
    fn get(&self, name: &str) -> Result<Option<ScriptValue>, ScriptError> {
        match self.blackboard.get_view(name) {
            Some(view) => view_to_script(view, name).map(Some),
            None => Ok(None),
        }
    }

    fn get_enum(&self, name: &str) -> Option<i64> {
        self.enums.and_then(|enums| enums.get(name))
    }

    fn call_function(
        &mut self,
        name: &str,
        args: &[ScriptValue],
    ) -> Option<Result<ScriptValue, ScriptError>> {
        self.functions
            .as_ref()
            .and_then(|functions| functions.call(name, args))
    }

    fn set(&mut self, name: &str, value: &ScriptValue) -> Result<(), ScriptError> {
        let Some(existing) = self.blackboard.get_view(name) else {
            return match value {
                ScriptValue::Int(number) => self.set_value(name, *number),
                ScriptValue::Double(number) => self.set_value(name, *number),
                ScriptValue::String(text) => self.set_value(name, text.clone()),
            };
        };
        let kind = existing_kind(existing);

        macro_rules! set_int {
            ($ty:ty) => {
                match value {
                    ScriptValue::Int(number) => {
                        let Some(converted) = <$ty>::try_from(*number).ok() else {
                            return Err(ScriptError::eval(format!(
                                "value {number} is out of range for variable '{name}' of type '{}'",
                                std::any::type_name::<$ty>()
                            )));
                        };
                        self.set_value(name, converted)
                    }
                    other => Err(type_mismatch(name, std::any::type_name::<$ty>(), other)),
                }
            };
        }

        match kind {
            ExistingKind::Bool => match value {
                ScriptValue::Int(0) => self.set_value(name, false),
                ScriptValue::Int(1) => self.set_value(name, true),
                other => Err(type_mismatch(name, "bool (assigned as 0 or 1)", other)),
            },
            ExistingKind::I8 => set_int!(i8),
            ExistingKind::I16 => set_int!(i16),
            ExistingKind::I32 => set_int!(i32),
            ExistingKind::I64 => set_int!(i64),
            ExistingKind::I128 => set_int!(i128),
            ExistingKind::Isize => set_int!(isize),
            ExistingKind::U8 => set_int!(u8),
            ExistingKind::U16 => set_int!(u16),
            ExistingKind::U32 => set_int!(u32),
            ExistingKind::U64 => set_int!(u64),
            ExistingKind::U128 => set_int!(u128),
            ExistingKind::Usize => set_int!(usize),
            ExistingKind::F32 => match value {
                ScriptValue::Int(number) => self.set_value(name, *number as f32),
                ScriptValue::Double(number) => self.set_value(name, *number as f32),
                other => Err(type_mismatch(name, "f32", other)),
            },
            ExistingKind::F64 => match value {
                ScriptValue::Int(number) => self.set_value(name, *number as f64),
                ScriptValue::Double(number) => self.set_value(name, *number),
                other => Err(type_mismatch(name, "f64", other)),
            },
            ExistingKind::String => match value {
                ScriptValue::String(text) => self.set_value(name, text.clone()),
                other => Err(type_mismatch(name, "String", other)),
            },
            ExistingKind::Unsupported(type_name) => Err(ScriptError::eval(format!(
                "variable '{name}' has unsupported type '{type_name}'"
            ))),
        }
    }
}

/// Blackboard adapter that keeps a mutable node context so script execution checkpoints can be
/// forwarded to the engine/observers while variables are read/written through guarded blackboard access.
pub(crate) struct NodeScriptEnv<'a> {
    ctx: &'a mut dyn NodeContext,
    enums: Option<&'a ScriptEnums>,
    functions: Option<std::sync::Arc<ScriptFunctions>>,
}

impl<'a> NodeScriptEnv<'a> {
    pub(crate) fn new(
        ctx: &'a mut dyn NodeContext,
        enums: Option<&'a ScriptEnums>,
        functions: Option<std::sync::Arc<ScriptFunctions>>,
    ) -> Self {
        Self {
            ctx,
            enums,
            functions,
        }
    }

    fn set_value<T>(&mut self, name: &str, value: T) -> Result<(), ScriptError>
    where
        T: Clone + Send + Sync + 'static,
    {
        self.ctx
            .blackboard_mut()
            .set(&Key::<T>::new(name.to_string()), value)
            .map_err(|error| map_bb_error(name, error))
    }
}

impl ScriptEnv for NodeScriptEnv<'_> {
    fn get(&self, name: &str) -> Result<Option<ScriptValue>, ScriptError> {
        match self.ctx.blackboard().get_view(name) {
            Some(view) => view_to_script(view, name).map(Some),
            None => Ok(None),
        }
    }

    fn get_enum(&self, name: &str) -> Option<i64> {
        self.enums.and_then(|enums| enums.get(name))
    }

    fn call_function(
        &mut self,
        name: &str,
        args: &[ScriptValue],
    ) -> Option<Result<ScriptValue, ScriptError>> {
        self.functions
            .as_ref()
            .and_then(|functions| functions.call(name, args))
    }

    fn script_breakpoint(
        &mut self,
        line: usize,
        column: Option<usize>,
    ) -> Result<(), ScriptError> {
        self.ctx
            .script_breakpoint(line, column)
            .map_err(|error| ScriptError::eval(error.to_string()))
    }

    fn set(&mut self, name: &str, value: &ScriptValue) -> Result<(), ScriptError> {
        let Some(existing) = self.ctx.blackboard().get_view(name) else {
            return match value {
                ScriptValue::Int(number) => self.set_value(name, *number),
                ScriptValue::Double(number) => self.set_value(name, *number),
                ScriptValue::String(text) => self.set_value(name, text.clone()),
            };
        };
        let kind = existing_kind(existing);

        macro_rules! set_int {
            ($ty:ty) => {
                match value {
                    ScriptValue::Int(number) => {
                        let Some(converted) = <$ty>::try_from(*number).ok() else {
                            return Err(ScriptError::eval(format!(
                                "value {number} is out of range for variable '{name}' of type '{}'",
                                std::any::type_name::<$ty>()
                            )));
                        };
                        self.set_value(name, converted)
                    }
                    other => Err(type_mismatch(name, std::any::type_name::<$ty>(), other)),
                }
            };
        }

        match kind {
            ExistingKind::Bool => match value {
                ScriptValue::Int(0) => self.set_value(name, false),
                ScriptValue::Int(1) => self.set_value(name, true),
                other => Err(type_mismatch(name, "bool (assigned as 0 or 1)", other)),
            },
            ExistingKind::I8 => set_int!(i8),
            ExistingKind::I16 => set_int!(i16),
            ExistingKind::I32 => set_int!(i32),
            ExistingKind::I64 => set_int!(i64),
            ExistingKind::I128 => set_int!(i128),
            ExistingKind::Isize => set_int!(isize),
            ExistingKind::U8 => set_int!(u8),
            ExistingKind::U16 => set_int!(u16),
            ExistingKind::U32 => set_int!(u32),
            ExistingKind::U64 => set_int!(u64),
            ExistingKind::U128 => set_int!(u128),
            ExistingKind::Usize => set_int!(usize),
            ExistingKind::F32 => match value {
                ScriptValue::Int(number) => self.set_value(name, *number as f32),
                ScriptValue::Double(number) => self.set_value(name, *number as f32),
                other => Err(type_mismatch(name, "f32", other)),
            },
            ExistingKind::F64 => match value {
                ScriptValue::Int(number) => self.set_value(name, *number as f64),
                ScriptValue::Double(number) => self.set_value(name, *number),
                other => Err(type_mismatch(name, "f64", other)),
            },
            ExistingKind::String => match value {
                ScriptValue::String(text) => self.set_value(name, text.clone()),
                other => Err(type_mismatch(name, "String", other)),
            },
            ExistingKind::Unsupported(type_name) => Err(ScriptError::eval(format!(
                "variable '{name}' has unsupported type '{type_name}'"
            ))),
        }
    }
}
