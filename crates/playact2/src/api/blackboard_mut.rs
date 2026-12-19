//! Guarded mutable access to a [`Blackboard`] that emits `ObserverEvent::BlackboardChanged` on every successful write.

use std::ops::Deref;
use std::time::Instant;

use super::blackboard::Blackboard;
use super::canonical_key;
use super::clock::Clock;
use super::error::BlackboardError;
use super::key::Key;
use super::observer::{BlackboardChange, EventMeta, Observer, ObserverEvent};
use super::value::ValueView;

struct BlackboardEmitter<'a> {
    observers: &'a mut [Box<dyn Observer>],
    clock: &'a dyn Clock,
    started_at: Instant,
}

/// Mutable blackboard guard: read methods are available through `Deref`, while all mutations must go
/// through the methods here so that observers receive exactly one `BlackboardChanged` event per successful write.
pub struct BlackboardMut<'a> {
    blackboard: &'a mut Blackboard,
    emitter: Option<BlackboardEmitter<'a>>,
}

impl<'a> BlackboardMut<'a> {
    /// Creates a guard that notifies `observers` with events stamped from `clock` / `started_at`.
    pub fn tracked(
        blackboard: &'a mut Blackboard,
        observers: &'a mut [Box<dyn Observer>],
        clock: &'a dyn Clock,
        started_at: Instant,
    ) -> Self {
        Self {
            blackboard,
            emitter: Some(BlackboardEmitter {
                observers,
                clock,
                started_at,
            }),
        }
    }

    /// Creates a guard that performs no observer notification (for standalone blackboards and test contexts).
    pub fn untracked(blackboard: &'a mut Blackboard) -> Self {
        Self {
            blackboard,
            emitter: None,
        }
    }

    fn has_observers(&self) -> bool {
        self.emitter
            .as_ref()
            .is_some_and(|emitter| !emitter.observers.is_empty())
    }

    fn emit(&mut self, change: BlackboardChange) {
        let Some(emitter) = self.emitter.as_mut() else {
            return;
        };
        if emitter.observers.is_empty() {
            return;
        }
        let timestamp = emitter.clock.now();
        let meta = EventMeta {
            timestamp,
            elapsed: timestamp.saturating_duration_since(emitter.started_at),
            tick_duration: None,
        };
        let event = ObserverEvent::BlackboardChanged(change);
        for observer in emitter.observers.iter_mut() {
            observer.on_event_with_meta(&event, &meta);
        }
    }

    fn notify_written(&mut self, key: &str) {
        if !self.has_observers() {
            return;
        }
        let canonical = canonical_key(key).to_string();
        let Some(view) = self.blackboard.get_view(&canonical).cloned() else {
            return;
        };
        self.emit(BlackboardChange::written(canonical, view));
    }

    /// Writes a value; emits one `BlackboardChanged(Written)` event on success.
    pub fn set<T>(&mut self, key: &Key<T>, value: T) -> Result<(), BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        self.blackboard.set(key, value)?;
        self.notify_written(key.name());
        Ok(())
    }

    /// Writes a type-erased value; emits one `BlackboardChanged(Written)` event on success.
    pub fn set_view(&mut self, key: &str, view: ValueView) -> Result<(), BlackboardError> {
        self.blackboard.set_view(key, view)?;
        self.notify_written(key);
        Ok(())
    }

    /// Removes and returns the old value; emits one `BlackboardChanged(Removed)` event when an entry was removed.
    pub fn remove<T>(&mut self, key: &Key<T>) -> Result<Option<T>, BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        let removed = self.blackboard.remove(key)?;
        if removed.is_some() {
            let canonical = canonical_key(key.name()).to_string();
            self.emit(BlackboardChange::removed(canonical));
        }
        Ok(removed)
    }

    /// Removes an entry of any type; emits one `BlackboardChanged(Removed)` event when the entry existed.
    pub fn unset(&mut self, key: &str) -> bool {
        let existed = self.blackboard.unset(key);
        if existed {
            let canonical = canonical_key(key).to_string();
            self.emit(BlackboardChange::removed(canonical));
        }
        existed
    }

    /// Clears all entries and emits `BlackboardChanged(Removed)` per entry in sorted key order.
    pub fn clear(&mut self) -> Vec<String> {
        let keys = self.blackboard.clear();
        for key in &keys {
            self.emit(BlackboardChange::removed(key.clone()));
        }
        keys
    }

    /// Copies the value of `source` to `target`; emits one `BlackboardChanged(Written)` event when copied.
    pub fn copy_entry(&mut self, source: &str, target: &str) -> Result<bool, BlackboardError> {
        let copied = self.blackboard.copy_entry(source, target)?;
        if copied {
            self.notify_written(target);
        }
        Ok(copied)
    }

    /// Replaces the contents with a backup and emits removals for missing keys, then writes for every backup entry.
    pub(crate) fn replace_entries_from(&mut self, source: &Blackboard) {
        let before_keys = self.blackboard.keys();
        self.blackboard.replace_entries_from(source);
        for key in before_keys {
            if !source.contains(&key) {
                self.emit(BlackboardChange::removed(key));
            }
        }
        for (key, view) in source.snapshot().entries {
            self.emit(BlackboardChange::written(key, view));
        }
    }
}

impl Deref for BlackboardMut<'_> {
    type Target = Blackboard;

    fn deref(&self) -> &Blackboard {
        self.blackboard
    }
}
