//! Script enum constant table (identifier -> integer value).

use std::collections::BTreeMap;

/// Script enum constant table: when a script encounters an identifier not bound as a variable, looks up its integer value by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptEnums {
    entries: BTreeMap<String, i64>,
}

impl ScriptEnums {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an enum constant (builder style).
    pub fn with_enum(mut self, name: impl Into<String>, value: i64) -> Self {
        self.insert(name, value);
        self
    }

    /// Adds or overwrites an enum constant.
    pub fn insert(&mut self, name: impl Into<String>, value: i64) {
        self.entries.insert(name.into(), value);
    }

    /// Looks up an enum value.
    pub fn get(&self, name: &str) -> Option<i64> {
        self.entries.get(name).copied()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Iterates over enum constants sorted by name.
    pub fn iter(&self) -> impl Iterator<Item = (&str, i64)> {
        self.entries
            .iter()
            .map(|(name, value)| (name.as_str(), *value))
    }
}

impl playact2::EnumTable for ScriptEnums {
    fn lookup(&self, name: &str) -> Option<i64> {
        self.get(name)
    }
}
