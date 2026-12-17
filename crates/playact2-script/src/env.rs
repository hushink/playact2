//! 脚本变量环境抽象与基于黑板（`Blackboard`）的适配器。

use playact2::{Blackboard, BlackboardChange, BlackboardError, Key, ValueView};

use crate::{ScriptEnums, ScriptError, ScriptFunctions, ScriptValue};

/// 脚本变量环境：按名称读写变量（对应黑板块/枚举表等宿主容器）。
pub trait ScriptEnv {
    /// 读取变量；不存在返回 `Ok(None)`。
    fn get(&self, name: &str) -> Result<Option<ScriptValue>, ScriptError>;

    /// 写入变量；已存在且类型不兼容时返回错误。
    fn set(&mut self, name: &str, value: &ScriptValue) -> Result<(), ScriptError>;

    /// 查找枚举常量值（变量不存在时使用）；默认无枚举表。
    fn get_enum(&self, _name: &str) -> Option<i64> {
        None
    }

    /// 调用环境自定义函数；返回 `None` 表示不存在（继续报告 unknown function）。
    /// 内置函数（`abs`/`min`/`max`/`int`/`double`/`string`）优先，未知函数名才回退到本方法。
    fn call_function(
        &mut self,
        _name: &str,
        _args: &[ScriptValue],
    ) -> Option<Result<ScriptValue, ScriptError>> {
        None
    }
}

/// 以 playact2 类型化黑板作为脚本变量环境。
///
/// 读取时支持 `bool`、各宽度整数、`f32`/`f64` 与 `String`；写入时保留已有条目的
/// 原生类型（例如 `i32` 仍写回 `i32`，越界报错），新条目按 `i64`/`f64`/`String` 创建；
/// 不支持自定义类型（读写均返回错误）。可选携带 [`ScriptEnums`] 作为只读常量表。
pub struct BlackboardEnv<'a> {
    blackboard: &'a mut Blackboard,
    enums: Option<&'a ScriptEnums>,
    functions: Option<std::sync::Arc<ScriptFunctions>>,
    changes: Vec<BlackboardChange>,
}

impl<'a> BlackboardEnv<'a> {
    pub fn new(blackboard: &'a mut Blackboard) -> Self {
        Self {
            blackboard,
            enums: None,
            functions: None,
            changes: Vec::new(),
        }
    }

    /// 携带枚举常量表的黑板环境。
    pub fn with_enums(blackboard: &'a mut Blackboard, enums: &'a ScriptEnums) -> Self {
        Self {
            blackboard,
            enums: Some(enums),
            functions: None,
            changes: Vec::new(),
        }
    }

    /// 绑定共享自定义函数表（内置函数名优先）。
    pub fn with_functions(mut self, functions: std::sync::Arc<ScriptFunctions>) -> Self {
        self.functions = Some(functions);
        self
    }

    /// 取出并清空本次环境求值期间记录的黑板写入变更。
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
        if let Some(view) = self.blackboard.get_view(name).cloned() {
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
