//! Typed blackboard: `String -> ValueView`, whose values can be any `Clone + Send + Sync + 'static` Rust type.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::canonical_key;
use crate::api::error::BlackboardError;
use crate::api::key::Key;
use crate::api::value::ValueView;

/// Blackboard entry: immutable value view + write sequence number and write time.
#[derive(Debug, Clone)]
struct Entry {
    view: ValueView,
    sequence_id: u64,
    timestamp: Instant,
}

/// Value read from the blackboard together with its last write metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamped<T> {
    pub value: T,
    pub sequence_id: u64,
    pub timestamp: Instant,
}

type ListenerCallback = Box<dyn FnMut(&str, Option<&ValueView>) + Send + 'static>;

struct ListenerEntry {
    /// `Some(key)` for entry-bound subscriptions (dropped when the entry is removed);
    /// `None` for blackboard-wide listeners.
    key: Option<String>,
    callback: Arc<Mutex<ListenerCallback>>,
}

#[derive(Default)]
struct ListenerStore {
    next_id: usize,
    listeners: BTreeMap<usize, ListenerEntry>,
}

/// Handle for a blackboard entry subscription; unsubscribes on drop or via [`BlackboardSubscription::unsubscribe`].
pub struct BlackboardSubscription {
    store: Arc<Mutex<ListenerStore>>,
    id: usize,
}

impl BlackboardSubscription {
    /// Unsubscribes (equivalent to dropping the handle).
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

/// Type-erased key-value store.
#[derive(Default)]
pub struct Blackboard {
    entries: HashMap<String, Entry>,
    next_sequence: u64,
    listeners: Arc<Mutex<ListenerStore>>,
}

impl Clone for Blackboard {
    /// Clones entries and write sequence numbers; subscription callbacks are not copied to the new instance.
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

    /// Subscribes to entry changes on the blackboard (writes, removals, copies).
    ///
    /// The callback is invoked synchronously on the writing thread with `(key, latest_value)`:
    /// `Some(view)` for a write/copy target, `None` for a removal; failed operations such as type
    /// mismatches do not trigger the callback. Blackboard-wide subscriptions are not bound to a
    /// single entry and survive removals.
    pub fn subscribe_entry<F>(&self, callback: F) -> BlackboardSubscription
    where
        F: FnMut(&str, Option<&ValueView>) + Send + 'static,
    {
        self.subscribe_listener(None, callback)
    }

    /// Subscribes to changes for a typed key: invokes the callback only when the name matches,
    /// passing `Some(&T)` (the written value has a matching type) or `None` (removal or the stored
    /// type does not match `Key<T>`).
    ///
    /// Matching upstream `subscribeToEntry`/`subscribeToInputPort`, the subscription is bound to
    /// the entry: `unset`/`remove`/`clear` drops it, and an entry re-created under the same name is
    /// not observed.
    pub fn subscribe_key<T, F>(&self, key: &Key<T>, mut callback: F) -> BlackboardSubscription
    where
        T: 'static,
        F: FnMut(Option<&T>) + Send + 'static,
    {
        let name = canonical_key(key.name()).to_string();
        let callback_key = name.clone();
        self.subscribe_listener(Some(name), move |changed_key, view| {
            if changed_key != callback_key {
                return;
            }
            callback(view.and_then(|view| view.downcast_ref::<T>()));
        })
    }

    fn subscribe_listener<F>(&self, key: Option<String>, callback: F) -> BlackboardSubscription
    where
        F: FnMut(&str, Option<&ValueView>) + Send + 'static,
    {
        let mut store = self.listeners.lock().unwrap_or_else(|err| err.into_inner());
        store.next_id += 1;
        let id = store.next_id;
        store.listeners.insert(
            id,
            ListenerEntry {
                key,
                callback: Arc::new(Mutex::new(Box::new(callback))),
            },
        );
        drop(store);
        BlackboardSubscription {
            store: Arc::clone(&self.listeners),
            id,
        }
    }

    fn notify_listeners(&self, key: &str) {
        let snapshot: Vec<Arc<Mutex<ListenerCallback>>> = {
            let store = self.listeners.lock().unwrap_or_else(|err| err.into_inner());
            store
                .listeners
                .values()
                .filter(|entry| {
                    entry
                        .key
                        .as_deref()
                        .is_none_or(|listener_key| listener_key == key)
                })
                .map(|entry| Arc::clone(&entry.callback))
                .collect()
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

    /// Notifies listeners about a removed entry, then drops subscriptions bound to that entry.
    fn notify_and_drop_key_subscriptions(&self, key: &str) {
        let bound_ids: Vec<usize> = {
            let store = self.listeners.lock().unwrap_or_else(|err| err.into_inner());
            store
                .listeners
                .iter()
                .filter(|(_, entry)| entry.key.as_deref() == Some(key))
                .map(|(id, _)| *id)
                .collect()
        };
        self.notify_listeners(key);
        if !bound_ids.is_empty() {
            let mut store = self.listeners.lock().unwrap_or_else(|err| err.into_inner());
            for id in bound_ids {
                store.listeners.remove(&id);
            }
        }
    }

    /// Reads and clones the value; returns `Ok(None)` if absent, or `TypeMismatch` on type mismatch.
    pub fn get<T>(&self, key: &Key<T>) -> Result<Option<T>, BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        let key_name = canonical_key(key.name());
        match self.entries.get(key_name) {
            None => Ok(None),
            Some(entry) => entry
                .view
                .downcast_ref::<T>()
                .map(|value| Some(value.clone()))
                .ok_or_else(|| BlackboardError::TypeMismatch {
                    key: key_name.to_string(),
                    expected: std::any::type_name::<T>(),
                    actual: entry.view.type_name(),
                }),
        }
    }

    /// Reads and clones the value together with its last write sequence number and timestamp.
    pub fn get_stamped<T>(&self, key: &Key<T>) -> Result<Option<Stamped<T>>, BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        let key_name = canonical_key(key.name());
        match self.entries.get(key_name) {
            None => Ok(None),
            Some(entry) => entry
                .view
                .downcast_ref::<T>()
                .map(|value| {
                    Some(Stamped {
                        value: value.clone(),
                        sequence_id: entry.sequence_id,
                        timestamp: entry.timestamp,
                    })
                })
                .ok_or_else(|| BlackboardError::TypeMismatch {
                    key: key_name.to_string(),
                    expected: std::any::type_name::<T>(),
                    actual: entry.view.type_name(),
                }),
        }
    }

    /// Writes a value; returns `TypeMismatch` without overwriting if the key already holds a different type.
    pub fn set<T>(&mut self, key: &Key<T>, value: T) -> Result<(), BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        self.set_view(key.name(), ValueView::new(value))
    }

    /// Writes a type-erased value; returns `TypeMismatch` without overwriting if the key already
    /// holds a different type.
    pub fn set_view(&mut self, key: &str, view: ValueView) -> Result<(), BlackboardError> {
        let key = canonical_key(key);
        if let Some(existing) = self.entries.get(key)
            && !existing.view.is_same_type(&view)
        {
            return Err(BlackboardError::TypeMismatch {
                key: key.to_string(),
                expected: view.type_name(),
                actual: existing.view.type_name(),
            });
        }
        let sequence_id = self.next_sequence_id();
        self.entries.insert(
            key.to_string(),
            Entry {
                view,
                sequence_id,
                timestamp: Instant::now(),
            },
        );
        self.notify_listeners(key);
        Ok(())
    }

    /// Removes and returns the old value; on type mismatch returns an error and leaves the entry in place.
    pub fn remove<T>(&mut self, key: &Key<T>) -> Result<Option<T>, BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        let key_name = canonical_key(key.name());
        if let Some(existing) = self.entries.get(key_name)
            && !existing.view.is::<T>()
        {
            return Err(BlackboardError::TypeMismatch {
                key: key_name.to_string(),
                expected: std::any::type_name::<T>(),
                actual: existing.view.type_name(),
            });
        }
        let removed = self
            .entries
            .remove(key_name)
            .and_then(|entry| entry.view.downcast_ref::<T>().cloned());
        if removed.is_some() {
            self.notify_and_drop_key_subscriptions(key_name);
        }
        Ok(removed)
    }

    /// Returns whether an entry with the given name exists.
    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(canonical_key(key))
    }

    /// Read-only value view.
    pub fn get_view(&self, key: &str) -> Option<&ValueView> {
        self.entries
            .get(canonical_key(key))
            .map(|entry| &entry.view)
    }

    /// Replaces the current contents with another blackboard's entries and sequence numbers (keeps subscribers and notifies affected keys).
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

    /// Sequence number of the entry's most recent write; returns `None` if the entry does not exist.
    ///
    /// Each successful `set` / `copy_entry` write is assigned a new globally increasing sequence number.
    pub fn sequence_id(&self, key: &str) -> Option<u64> {
        self.entries
            .get(canonical_key(key))
            .map(|entry| entry.sequence_id)
    }

    /// Removes an entry of any type; returns whether the entry existed.
    pub fn unset(&mut self, key: &str) -> bool {
        let key = canonical_key(key);
        let existed = self.entries.remove(key).is_some();
        if existed {
            self.notify_and_drop_key_subscriptions(key);
        }
        existed
    }

    /// Clears all entries and returns the removed entry names sorted by key; each entry triggers subscription callbacks (`None`).
    pub fn clear(&mut self) -> Vec<String> {
        let mut keys: Vec<String> = self.entries.drain().map(|(key, _)| key).collect();
        keys.sort();
        for key in &keys {
            self.notify_and_drop_key_subscriptions(key);
        }
        keys
    }

    /// Copies the value of `source`, including its type, to `target`.
    ///
    /// Returns `Ok(false)` if `source` does not exist; if `target` exists with a different type,
    /// returns `TypeMismatch` without modifying `target`.
    pub fn copy_entry(&mut self, source: &str, target: &str) -> Result<bool, BlackboardError> {
        let source = canonical_key(source);
        let target = canonical_key(target);
        let Some(source_view) = self.entries.get(source).map(|entry| entry.view.clone()) else {
            return Ok(false);
        };
        if let Some(existing) = self.entries.get(target)
            && !existing.view.is_same_type(&source_view)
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
                timestamp: Instant::now(),
            },
        );
        self.notify_listeners(target);
        Ok(true)
    }

    /// Returns all blackboard key names sorted by name.
    pub fn keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.entries.keys().cloned().collect();
        keys.sort();
        keys
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the blackboard is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Read-only snapshot sorted by key.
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

/// Read-only snapshot of the blackboard (sorted by key).
#[derive(Debug, Clone, Default)]
pub struct BlackboardSnapshot {
    pub entries: Vec<(String, ValueView)>,
}

impl BlackboardSnapshot {
    /// Looks up a value view by name.
    pub fn get(&self, key: &str) -> Option<&ValueView> {
        self.entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, view)| view)
    }

    /// Looks up a value and downcasts it to `T`; returns `None` if missing or of another type.
    pub fn get_as<T: 'static>(&self, key: &str) -> Option<&T> {
        self.get(key)?.downcast_ref::<T>()
    }
}
