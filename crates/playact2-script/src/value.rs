//! Script runtime value types.

/// Script expression evaluation result.
///
/// Booleans are represented as integers `0`/`1` (consistent with upstream script semantics).
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptValue {
    Int(i64),
    Double(f64),
    String(String),
}

impl ScriptValue {
    /// Converts to logical truthiness: non-zero numbers and non-empty strings are true; NaN is false.
    pub fn truthy(&self) -> bool {
        match self {
            ScriptValue::Int(value) => *value != 0,
            ScriptValue::Double(value) => *value != 0.0 && !value.is_nan(),
            ScriptValue::String(value) => !value.is_empty(),
        }
    }

    /// Script type name (`int` / `double` / `string`).
    pub fn type_name(&self) -> &'static str {
        match self {
            ScriptValue::Int(_) => "int",
            ScriptValue::Double(_) => "double",
            ScriptValue::String(_) => "string",
        }
    }

    /// Integer value; returns `None` for non-integers.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            ScriptValue::Int(value) => Some(*value),
            _ => None,
        }
    }

    /// Numeric value (integers are promoted to `f64` automatically); returns `None` for non-numbers.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            ScriptValue::Int(value) => Some(*value as f64),
            ScriptValue::Double(value) => Some(*value),
            ScriptValue::String(_) => None,
        }
    }

    /// String value; returns `None` for non-strings.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            ScriptValue::String(value) => Some(value),
            _ => None,
        }
    }
}
