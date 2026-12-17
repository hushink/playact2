//! 类型化黑板：`String -> ValueView`，值域为任意 `Clone + Send + Sync + 'static` Rust 类型。

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex};

use crate::api::error::BlackboardError;
use crate::api::key::Key;
use crate::api::value::ValueView;

/// 黑板块目：不可变值视图 + 写入序号。
#[derive(Debug, Clone)]
struct Entry {
    view: ValueView,
    sequence_id: u64,
}

type ListenerCallback = Box<dyn FnMut(&str, Option<&ValueView>) + Send + 'static>;

#[derive(Default)]
struct ListenerStore {
    next_id: usize,
    listeners: BTreeMap<usize, Arc<Mutex<ListenerCallback>>>,
}

/// 黑板条目订阅句柄；Drop 或 [`BlackboardSubscription::unsubscribe`] 时取消订阅。
pub struct BlackboardSubscription {
    store: Arc<Mutex<ListenerStore>>,
    id: usize,
}

impl BlackboardSubscription {
    /// 取消订阅（等价于 drop）。
    pub fn unsubscribe(self) {}
}

impl Drop for BlackboardSubscription {
    fn drop(&mut self) {
        let mut store = self.store.lock().unwrap_or_else(|err| err.into_inner());
        store.listeners.remove(&self.id);
    }
}

impl fmt::Debug for BlackboardSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BlackboardSubscription")
            .field("id", &self.id)
            .finish()
    }
}

/// 类型擦除的键值存储。
#[derive(Default)]
pub struct Blackboard {
    entries: HashMap<String, Entry>,
    next_sequence: u64,
    listeners: Arc<Mutex<ListenerStore>>,
}

impl Clone for Blackboard {
    /// 克隆条目与写入序号；订阅回调不会复制到新实例。
    fn clone(&self) -> Self {
        Self {
            entries: self.entries.clone(),
            next_sequence: self.next_sequence,
            listeners: Arc::new(Mutex::new(ListenerStore::default())),
        }
    }
}

impl fmt::Debug for Blackboard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Blackboard")
            .field("entries", &self.entries)
            .field("next_sequence", &self.next_sequence)
            .finish()
    }
}

impl Blackboard {
    pub fn new() -> Self {
        Self::default()
    }

    /// 订阅黑板上的条目变更（写入/删除/复制）。
    ///
    /// 回调在写入线程同步调用，参数为 `(key, latest_value)`：写入/复制目标为 `Some(view)`，
    /// 删除为 `None`；类型不匹配等失败操作不触发回调。
    pub fn subscribe_entry<F>(&self, callback: F) -> BlackboardSubscription
    where
        F: FnMut(&str, Option<&ValueView>) + Send + 'static,
    {
        let mut store = self.listeners.lock().unwrap_or_else(|err| err.into_inner());
        store.next_id += 1;
        let id = store.next_id;
        store
            .listeners
            .insert(id, Arc::new(Mutex::new(Box::new(callback))));
        drop(store);
        BlackboardSubscription {
            store: Arc::clone(&self.listeners),
            id,
        }
    }

    /// 订阅指定类型化 key 的变更：仅当名称匹配时回调，传入 `Some(&T)`（写入值类型匹配）
    /// 或 `None`（删除或存储类型与 `Key<T>` 不匹配）。
    pub fn subscribe_key<T, F>(&self, key: &Key<T>, mut callback: F) -> BlackboardSubscription
    where
        T: 'static,
        F: FnMut(Option<&T>) + Send + 'static,
    {
        let name = key.name().to_string();
        self.subscribe_entry(move |changed_key, view| {
            if changed_key != name {
                return;
            }
            callback(view.and_then(|view| view.downcast_ref::<T>()));
        })
    }

    fn notify_listeners(&self, key: &str) {
        let snapshot: Vec<Arc<Mutex<ListenerCallback>>> = {
            let store = self.listeners.lock().unwrap_or_else(|err| err.into_inner());
            store.listeners.values().cloned().collect()
        };
        if snapshot.is_empty() {
            return;
        }
        let view = self.entries.get(key).map(|entry| &entry.view);
        for callback in snapshot {
            let mut callback = callback.lock().unwrap_or_else(|err| err.into_inner());
            callback(key, view);
        }
    }

    /// 读取并 clone 值；不存在返回 `Ok(None)`，类型不匹配返回 `TypeMismatch`。
    pub fn get<T>(&self, key: &Key<T>) -> Result<Option<T>, BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        match self.entries.get(key.name()) {
            None => Ok(None),
            Some(entry) => entry
                .view
                .downcast_ref::<T>()
                .map(|value| Some(value.clone()))
                .ok_or_else(|| BlackboardError::TypeMismatch {
                    key: key.name().to_string(),
                    expected: std::any::type_name::<T>(),
                    actual: entry.view.type_name(),
                }),
        }
    }

    /// 写入值；同名 key 已存不同类型时返回 `TypeMismatch` 且不覆盖。
    pub fn set<T>(&mut self, key: &Key<T>, value: T) -> Result<(), BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        if let Some(existing) = self.entries.get(key.name())
            && !existing.view.is::<T>()
        {
            return Err(BlackboardError::TypeMismatch {
                key: key.name().to_string(),
                expected: std::any::type_name::<T>(),
                actual: existing.view.type_name(),
            });
        }
        let sequence_id = self.next_sequence_id();
        self.entries.insert(
            key.name().to_string(),
            Entry {
                view: ValueView::new(value),
                sequence_id,
            },
        );
        self.notify_listeners(key.name());
        Ok(())
    }

    /// 删除并返回旧值；类型不匹配时返回错误且不移除。
    pub fn remove<T>(&mut self, key: &Key<T>) -> Result<Option<T>, BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        if let Some(existing) = self.entries.get(key.name())
            && !existing.view.is::<T>()
        {
            return Err(BlackboardError::TypeMismatch {
                key: key.name().to_string(),
                expected: std::any::type_name::<T>(),
                actual: existing.view.type_name(),
            });
        }
        let removed = self
            .entries
            .remove(key.name())
            .and_then(|entry| entry.view.downcast_ref::<T>().cloned());
        if removed.is_some() {
            self.notify_listeners(key.name());
        }
        Ok(removed)
    }

    /// 是否存在该名称的条目。
    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    /// 只读值视图。
    pub fn get_view(&self, key: &str) -> Option<&ValueView> {
        self.entries.get(key).map(|entry| &entry.view)
    }

    /// 用另一块黑板的条目与序列号替换当前内容（保留订阅者并通知受影响 key）。
    pub(crate) fn replace_entries_from(&mut self, source: &Blackboard) {
        let mut keys: Vec<String> = self.entries.keys().cloned().collect();
        keys.extend(source.entries.keys().cloned());
        keys.sort();
        keys.dedup();
        self.entries = source.entries.clone();
        self.next_sequence = self.next_sequence.max(source.next_sequence);
        for key in keys {
            self.notify_listeners(&key);
        }
    }

    /// 条目最近一次写入的序号；条目不存在返回 `None`。
    ///
    /// 每次 `set` / `copy_entry` 成功写入都会分配新的全局递增序号。
    pub fn sequence_id(&self, key: &str) -> Option<u64> {
        self.entries.get(key).map(|entry| entry.sequence_id)
    }

    /// 移除任意类型的条目；返回条目此前是否存在。
    pub fn unset(&mut self, key: &str) -> bool {
        let existed = self.entries.remove(key).is_some();
        if existed {
            self.notify_listeners(key);
        }
        existed
    }

    /// 清空全部条目并按 key 排序返回被移除的条目名；每个条目都会触发订阅回调（`None`）。
    pub fn clear(&mut self) -> Vec<String> {
        let mut keys: Vec<String> = self.entries.drain().map(|(key, _)| key).collect();
        keys.sort();
        for key in &keys {
            self.notify_listeners(key);
        }
        keys
    }

    /// 将 `source` 的值连同类型复制到 `target`。
    ///
    /// `source` 不存在返回 `Ok(false)`；`target` 已存在但类型不同返回
    /// `TypeMismatch` 且不修改 `target`。
    pub fn copy_entry(&mut self, source: &str, target: &str) -> Result<bool, BlackboardError> {
        let Some(source_view) = self.entries.get(source).map(|entry| entry.view.clone()) else {
            return Ok(false);
        };
        if let Some(existing) = self.entries.get(target)
            && existing.view.type_name() != source_view.type_name()
        {
            return Err(BlackboardError::TypeMismatch {
                key: target.to_string(),
                expected: existing.view.type_name(),
                actual: source_view.type_name(),
            });
        }
        let sequence_id = self.next_sequence_id();
        self.entries.insert(
            target.to_string(),
            Entry {
                view: source_view,
                sequence_id,
            },
        );
        self.notify_listeners(target);
        Ok(true)
    }

    /// 按名称排序返回全部黑板键名。
    pub fn keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.entries.keys().cloned().collect();
        keys.sort();
        keys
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
            .map(|(key, entry)| (key.clone(), entry.view.clone()))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        BlackboardSnapshot { entries }
    }

    fn next_sequence_id(&mut self) -> u64 {
        self.next_sequence += 1;
        self.next_sequence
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
