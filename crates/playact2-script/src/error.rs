//! 脚本错误类型。

use std::fmt;

/// 脚本解析或执行错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptError {
    /// 词法/语法错误（含复杂度限制）。
    Parse(String),
    /// 求值/变量/类型错误。
    Eval(String),
}

impl ScriptError {
    pub(crate) fn parse(message: impl Into<String>) -> Self {
        Self::Parse(message.into())
    }

    pub(crate) fn eval(message: impl Into<String>) -> Self {
        Self::Eval(message.into())
    }
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScriptError::Parse(message) => write!(f, "parse error: {message}"),
            ScriptError::Eval(message) => write!(f, "eval error: {message}"),
        }
    }
}

impl std::error::Error for ScriptError {}
