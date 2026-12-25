//! Behavior tree instances and the public runtime entry points.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::api::{
    Blackboard, BlackboardError, BlackboardMut, BlackboardSnapshot, BuildError, Clock, Error,
    EventMeta, Executor, Guard, GuardId, Hook, HookId, Key, LoaderError, NodeDef, NodeDefKind,
    NodeId, NodeKind, NodeMetadataSnapshot, NodeSnapshot, NodeState, NodeStateChange, Observer,
    ObserverEvent, ObserverId, PortValueDef, ResolvedPortValue, StatusSubscription,
    TickMonitorInfo, TreeDefinition, TreeMetadataSnapshot, TreePortValuesSnapshot, TreeSnapshot,
    WakeUpSignal,
};
use crate::runtime::engine::{
    PortValueCollector, Runtime, Slot, emit_with_meta, execute_tick, halt_node,
};

/// A built behavior tree runtime.
pub struct Tree {
    pub(crate) slots: Vec<Slot>,
    pub(crate) root: NodeId,
    pub(crate) blackboard: Blackboard,
    pub(crate) observers: Vec<Box<dyn Observer>>,
    pub(crate) observer_ids: Vec<Option<ObserverId>>,
    pub(crate) next_observer_id: u64,
    pub(crate) next_guard_id: u64,
    pub(crate) next_hook_id: u64,
    pub(crate) next_subscription_id: u64,
    pub(crate) clock: Box<dyn Clock>,
    pub(crate) executor: Box<dyn Executor>,
    pub(crate) tick_seq: u64,
    pub(crate) started_at: Instant,
    pub(crate) last_tick_duration: Option<Duration>,
    pub(crate) wake_up: WakeUpSignal,
    pub(crate) tree_id: Option<String>,
}

type NodeStatusCallback = Box<dyn FnMut(&NodeStateChange, &EventMeta) + 'static>;

struct NodeStatusObserver {
    node: NodeId,
    active: Arc<AtomicBool>,
    callback: Rc<RefCell<Option<NodeStatusCallback>>>,
}

impl Observer for NodeStatusObserver {
    fn on_event(&mut self, _event: &ObserverEvent) {
        unreachable!("engine emits metadata-aware events")
    }

    fn on_event_with_meta(&mut self, event: &ObserverEvent, meta: &EventMeta) {
        if !self.active.load(Ordering::SeqCst) {
            return;
        }
        if let ObserverEvent::NodeStateChanged(change) = event
            && change.node == self.node
        {
            // Take the callback out and release the RefCell borrow so callbacks can cancel/drop their own subscription without a re-entrant borrow panic.
            let Some(mut callback) = self.callback.borrow_mut().take() else {
                return;
            };
            callback(change, meta);
            if self.active.load(Ordering::SeqCst) {
                let mut slot = self.callback.borrow_mut();
                if slot.is_none() {
                    *slot = Some(callback);
                }
            }
        }
    }

    fn is_alive(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }
}

impl Tree {
    fn ensure_node_exists(&self, node: NodeId) -> Result<(), Error> {
        let idx = node.raw() as usize;
        if idx >= self.slots.len() || self.slots[idx].node.is_none() {
            return Err(BuildError::new(format!("unknown node id {}", node.raw())).into());
        }
        Ok(())
    }

    /// Duration of the root tick in the most recent `tick_once` (from the injected clock).
    pub fn last_tick_duration(&self) -> Option<Duration> {
        self.last_tick_duration
    }

    /// Root node id.
    pub fn root_id(&self) -> NodeId {
        self.root
    }

    /// Tree definition ID when the tree was built via `Factory::instantiate_tree`.
    pub fn tree_id(&self) -> Option<&str> {
        self.tree_id.as_deref()
    }

    /// Reconstructs a `TreeDefinition` from the runtime tree; registration metadata comes from
    /// `Factory::instantiate_tree` or `NodeBuilder`/combinator helpers (name plus recorded ports).
    ///
    /// With `add_metadata`, adds `_uid` to every node and `_fullpath` to `SubTree` boundaries.
    pub fn to_tree_definition(&self, add_metadata: bool) -> Result<TreeDefinition, LoaderError> {
        let root = self.slot_to_def(self.root, add_metadata)?;
        let id = self.tree_id.clone().ok_or_else(|| {
            LoaderError::new(
                "tree has no stored tree ID; call TreeBuilder::named(...) (registration metadata is recorded by NodeBuilder helpers) or build via Factory::instantiate_tree",
            )
        })?;
        Ok(TreeDefinition::new(id, root))
    }

    fn slot_to_def(&self, id: NodeId, add_metadata: bool) -> Result<NodeDef, LoaderError> {
        let slot = &self.slots[id.raw() as usize];
        let Some(registration_name) = &slot.registration_name else {
            return Err(LoaderError::new(format!(
                "node '{}' was built without registration metadata; build trees via Factory::instantiate_tree",
                slot.full_path
            )));
        };
        let mut ports = slot.ports.clone();
        if add_metadata {
            ports.push(PortValueDef {
                port: "_uid".to_string(),
                value: id.raw().to_string(),
            });
            if registration_name == "SubTree" {
                ports.push(PortValueDef {
                    port: "_fullpath".to_string(),
                    value: slot.full_path.clone(),
                });
            }
        }
        let mut children = Vec::with_capacity(slot.children.len());
        for child in &slot.children {
            children.push(self.slot_to_def(*child, add_metadata)?);
        }
        Ok(NodeDef {
            kind: NodeDefKind::Node {
                registration_name: registration_name.clone(),
            },
            instance_name: Some(slot.name.clone()),
            ports,
            children,
        })
    }

    /// Adds an observer at runtime: starting with the next event, it receives events synchronously alongside observers injected at build time;
    /// the returned [`ObserverId`] can be used with [`Tree::remove_observer`].
    pub fn add_observer(&mut self, mut observer: Box<dyn Observer>) -> ObserverId {
        self.prune_inactive_observers();
        let snapshot = self.tree_snapshot();
        let metadata = self.tree_metadata_snapshot();
        let blackboard = self.blackboard_snapshot();
        observer.on_tree_snapshot(&snapshot);
        observer.on_tree_structure(&metadata);
        observer.on_blackboard_snapshot(&blackboard);
        let id = ObserverId::new(self.next_observer_id);
        self.next_observer_id += 1;
        self.observers.push(observer);
        self.observer_ids.push(Some(id));
        id
    }

    /// Subscribes to status changes of the specified node; the callback receives the change and event metadata.
    /// Returns a handle; the callback stops after `cancel()` or `Drop`.
    pub fn subscribe_status_change<F>(
        &mut self,
        node: NodeId,
        callback: F,
    ) -> Result<StatusSubscription, Error>
    where
        F: FnMut(&NodeStateChange, &EventMeta) + 'static,
    {
        self.ensure_node_exists(node)?;
        self.prune_inactive_observers();
        let id = self.next_subscription_id;
        self.next_subscription_id += 1;
        let active = Arc::new(AtomicBool::new(true));
        let callback: Rc<RefCell<Option<NodeStatusCallback>>> =
            Rc::new(RefCell::new(Some(Box::new(callback))));
        let clear_slot = Rc::clone(&callback);
        let clear: Rc<dyn Fn()> = Rc::new(move || {
            *clear_slot.borrow_mut() = None;
        });
        self.observers.push(Box::new(NodeStatusObserver {
            node,
            active: Arc::clone(&active),
            callback,
        }));
        self.observer_ids.push(None);
        Ok(StatusSubscription::new(id, active, clear))
    }

    fn prune_inactive_observers(&mut self) {
        if self.observers.len() != self.observer_ids.len() {
            return;
        }
        let observers = std::mem::take(&mut self.observers);
        let ids = std::mem::take(&mut self.observer_ids);
        for (observer, id) in observers.into_iter().zip(ids) {
            if observer.is_alive() {
                self.observers.push(observer);
                self.observer_ids.push(id);
            }
        }
    }

    /// Sets (or replaces) a node's tick monitor callback; called only after the node's `tick()` returns successfully.
    pub fn set_tick_monitor_callback<F>(&mut self, node: NodeId, callback: F) -> Result<(), Error>
    where
        F: FnMut(&TickMonitorInfo) + 'static,
    {
        self.ensure_node_exists(node)?;
        self.slots[node.raw() as usize].tick_monitor = Some(Box::new(callback));
        Ok(())
    }

    /// Clears the node's tick monitor callback; returns whether one was previously set.
    pub fn clear_tick_monitor_callback(&mut self, node: NodeId) -> Result<bool, Error> {
        self.ensure_node_exists(node)?;
        Ok(self.slots[node.raw() as usize]
            .tick_monitor
            .take()
            .is_some())
    }

    /// Removes an observer added at runtime; returns whether it existed and was removed (observers injected at build time cannot be removed this way).
    pub fn remove_observer(&mut self, id: ObserverId) -> bool {
        let Some(index) = self
            .observer_ids
            .iter()
            .position(|entry| *entry == Some(id))
        else {
            return false;
        };
        self.observers.remove(index);
        self.observer_ids.remove(index);
        true
    }

    /// Total number of nodes.
    pub fn node_count(&self) -> usize {
        self.slots.len()
    }

    /// Current tick sequence number (incremented on each `tick_once`, starting from 0).
    pub fn tick_seq(&self) -> u64 {
        self.tick_seq
    }

    /// Looks up a node id by full path.
    /// Node ids whose full path matches `wildcard_filter` (`*` any sequence, `?` any single char), in slot order.
    pub fn nodes_by_path(&self, wildcard_filter: &str) -> Vec<NodeId> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| crate::api::wildcard_match(wildcard_filter, &slot.full_path))
            .map(|(index, _)| NodeId::new(index as u32))
            .collect()
    }

    /// Node ids whose kind equals `kind`, in slot order.
    pub fn nodes_by_kind(&self, kind: NodeKind) -> Vec<NodeId> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.kind == kind)
            .map(|(index, _)| NodeId::new(index as u32))
            .collect()
    }

    /// Node ids whose snapshot matches `predicate`, in slot order.
    pub fn nodes_where<F>(&self, mut predicate: F) -> Vec<NodeId>
    where
        F: FnMut(&NodeSnapshot) -> bool,
    {
        self.tree_snapshot()
            .nodes
            .iter()
            .filter(|node| predicate(node))
            .map(|node| node.id)
            .collect()
    }

    pub fn node_id(&self, full_path: &str) -> Option<NodeId> {
        self.slots
            .iter()
            .position(|slot| slot.full_path == full_path)
            .map(|index| NodeId::new(index as u32))
    }

    /// Current state of the node.
    pub fn state(&self, id: NodeId) -> NodeState {
        self.slots[id.raw() as usize].state
    }

    /// Checked version of [`Tree::state`]: returns `None` if the `NodeId` is out of bounds.
    pub fn try_state(&self, id: NodeId) -> Option<NodeState> {
        self.slots.get(id.raw() as usize).map(|slot| slot.state)
    }

    /// Full path of the node.
    pub fn full_path(&self, id: NodeId) -> &str {
        &self.slots[id.raw() as usize].full_path
    }

    /// Checked version of [`Tree::full_path`]: returns `None` if the `NodeId` is out of bounds.
    pub fn try_full_path(&self, id: NodeId) -> Option<&str> {
        self.slots
            .get(id.raw() as usize)
            .map(|slot| slot.full_path.as_str())
    }

    /// Clears all blackboard entries, emits a `BlackboardChanged(Removed)` event for each entry in sorted key order,
    /// and returns the removed keys.
    pub fn clear_blackboard(&mut self) -> Vec<String> {
        self.blackboard_mut().clear()
    }

    /// Read-only access to the blackboard.
    pub fn blackboard(&self) -> &Blackboard {
        &self.blackboard
    }

    /// Mutable blackboard guard (external code injects inputs before ticking and reads outputs after ticking).
    /// Every successful mutation emits one `BlackboardChanged` observer event.
    pub fn blackboard_mut(&mut self) -> BlackboardMut<'_> {
        BlackboardMut::tracked(
            &mut self.blackboard,
            &mut self.observers,
            self.clock.as_ref(),
            self.started_at,
        )
    }

    /// Backs up the blackboard (entries and write sequence numbers; subscription callbacks are not copied).
    pub fn blackboard_backup(&self) -> Blackboard {
        self.blackboard.clone()
    }

    /// Restores the blackboard from a backup and notifies observers in key order (removes old keys absent from the backup, writes entries from the backup).
    pub fn restore_blackboard(&mut self, backup: &Blackboard) {
        self.blackboard_mut().replace_entries_from(backup);
    }

    /// Visits every node in the tree as snapshots (in arena node order).
    pub fn apply_visitor<F>(&self, mut visitor: F)
    where
        F: FnMut(&NodeSnapshot),
    {
        for node in self.tree_snapshot().nodes {
            visitor(&node);
        }
    }

    /// Blocks until `timeout` elapses or a wake-up signal arrives; returns `true` if interrupted by the signal (before timeout), `false` on timeout.
    pub fn sleep(&self, timeout: std::time::Duration) -> bool {
        self.wake_up.wait_timeout(timeout)
    }

    /// Emits a tree-level wake-up signal (interrupts `Tree::sleep`).
    pub fn emit_wake_up_signal(&self) {
        self.wake_up.emit();
    }

    /// Returns a wake-up signal handle usable across threads.
    pub fn wake_up_signal(&self) -> WakeUpSignal {
        self.wake_up.clone()
    }

    /// Writes to the blackboard and emits a `BlackboardChanged(Written)` observer event (on type mismatch, neither writes nor emits).
    pub fn set_blackboard<T>(&mut self, key: &Key<T>, value: T) -> Result<(), BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        self.blackboard_mut().set(key, value)
    }

    /// Removes a blackboard entry and emits a `BlackboardChanged(Removed)` observer event (when the entry exists).
    pub fn remove_blackboard<T>(&mut self, key: &Key<T>) -> Result<Option<T>, BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        self.blackboard_mut().remove(key)
    }

    /// Removes an entry of any type and emits a `BlackboardChanged(Removed)` observer event (when the entry exists).
    pub fn unset_blackboard(&mut self, key: &str) -> bool {
        self.blackboard_mut().unset(key)
    }

    /// Copies a blackboard entry and emits a `BlackboardChanged(Written)` observer event for the target key (on success).
    pub fn copy_blackboard_entry(
        &mut self,
        source: &str,
        target: &str,
    ) -> Result<bool, BlackboardError> {
        self.blackboard_mut().copy_entry(source, target)
    }

    fn slot_mut(&mut self, node: NodeId) -> Result<&mut Slot, Error> {
        let index = node.raw() as usize;
        self.slots
            .get_mut(index)
            .ok_or_else(|| BuildError::new(format!("unknown node id {}", node.raw())).into())
    }

    /// Adds a precondition guard to the specified node at runtime (evaluated before ticking, like build-time guards).
    pub fn add_guard(&mut self, node: NodeId, guard: Box<dyn Guard>) -> Result<(), Error> {
        self.push_guard(node, guard, None)
    }

    /// Like [`Tree::add_guard`], but returns a handle usable with [`Tree::remove_guard`].
    pub fn add_guard_with_id(
        &mut self,
        node: NodeId,
        guard: Box<dyn Guard>,
    ) -> Result<GuardId, Error> {
        let id = GuardId::new(self.next_guard_id);
        self.next_guard_id += 1;
        self.push_guard(node, guard, Some(id))?;
        Ok(id)
    }

    fn push_guard(
        &mut self,
        node: NodeId,
        guard: Box<dyn Guard>,
        id: Option<GuardId>,
    ) -> Result<(), Error> {
        let slot = self.slot_mut(node)?;
        slot.guards.push(guard);
        slot.guard_ids.push(id);
        Ok(())
    }

    /// Removes a runtime-added guard from the specified node; returns whether it existed and was removed (build-time guards cannot be removed this way).
    pub fn remove_guard(&mut self, node: NodeId, id: GuardId) -> Result<bool, Error> {
        let slot = self.slot_mut(node)?;
        let Some(index) = slot.guard_ids.iter().position(|entry| *entry == Some(id)) else {
            return Ok(false);
        };
        slot.guards.remove(index);
        slot.guard_ids.remove(index);
        Ok(true)
    }

    /// Clears all precondition guards on the specified node (including guards attached at build time).
    pub fn clear_guards(&mut self, node: NodeId) -> Result<(), Error> {
        let slot = self.slot_mut(node)?;
        slot.guards.clear();
        slot.guard_ids.clear();
        Ok(())
    }

    /// Adds a postcondition hook to the specified node at runtime (participates in before_tick/after_tick/after_halt like build-time hooks).
    pub fn add_hook(&mut self, node: NodeId, hook: Box<dyn Hook>) -> Result<(), Error> {
        self.push_hook(node, hook, None)
    }

    /// Like [`Tree::add_hook`], but returns a handle usable with [`Tree::remove_hook`].
    pub fn add_hook_with_id(&mut self, node: NodeId, hook: Box<dyn Hook>) -> Result<HookId, Error> {
        let id = HookId::new(self.next_hook_id);
        self.next_hook_id += 1;
        self.push_hook(node, hook, Some(id))?;
        Ok(id)
    }

    fn push_hook(
        &mut self,
        node: NodeId,
        hook: Box<dyn Hook>,
        id: Option<HookId>,
    ) -> Result<(), Error> {
        let slot = self.slot_mut(node)?;
        slot.hooks.push(hook);
        slot.hook_ids.push(id);
        Ok(())
    }

    /// Removes a runtime-added hook from the specified node; returns whether it existed and was removed (build-time hooks cannot be removed this way).
    pub fn remove_hook(&mut self, node: NodeId, id: HookId) -> Result<bool, Error> {
        let slot = self.slot_mut(node)?;
        let Some(index) = slot.hook_ids.iter().position(|entry| *entry == Some(id)) else {
            return Ok(false);
        };
        slot.hooks.remove(index);
        slot.hook_ids.remove(index);
        Ok(true)
    }

    /// Clears all postcondition hooks on the specified node (including hooks attached at build time).
    pub fn clear_hooks(&mut self, node: NodeId) -> Result<(), Error> {
        let slot = self.slot_mut(node)?;
        slot.hooks.clear();
        slot.hook_ids.clear();
        Ok(())
    }

    /// Ticks the root node once; increments `tick_seq` on each call.
    pub fn tick_once(&mut self) -> Result<NodeState, Error> {
        self.tick_seq += 1;
        let seq = self.tick_seq;
        let tick_started = self.clock.now();
        let start_meta = EventMeta {
            timestamp: tick_started,
            elapsed: tick_started.saturating_duration_since(self.started_at),
            tick_duration: None,
        };
        emit_with_meta(
            &mut self.observers,
            &ObserverEvent::TreeTickStarted { sequence: seq },
            &start_meta,
        );
        let started_at = self.started_at;
        let capture_ports = self
            .observers
            .iter()
            .any(|observer| observer.wants_port_values());
        let port_values = capture_ports.then(|| PortValueCollector::new(BTreeMap::new()));
        let tick_result = execute_tick(
            &mut self.slots,
            &mut self.blackboard,
            &mut self.observers,
            Runtime {
                clock: self.clock.as_ref(),
                executor: self.executor.as_ref(),
                started_at,
                wake_up: &self.wake_up,
                port_values: port_values.as_ref(),
            },
            seq,
            self.root,
        );
        let port_update = port_values.as_ref().and_then(|collector| {
            let values: Vec<ResolvedPortValue> = std::mem::take(&mut *collector.borrow_mut())
                .into_values()
                .collect();
            if values.is_empty() {
                None
            } else {
                Some(TreePortValuesSnapshot {
                    tree_id: self.tree_id.clone(),
                    tick_seq: seq,
                    values,
                })
            }
        });
        if let Some(update) = &port_update {
            for observer in &mut self.observers {
                observer.on_port_values(update);
            }
        }
        match tick_result {
            Ok(_outcome) => {
                let root_state = self.slots[self.root.raw() as usize].state;
                let tick_finished = self.clock.now();
                let tick_duration = tick_finished.saturating_duration_since(tick_started);
                self.last_tick_duration = Some(tick_duration);
                let finish_meta = EventMeta {
                    timestamp: tick_finished,
                    elapsed: tick_finished.saturating_duration_since(started_at),
                    tick_duration: Some(tick_duration),
                };
                emit_with_meta(
                    &mut self.observers,
                    &ObserverEvent::TreeTickFinished {
                        sequence: seq,
                        root_state,
                    },
                    &finish_meta,
                );
                self.flush_observers();
                Ok(root_state)
            }
            Err(err) => {
                let tick_finished = self.clock.now();
                self.last_tick_duration =
                    Some(tick_finished.saturating_duration_since(tick_started));
                self.flush_observers();
                Err(Error::Node(err))
            }
        }
    }

    /// Re-broadcasts the current tree snapshot and structure metadata to all live observers
    /// (`Observer::on_tree_snapshot` and `Observer::on_tree_structure`);
    /// call after runtime structural edits so observers refresh their cached structure.
    pub fn broadcast_tree_snapshot(&mut self) {
        self.prune_inactive_observers();
        let snapshot = self.tree_snapshot();
        let metadata = self.tree_metadata_snapshot();
        let blackboard = self.blackboard_snapshot();
        for observer in &mut self.observers {
            observer.on_tree_snapshot(&snapshot);
            observer.on_tree_structure(&metadata);
            observer.on_blackboard_snapshot(&blackboard);
        }
    }

    /// Immediately calls `flush()` on all observers (also called automatically at the end of each `tick_once`).
    pub fn flush_observers(&mut self) {
        self.prune_inactive_observers();
        for observer in &mut self.observers {
            observer.flush();
        }
    }

    /// Ticks repeatedly until the root is no longer `Running` (no built-in sleep/throttling).
    pub fn tick_until_complete(&mut self) -> Result<NodeState, Error> {
        loop {
            let state = self.tick_once()?;
            if state != NodeState::Running {
                return Ok(state);
            }
        }
    }

    /// Halts the entire tree: running nodes halt and reset according to contract.
    pub fn halt(&mut self) -> Result<(), Error> {
        self.halt_node(self.root)
    }

    /// Halts the specified node (calls its `halt` and resets it to `Idle` if running; control nodes halt their children);
    /// does not change ancestor states. Returns `Error::Build` if the `NodeId` is out of bounds.
    pub fn halt_node(&mut self, node: NodeId) -> Result<(), Error> {
        if node.raw() as usize >= self.slots.len() {
            return Err(BuildError::new(format!("unknown node id {}", node.raw())).into());
        }
        let started_at = self.started_at;
        halt_node(
            &mut self.slots,
            &mut self.blackboard,
            &mut self.observers,
            Runtime {
                clock: self.clock.as_ref(),
                executor: self.executor.as_ref(),
                started_at,
                wake_up: &self.wake_up,
                port_values: None,
            },
            self.tick_seq,
            node,
        )
        .map_err(Error::Node)
    }

    /// Read-only snapshot of the tree structure and node states.
    pub fn tree_snapshot(&self) -> TreeSnapshot {
        TreeSnapshot {
            root: self.root,
            nodes: self
                .slots
                .iter()
                .enumerate()
                .map(|(index, slot)| NodeSnapshot {
                    id: NodeId::new(index as u32),
                    name: slot.name.clone(),
                    full_path: slot.full_path.clone(),
                    kind: slot.kind,
                    state: slot.state,
                    children: slot.children.clone(),
                })
                .collect(),
        }
    }

    /// Read-only snapshot of the static tree structure metadata: tree ID, node identity/hierarchy,
    /// registration names, and raw port values (runtime state stays in [`Tree::tree_snapshot`]).
    pub fn tree_metadata_snapshot(&self) -> TreeMetadataSnapshot {
        TreeMetadataSnapshot {
            tree_id: self.tree_id.clone(),
            root: self.root,
            nodes: self
                .slots
                .iter()
                .enumerate()
                .map(|(index, slot)| NodeMetadataSnapshot {
                    id: NodeId::new(index as u32),
                    name: slot.name.clone(),
                    full_path: slot.full_path.clone(),
                    kind: slot.kind,
                    registration_name: slot.registration_name.clone(),
                    ports: slot.ports.clone(),
                    children: slot.children.clone(),
                })
                .collect(),
        }
    }

    /// Read-only snapshot of the blackboard.
    pub fn blackboard_snapshot(&self) -> BlackboardSnapshot {
        self.blackboard.snapshot()
    }
}

impl fmt::Debug for Tree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tree")
            .field("root", &self.root)
            .field("node_count", &self.slots.len())
            .field("tick_seq", &self.tick_seq)
            .finish()
    }
}
