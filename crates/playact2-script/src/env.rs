//! 脚本变量环境抽象与基于黑板（`Blackboard`）的适配器。

use playact2::{Blackboard, BlackboardError, Key, ValueView};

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
}

impl<'a> BlackboardEnv<'a> {
    pub fn new(blackboard: &'a mut Blackboard) -> Self {
        Self {
            blackboard,
            enums: None,
            functions: None,
        }
    }

    /// 携带枚举常量表的黑板环境。
    pub fn with_enums(blackboard: &'a mut Blackboard, enums: &'a ScriptEnums) -> Self {
        Self {
            blackboard,
            enums: Some(enums),
            functions: None,
        }
    }

    /// 绑定共享自定义函数表（内置函数名优先）。
    pub fn with_functions(mut self, functions: std::sync::Arc<ScriptFunctions>) -> Self {
        self.functions = Some(functions);
        self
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
    read_int!(i8, i16, i32, i64, u8, u16, u32, u64);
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
    U8,
    U16,
    U32,
    U64,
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
    } else if view.is::<u8>() {
        ExistingKind::U8
    } else if view.is::<u16>() {
        ExistingKind::U16
    } else if view.is::<u32>() {
        ExistingKind::U32
    } else if view.is::<u64>() {
        ExistingKind::U64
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
            let result = match value {
                ScriptValue::Int(number) => self
                    .blackboard
                    .set(&Key::<i64>::new(name.to_string()), *number),
                ScriptValue::Double(number) => self
                    .blackboard
                    .set(&Key::<f64>::new(name.to_string()), *number),
                ScriptValue::String(text) => self
                    .blackboard
                    .set(&Key::<String>::new(name.to_string()), text.clone()),
            };
            return result.map_err(|error| map_bb_error(name, error));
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
                        self.blackboard
                            .set(&Key::<$ty>::new(name.to_string()), converted)
                            .map_err(|error| map_bb_error(name, error))
                    }
                    other => Err(type_mismatch(name, std::any::type_name::<$ty>(), other)),
                }
            };
        }

        match kind {
            ExistingKind::Bool => match value {
                ScriptValue::Int(0) => self
                    .blackboard
                    .set(&Key::<bool>::new(name.to_string()), false)
                    .map_err(|error| map_bb_error(name, error)),
                ScriptValue::Int(1) => self
                    .blackboard
                    .set(&Key::<bool>::new(name.to_string()), true)
                    .map_err(|error| map_bb_error(name, error)),
                other => Err(type_mismatch(name, "bool (assigned as 0 or 1)", other)),
            },
            ExistingKind::I8 => set_int!(i8),
            ExistingKind::I16 => set_int!(i16),
            ExistingKind::I32 => set_int!(i32),
            ExistingKind::I64 => set_int!(i64),
            ExistingKind::U8 => set_int!(u8),
            ExistingKind::U16 => set_int!(u16),
            ExistingKind::U32 => set_int!(u32),
            ExistingKind::U64 => set_int!(u64),
            ExistingKind::F32 => match value {
                ScriptValue::Int(number) => self
                    .blackboard
                    .set(&Key::<f32>::new(name.to_string()), *number as f32)
                    .map_err(|error| map_bb_error(name, error)),
                ScriptValue::Double(number) => self
                    .blackboard
                    .set(&Key::<f32>::new(name.to_string()), *number as f32)
                    .map_err(|error| map_bb_error(name, error)),
                other => Err(type_mismatch(name, "f32", other)),
            },
            ExistingKind::F64 => match value {
                ScriptValue::Int(number) => self
                    .blackboard
                    .set(&Key::<f64>::new(name.to_string()), *number as f64)
                    .map_err(|error| map_bb_error(name, error)),
                ScriptValue::Double(number) => self
                    .blackboard
                    .set(&Key::<f64>::new(name.to_string()), *number)
                    .map_err(|error| map_bb_error(name, error)),
                other => Err(type_mismatch(name, "f64", other)),
            },
            ExistingKind::String => match value {
                ScriptValue::String(text) => self
                    .blackboard
                    .set(&Key::<String>::new(name.to_string()), text.clone())
                    .map_err(|error| map_bb_error(name, error)),
                other => Err(type_mismatch(name, "String", other)),
            },
            ExistingKind::Unsupported(type_name) => Err(ScriptError::eval(format!(
                "variable '{name}' has unsupported type '{type_name}'"
            ))),
        }
    }
}
