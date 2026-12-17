//! 脚本运行时值类型。

/// 脚本表达式求值结果。
///
/// 布尔值以整型 `0`/`1` 表示（与上游脚本语义一致）。
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptValue {
    Int(i64),
    Double(f64),
    String(String),
}

impl ScriptValue {
    /// 转换为逻辑真值：非零数值、非空字符串为真；NaN 为假。
    pub fn truthy(&self) -> bool {
        match self {
            ScriptValue::Int(value) => *value != 0,
            ScriptValue::Double(value) => *value != 0.0 && !value.is_nan(),
            ScriptValue::String(value) => !value.is_empty(),
        }
    }

    /// 脚本类型名（`int` / `double` / `string`）。
    pub fn type_name(&self) -> &'static str {
        match self {
            ScriptValue::Int(_) => "int",
            ScriptValue::Double(_) => "double",
            ScriptValue::String(_) => "string",
        }
    }

    /// 整型值；非整型返回 `None`。
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            ScriptValue::Int(value) => Some(*value),
            _ => None,
        }
    }

    /// 数值（整型自动提升为 `f64`）；非数值返回 `None`。
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            ScriptValue::Int(value) => Some(*value as f64),
            ScriptValue::Double(value) => Some(*value),
            ScriptValue::String(_) => None,
        }
    }

    /// 字符串值；非字符串返回 `None`。
    pub fn as_str(&self) -> Option<&str> {
        match self {
            ScriptValue::String(value) => Some(value),
            _ => None,
        }
    }
}
