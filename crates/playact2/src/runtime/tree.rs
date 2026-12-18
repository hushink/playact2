//! 行为树实例与公共运行入口。

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::api::{
    Blackboard, BlackboardChange, BlackboardError, BlackboardSnapshot, BuildError, Clock, Error,
    EventMeta, Executor, Guard, GuardId, Hook, HookId, Key, NodeId, NodeSnapshot, NodeState,
    NodeStateChange, Observer, ObserverEvent, ObserverId, StatusSubscription, TickMonitorInfo,
    TreeSnapshot, WakeUpSignal,
};
use crate::runtime::engine::{Runtime, Slot, emit, emit_with_meta, execute_tick, halt_node};

/// 已构建的行为树运行时。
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
            // 先取出回调并释放 RefCell 借用，允许回调内部 cancel/drop 自身订阅而不重入借用 panic。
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
    fn emit_event(&mut self, event: ObserverEvent) {
        emit(
            &mut self.observers,
            &event,
            self.clock.as_ref(),
            self.started_at,
        );
    }

    fn ensure_node_exists(&self, node: NodeId) -> Result<(), Error> {
        let idx = node.raw() as usize;
        if idx >= self.slots.len() || self.slots[idx].node.is_none() {
            return Err(BuildError::new(format!("unknown node id {}", node.raw())).into());
        }
        Ok(())
    }

    /// 最近一次 `tick_once` 的根 tick 耗时（来自注入时钟）。
    pub fn last_tick_duration(&self) -> Option<Duration> {
        self.last_tick_duration
    }

    /// 根节点 id。
    pub fn root_id(&self) -> NodeId {
        self.root
    }

    /// 运行期追加观察者：从下一次事件起与构建期注入的观察者一同同步接收事件；
    /// 返回的 [`ObserverId`] 可用于 [`Tree::remove_observer`]。
    pub fn add_observer(&mut self, mut observer: Box<dyn Observer>) -> ObserverId {
        self.prune_inactive_observers();
        let snapshot = self.tree_snapshot();
        observer.on_tree_snapshot(&snapshot);
        let id = ObserverId::new(self.next_observer_id);
        self.next_observer_id += 1;
        self.observers.push(observer);
        self.observer_ids.push(Some(id));
        id
    }

    /// 订阅指定节点的状态变化；回调收到变化与事件元数据。
    /// 返回句柄，`cancel()` 或 `Drop` 后停止回调。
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

    /// 设置（或替换）节点的 tick 监视回调；仅在节点真实 `tick()` 成功返回后调用。
    pub fn set_tick_monitor_callback<F>(&mut self, node: NodeId, callback: F) -> Result<(), Error>
    where
        F: FnMut(&TickMonitorInfo) + 'static,
    {
        self.ensure_node_exists(node)?;
        self.slots[node.raw() as usize].tick_monitor = Some(Box::new(callback));
        Ok(())
    }

    /// 清除节点的 tick 监视回调；返回此前是否存在。
    pub fn clear_tick_monitor_callback(&mut self, node: NodeId) -> Result<bool, Error> {
        self.ensure_node_exists(node)?;
        Ok(self.slots[node.raw() as usize]
            .tick_monitor
            .take()
            .is_some())
    }

    /// 移除运行期追加的观察者；返回是否存在并被移除（构建期注入的观察者不可以此方式移除）。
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

    /// 节点总数。
    pub fn node_count(&self) -> usize {
        self.slots.len()
    }

    /// 当前 tick 序号（每次 `tick_once` 递增，从 0 开始）。
    pub fn tick_seq(&self) -> u64 {
        self.tick_seq
    }

    /// 按完整路径查找节点 id。
    pub fn node_id(&self, full_path: &str) -> Option<NodeId> {
        self.slots
            .iter()
            .position(|slot| slot.full_path == full_path)
            .map(|index| NodeId::new(index as u32))
    }

    /// 节点的当前状态。
    pub fn state(&self, id: NodeId) -> NodeState {
        self.slots[id.raw() as usize].state
    }

    /// 安全版 [`Tree::state`]：`NodeId` 越界返回 `None`。
    pub fn try_state(&self, id: NodeId) -> Option<NodeState> {
        self.slots.get(id.raw() as usize).map(|slot| slot.state)
    }

    /// 节点的完整路径。
    pub fn full_path(&self, id: NodeId) -> &str {
        &self.slots[id.raw() as usize].full_path
    }

    /// 安全版 [`Tree::full_path`]：`NodeId` 越界返回 `None`。
    pub fn try_full_path(&self, id: NodeId) -> Option<&str> {
        self.slots
            .get(id.raw() as usize)
            .map(|slot| slot.full_path.as_str())
    }

    /// 清空黑板全部条目，按排序后的 key 顺序为每个条目发出 `BlackboardChanged(Removed)` 事件，
    /// 返回被移除的 key 列表。
    pub fn clear_blackboard(&mut self) -> Vec<String> {
        let keys = self.blackboard.clear();
        for key in &keys {
            self.emit_event(ObserverEvent::BlackboardChanged(BlackboardChange::removed(
                key.clone(),
            )));
        }
        keys
    }

    /// 只读访问黑板。
    pub fn blackboard(&self) -> &Blackboard {
        &self.blackboard
    }

    /// 可变访问黑板（外部在 tick 前注入输入、tick 后读取输出）。
    /// 直接写入不会发出观察者事件；需要事件通知时使用 `set_blackboard` / `remove_blackboard`。
    pub fn blackboard_mut(&mut self) -> &mut Blackboard {
        &mut self.blackboard
    }

    /// 备份黑板（条目与写入序号；不复制订阅回调）。
    pub fn blackboard_backup(&self) -> Blackboard {
        self.blackboard.clone()
    }

    /// 恢复黑板到备份状态，并按 key 顺序通知观察者（移除备份中不存在的旧 key，写入备份中的条目）。
    pub fn restore_blackboard(&mut self, backup: &Blackboard) {
        let before_keys = self.blackboard.keys();
        self.blackboard.replace_entries_from(backup);
        for key in before_keys {
            if !backup.contains(&key) {
                self.emit_event(ObserverEvent::BlackboardChanged(BlackboardChange::removed(
                    key,
                )));
            }
        }
        for (key, view) in backup.snapshot().entries {
            self.emit_event(ObserverEvent::BlackboardChanged(BlackboardChange::written(
                key, view,
            )));
        }
    }

    /// 以快照形式遍历树上每个节点（按 arena 节点顺序）。
    pub fn apply_visitor<F>(&self, mut visitor: F)
    where
        F: FnMut(&NodeSnapshot),
    {
        for node in self.tree_snapshot().nodes {
            visitor(&node);
        }
    }

    /// 阻塞等待 `timeout` 或唤醒信号；返回 `true` 表示被信号中断（未到超时），`false` 表示超时。
    pub fn sleep(&self, timeout: std::time::Duration) -> bool {
        self.wake_up.wait_timeout(timeout)
    }

    /// 发出树级唤醒信号（中断 `Tree::sleep`）。
    pub fn emit_wake_up_signal(&self) {
        self.wake_up.emit();
    }

    /// 获取可跨线程使用的唤醒信号句柄。
    pub fn wake_up_signal(&self) -> WakeUpSignal {
        self.wake_up.clone()
    }

    /// 写入黑板并发出 `BlackboardChanged(Written)` 观察者事件（类型不匹配时不写入也不发事件）。
    pub fn set_blackboard<T>(&mut self, key: &Key<T>, value: T) -> Result<(), BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        self.blackboard.set(key, value)?;
        if let Some(view) = self.blackboard.get_view(key.name()).cloned() {
            self.emit_event(ObserverEvent::BlackboardChanged(BlackboardChange::written(
                key.name().to_string(),
                view,
            )));
        }
        Ok(())
    }

    /// 删除黑板条目并发出 `BlackboardChanged(Removed)` 观察者事件（条目存在时）。
    pub fn remove_blackboard<T>(&mut self, key: &Key<T>) -> Result<Option<T>, BlackboardError>
    where
        T: Clone + Send + Sync + 'static,
    {
        let removed = self.blackboard.remove(key)?;
        if removed.is_some() {
            self.emit_event(ObserverEvent::BlackboardChanged(BlackboardChange::removed(
                key.name(),
            )));
        }
        Ok(removed)
    }

    /// 移除任意类型条目并发出 `BlackboardChanged(Removed)` 观察者事件（条目存在时）。
    pub fn unset_blackboard(&mut self, key: &str) -> bool {
        let existed = self.blackboard.unset(key);
        if existed {
            self.emit_event(ObserverEvent::BlackboardChanged(BlackboardChange::removed(
                key.to_string(),
            )));
        }
        existed
    }

    /// 复制黑板条目并发出目标 key 的 `BlackboardChanged(Written)` 观察者事件（复制成功时）。
    pub fn copy_blackboard_entry(
        &mut self,
        source: &str,
        target: &str,
    ) -> Result<bool, BlackboardError> {
        let copied = self.blackboard.copy_entry(source, target)?;
        if copied && let Some(view) = self.blackboard.get_view(target).cloned() {
            self.emit_event(ObserverEvent::BlackboardChanged(BlackboardChange::written(
                target.to_string(),
                view,
            )));
        }
        Ok(copied)
    }

    fn slot_mut(&mut self, node: NodeId) -> Result<&mut Slot, Error> {
        let index = node.raw() as usize;
        self.slots
            .get_mut(index)
            .ok_or_else(|| BuildError::new(format!("unknown node id {}", node.raw())).into())
    }

    /// 运行期向指定节点追加一个前置守卫（与构建期 guard 一样在 tick 前求值）。
    pub fn add_guard(&mut self, node: NodeId, guard: Box<dyn Guard>) -> Result<(), Error> {
        self.push_guard(node, guard, None)
    }

    /// 同 [`Tree::add_guard`]，但返回可用于 [`Tree::remove_guard`] 的句柄。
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

    /// 移除指定节点上运行期追加的守卫；返回是否存在并被移除（构建期 guard 不可以此方式移除）。
    pub fn remove_guard(&mut self, node: NodeId, id: GuardId) -> Result<bool, Error> {
        let slot = self.slot_mut(node)?;
        let Some(index) = slot.guard_ids.iter().position(|entry| *entry == Some(id)) else {
            return Ok(false);
        };
        slot.guards.remove(index);
        slot.guard_ids.remove(index);
        Ok(true)
    }

    /// 清除指定节点的全部前置守卫（包含构建期附加的 guard）。
    pub fn clear_guards(&mut self, node: NodeId) -> Result<(), Error> {
        let slot = self.slot_mut(node)?;
        slot.guards.clear();
        slot.guard_ids.clear();
        Ok(())
    }

    /// 运行期向指定节点追加一个后置钩子（与构建期 hook 一样参与 before_tick/after_tick/after_halt）。
    pub fn add_hook(&mut self, node: NodeId, hook: Box<dyn Hook>) -> Result<(), Error> {
        self.push_hook(node, hook, None)
    }

    /// 同 [`Tree::add_hook`]，但返回可用于 [`Tree::remove_hook`] 的句柄。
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

    /// 移除指定节点上运行期追加的钩子；返回是否存在并被移除（构建期 hook 不可以此方式移除）。
    pub fn remove_hook(&mut self, node: NodeId, id: HookId) -> Result<bool, Error> {
        let slot = self.slot_mut(node)?;
        let Some(index) = slot.hook_ids.iter().position(|entry| *entry == Some(id)) else {
            return Ok(false);
        };
        slot.hooks.remove(index);
        slot.hook_ids.remove(index);
        Ok(true)
    }

    /// 清除指定节点的全部后置钩子（包含构建期附加的 hook）。
    pub fn clear_hooks(&mut self, node: NodeId) -> Result<(), Error> {
        let slot = self.slot_mut(node)?;
        slot.hooks.clear();
        slot.hook_ids.clear();
        Ok(())
    }

    /// tick 根节点一次；每次调用递增 `tick_seq`。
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
        match execute_tick(
            &mut self.slots,
            &mut self.blackboard,
            &mut self.observers,
            Runtime {
                clock: self.clock.as_ref(),
                executor: self.executor.as_ref(),
                started_at,
            },
            seq,
            self.root,
        ) {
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

    /// 立即调用所有观察者的 `flush()`（每轮 `tick_once` 结束也会自动调用）。
    pub fn flush_observers(&mut self) {
        self.prune_inactive_observers();
        for observer in &mut self.observers {
            observer.flush();
        }
    }

    /// 循环 tick 直到根节点不再是 `Running`（不内置 sleep/节流）。
    pub fn tick_until_complete(&mut self) -> Result<NodeState, Error> {
        loop {
            let state = self.tick_once()?;
            if state != NodeState::Running {
                return Ok(state);
            }
        }
    }

    /// 中止整棵树：运行中的节点按契约 halt 并复位。
    pub fn halt(&mut self) -> Result<(), Error> {
        self.halt_node(self.root)
    }

    /// 中止指定节点（运行中时调用其 `halt` 并复位为 `Idle`，控制节点会中止其子节点）；
    /// 不改变祖先节点状态。`NodeId` 越界返回 `Error::Build`。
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
            },
            self.tick_seq,
            node,
        )
        .map_err(Error::Node)
    }

    /// 树结构与节点状态的只读快照。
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

    /// 黑板只读快照。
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
