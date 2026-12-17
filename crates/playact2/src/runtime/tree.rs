//! 行为树实例与公共运行入口。

use std::fmt;

use crate::api::{
    Blackboard, BlackboardSnapshot, BuildError, Clock, Error, Executor, Guard, Hook, NodeId,
    NodeSnapshot, NodeState, Observer, ObserverEvent, TreeSnapshot,
};
use crate::runtime::engine::{Slot, emit, execute_tick, halt_node};

/// 已构建的行为树运行时。
pub struct Tree {
    pub(crate) slots: Vec<Slot>,
    pub(crate) root: NodeId,
    pub(crate) blackboard: Blackboard,
    pub(crate) observers: Vec<Box<dyn Observer>>,
    pub(crate) clock: Box<dyn Clock>,
    pub(crate) executor: Box<dyn Executor>,
    pub(crate) tick_seq: u64,
}

impl Tree {
    /// 根节点 id。
    pub fn root_id(&self) -> NodeId {
        self.root
    }

    /// 节点总数。
    pub fn node_count(&self) -> usize {
        self.slots.len()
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

    /// 只读访问黑板。
    pub fn blackboard(&self) -> &Blackboard {
        &self.blackboard
    }

    /// 可变访问黑板（外部在 tick 前注入输入、tick 后读取输出）。
    pub fn blackboard_mut(&mut self) -> &mut Blackboard {
        &mut self.blackboard
    }

    fn slot_mut(&mut self, node: NodeId) -> Result<&mut Slot, Error> {
        let index = node.raw() as usize;
        self.slots
            .get_mut(index)
            .ok_or_else(|| BuildError::new(format!("unknown node id {}", node.raw())).into())
    }

    /// 运行期向指定节点追加一个前置守卫（与构建期 guard 一样在 tick 前求值）。
    pub fn add_guard(&mut self, node: NodeId, guard: Box<dyn Guard>) -> Result<(), Error> {
        self.slot_mut(node)?.guards.push(guard);
        Ok(())
    }

    /// 清除指定节点的全部前置守卫（包含构建期附加的 guard）。
    pub fn clear_guards(&mut self, node: NodeId) -> Result<(), Error> {
        self.slot_mut(node)?.guards.clear();
        Ok(())
    }

    /// 运行期向指定节点追加一个后置钩子（与构建期 hook 一样参与 before_tick/after_tick/after_halt）。
    pub fn add_hook(&mut self, node: NodeId, hook: Box<dyn Hook>) -> Result<(), Error> {
        self.slot_mut(node)?.hooks.push(hook);
        Ok(())
    }

    /// 清除指定节点的全部后置钩子（包含构建期附加的 hook）。
    pub fn clear_hooks(&mut self, node: NodeId) -> Result<(), Error> {
        self.slot_mut(node)?.hooks.clear();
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
        halt_node(
            &mut self.slots,
            &mut self.blackboard,
            &mut self.observers,
            self.clock.as_ref(),
            self.executor.as_ref(),
            self.tick_seq,
            self.root,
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
