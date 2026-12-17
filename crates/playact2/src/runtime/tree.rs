//! 行为树实例与公共运行入口。

use std::fmt;

use crate::api::{
    Blackboard, BlackboardChange, BlackboardError, BlackboardSnapshot, BuildError, Clock, Error,
    Executor, Guard, GuardId, Hook, HookId, Key, NodeId, NodeSnapshot, NodeState, Observer,
    ObserverEvent, ObserverId, TreeSnapshot, WakeUpSignal,
};
use crate::runtime::engine::{Slot, emit, execute_tick, halt_node};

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
    pub(crate) clock: Box<dyn Clock>,
    pub(crate) executor: Box<dyn Executor>,
    pub(crate) tick_seq: u64,
    pub(crate) wake_up: WakeUpSignal,
}

impl Tree {
    /// 根节点 id。
    pub fn root_id(&self) -> NodeId {
        self.root
    }

    /// 运行期追加观察者：从下一次事件起与构建期注入的观察者一同同步接收事件；
    /// 返回的 [`ObserverId`] 可用于 [`Tree::remove_observer`]。
    pub fn add_observer(&mut self, observer: Box<dyn Observer>) -> ObserverId {
        let id = ObserverId::new(self.next_observer_id);
        self.next_observer_id += 1;
        self.observers.push(observer);
        self.observer_ids.push(Some(id));
        id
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

    /// 节点的完整路径。
    pub fn full_path(&self, id: NodeId) -> &str {
        &self.slots[id.raw() as usize].full_path
    }

    /// 清空黑板全部条目，按排序后的 key 顺序为每个条目发出 `BlackboardChanged(Removed)` 事件，
    /// 返回被移除的 key 列表。
    pub fn clear_blackboard(&mut self) -> Vec<String> {
        let keys = self.blackboard.clear();
        for key in &keys {
            emit(
                &mut self.observers,
                &ObserverEvent::BlackboardChanged(BlackboardChange::removed(key.clone())),
            );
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
                emit(
                    &mut self.observers,
                    &ObserverEvent::BlackboardChanged(BlackboardChange::removed(key)),
                );
            }
        }
        for (key, view) in backup.snapshot().entries {
            emit(
                &mut self.observers,
                &ObserverEvent::BlackboardChanged(BlackboardChange::written(key, view)),
            );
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
            emit(
                &mut self.observers,
                &ObserverEvent::BlackboardChanged(BlackboardChange::written(
                    key.name().to_string(),
                    view,
                )),
            );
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
            emit(
                &mut self.observers,
                &ObserverEvent::BlackboardChanged(BlackboardChange::removed(key.name())),
            );
        }
        Ok(removed)
    }

    /// 移除任意类型条目并发出 `BlackboardChanged(Removed)` 观察者事件（条目存在时）。
    pub fn unset_blackboard(&mut self, key: &str) -> bool {
        let existed = self.blackboard.unset(key);
        if existed {
            emit(
                &mut self.observers,
                &ObserverEvent::BlackboardChanged(BlackboardChange::removed(key)),
            );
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
            emit(
                &mut self.observers,
                &ObserverEvent::BlackboardChanged(BlackboardChange::written(target, view)),
            );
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
        emit(
            &mut self.observers,
            &ObserverEvent::TreeTickStarted { sequence: seq },
        );
        match execute_tick(
            &mut self.slots,
            &mut self.blackboard,
            &mut self.observers,
            self.clock.as_ref(),
            self.executor.as_ref(),
            seq,
            self.root,
        ) {
            Ok(_outcome) => {
                let root_state = self.slots[self.root.raw() as usize].state;
                emit(
                    &mut self.observers,
                    &ObserverEvent::TreeTickFinished {
                        sequence: seq,
                        root_state,
                    },
                );
                Ok(root_state)
            }
            Err(err) => Err(Error::Node(err)),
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
        halt_node(
            &mut self.slots,
            &mut self.blackboard,
            &mut self.observers,
            self.clock.as_ref(),
            self.executor.as_ref(),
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
