//! 类型化黑板：`String -> ValueView`，值域为任意 `Clone + Send + Sync + 'static` Rust 类型。

use std::collections::HashMap;

use crate::api::error::BlackboardError;
use crate::api::key::Key;
use crate::api::value::ValueView;

/// 类型擦除的键值存储。
#[derive(Debug, Default)]
pub struct Blackboard {
    entries: HashMap<String, ValueView>,
}

impl Blackboard {
    pub fn new() -> Self {
        Self::default()
    }

    /// 读取并 clone 值；不存在返回 `Ok(None)`，类型不匹配返回 `TypeMismatch`。
    pub fn get<T>(&self, key: &Key<T>) -> Result<Option<T>, BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        match self.entries.get(key.name()) {
            None => Ok(None),
            Some(view) => view
                .downcast_ref::<T>()
                .map(|value| Some(value.clone()))
                .ok_or_else(|| BlackboardError::TypeMismatch {
                    key: key.name().to_string(),
                    expected: std::any::type_name::<T>(),
                    actual: view.type_name(),
                }),
        }
    }

    /// 写入值；同名 key 已存不同类型时返回 `TypeMismatch` 且不覆盖。
    pub fn set<T>(&mut self, key: &Key<T>, value: T) -> Result<(), BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        if let Some(existing) = self.entries.get(key.name())
            && !existing.is::<T>()
        {
            return Err(BlackboardError::TypeMismatch {
                key: key.name().to_string(),
                expected: std::any::type_name::<T>(),
                actual: existing.type_name(),
            });
        }
        self.entries
            .insert(key.name().to_string(), ValueView::new(value));
        Ok(())
    }

    /// 删除并返回旧值；类型不匹配时返回错误且不移除。
    pub fn remove<T>(&mut self, key: &Key<T>) -> Result<Option<T>, BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        if let Some(existing) = self.entries.get(key.name())
            && !existing.is::<T>()
        {
            return Err(BlackboardError::TypeMismatch {
                key: key.name().to_string(),
                expected: std::any::type_name::<T>(),
                actual: existing.type_name(),
            });
        }
        Ok(self
            .entries
            .remove(key.name())
            .and_then(|view| view.downcast_ref::<T>().cloned()))
    }

    /// 是否存在该名称的条目。
    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    /// 只读值视图。
    pub fn get_view(&self, key: &str) -> Option<&ValueView> {
        self.entries.get(key)
    }

    /// 条目数量。
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 按 key 排序的只读快照。
    pub fn snapshot(&self) -> BlackboardSnapshot {
        let mut entries: Vec<(String, ValueView)> = self
            .entries
            .iter()
            .map(|(key, view)| (key.clone(), view.clone()))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        BlackboardSnapshot { entries }
    }
}

/// 黑板的只读快照（按 key 排序）。
#[derive(Debug, Clone, Default)]
pub struct BlackboardSnapshot {
    pub entries: Vec<(String, ValueView)>,
}

impl BlackboardSnapshot {
    /// 按名称查找值视图。
    pub fn get(&self, key: &str) -> Option<&ValueView> {
        self.entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, view)| view)
    }
}
