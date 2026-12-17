//! 脚本枚举常量表（标识符 → 整数值）。

use std::collections::BTreeMap;

/// 脚本枚举常量表：脚本中遇到未绑定为变量的标识符时，按名称查找整数值。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptEnums {
    entries: BTreeMap<String, i64>,
}

impl ScriptEnums {
    pub fn new() -> Self {
        Self::default()
    }

    /// 链式添加一个枚举常量。
    pub fn with_enum(mut self, name: impl Into<String>, value: i64) -> Self {
        self.insert(name, value);
        self
    }

    /// 添加/覆盖枚举常量。
    pub fn insert(&mut self, name: impl Into<String>, value: i64) {
        self.entries.insert(name.into(), value);
    }

    /// 查找枚举值。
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

    /// 按名称排序遍历枚举常量。
    pub fn iter(&self) -> impl Iterator<Item = (&str, i64)> {
        self.entries
            .iter()
            .map(|(name, value)| (name.as_str(), *value))
    }
}
