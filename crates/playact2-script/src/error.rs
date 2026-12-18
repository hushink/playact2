//! Script error types.

use std::fmt;

/// Script parse or execution error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptError {
    /// Lexical/syntax error (including complexity limits).
    Parse(String),
    /// Evaluation/variable/type error.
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
