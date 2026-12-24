//! Multi-tree monitor registry: one independent [`Monitor`] per named tree.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::monitor::{Monitor, MonitorObserver};

/// Registry of named per-tree [`Monitor`]s for observing multiple trees without node-id collisions.
///
/// Each tree gets its own monitor state, blackboard mirror, control state, recording, and event
/// stream; [`MultiMonitor::observer`] returns an observer whose events and snapshots stay scoped
/// to that tree. `MultiMonitor` is cloneable and cheap to share.
#[derive(Clone, Default)]
pub struct MultiMonitor {
    trees: Arc<Mutex<BTreeMap<String, Monitor>>>,
}

impl MultiMonitor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the monitor registered for `name`, creating a default monitor if absent.
    pub fn add_tree(&self, name: impl Into<String>) -> Monitor {
        let name = name.into();
        let mut trees = self.trees.lock().unwrap();
        if let Some(monitor) = trees.get(&name) {
            return monitor.clone();
        }
        let monitor = Monitor::new();
        trees.insert(name, monitor.clone());
        monitor
    }

    /// Registers `monitor` for `name`, returning the previously registered monitor (if any).
    pub fn insert_tree(&self, name: impl Into<String>, monitor: Monitor) -> Option<Monitor> {
        self.trees.lock().unwrap().insert(name.into(), monitor)
    }

    /// Returns the monitor registered for `name`.
    pub fn monitor(&self, name: &str) -> Option<Monitor> {
        self.trees.lock().unwrap().get(name).cloned()
    }

    /// Returns a synchronous observer scoped to the monitor registered for `name`.
    pub fn observer(&self, name: &str) -> Option<MonitorObserver> {
        self.monitor(name).map(|monitor| monitor.observer())
    }

    /// Removes and returns the monitor registered for `name`.
    pub fn remove_tree(&self, name: &str) -> Option<Monitor> {
        self.trees.lock().unwrap().remove(name)
    }

    /// Registered tree names in sorted order.
    pub fn tree_names(&self) -> Vec<String> {
        self.trees.lock().unwrap().keys().cloned().collect()
    }
}
