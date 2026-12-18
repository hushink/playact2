//! Shareable host custom function table (for `BlackboardEnv` and script nodes).

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use crate::{ScriptError, ScriptValue};

type ScriptFunction = Arc<dyn Fn(&[ScriptValue]) -> Result<ScriptValue, ScriptError> + Send + Sync>;

/// Shared function table; built-in function names take precedence, and only unknown function names consult the table (re-registering the same name overwrites the old function).
#[derive(Clone, Default)]
pub struct ScriptFunctions {
    functions: HashMap<String, ScriptFunction>,
}

impl fmt::Debug for ScriptFunctions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScriptFunctions")
            .field("len", &self.functions.len())
            .finish()
    }
}

impl ScriptFunctions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers (or replaces) a custom function.
    pub fn with_function<F>(mut self, name: impl Into<String>, function: F) -> Self
    where
        F: Fn(&[ScriptValue]) -> Result<ScriptValue, ScriptError> + Send + Sync + 'static,
    {
        self.functions.insert(name.into(), Arc::new(function));
        self
    }

    pub fn contains(&self, name: &str) -> bool {
        self.functions.contains_key(name)
    }

    pub fn len(&self) -> usize {
        self.functions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.functions.is_empty()
    }

    pub fn call(
        &self,
        name: &str,
        args: &[ScriptValue],
    ) -> Option<Result<ScriptValue, ScriptError>> {
        self.functions.get(name).map(|function| function(args))
    }
}
