//! 真实运行时内核：按 docs/design/milestone-1-abstractions.md 第 4 节实现 tick/halt 状态机。

use crate::api::{
    Blackboard, Clock, Executor, Guard, GuardId, GuardOutcome, GuardScope, Hook, HookId, Node,
    NodeContext, NodeError, NodeErrorEvent, NodeId, NodeKind, NodeState, NodeStateChange, Observer,
    ObserverEvent, Status, TickOutcome,
};

pub(crate) struct Slot {
    pub node: Option<Box<dyn Node>>,
    pub name: String,
    pub full_path: String,
    pub kind: NodeKind,
    pub children: Vec<NodeId>,
    pub state: NodeState,
    pub guards: Vec<Box<dyn Guard>>,
    pub guard_ids: Vec<Option<GuardId>>,
    pub hooks: Vec<Box<dyn Hook>>,
    pub hook_ids: Vec<Option<HookId>>,
}

pub(crate) fn emit(observers: &mut [Box<dyn Observer>], event: &ObserverEvent) {
    for observer in observers.iter_mut() {
        observer.on_event(event);
    }
}

fn ensure_path(err: NodeError, full_path: &str) -> NodeError {
    if err.node().is_some() {
        err
    } else {
        err.at(full_path)
    }
}

fn emit_node_error(observers: &mut [Box<dyn Observer>], id: NodeId, err: &NodeError) {
    emit(
        observers,
        &ObserverEvent::NodeError(NodeErrorEvent {
            node: id,
            message: err.to_string(),
        }),
    );
}

fn set_state(
    slots: &mut [Slot],
    observers: &mut [Box<dyn Observer>],
    tick_seq: u64,
    id: NodeId,
    new_state: NodeState,
) {
    let idx = id.raw() as usize;
    let old = slots[idx].state;
    if old != new_state {
        slots[idx].state = new_state;
        emit(
            observers,
            &ObserverEvent::NodeStateChanged(NodeStateChange {
                node: id,
                old,
                new: new_state,
                tick_seq,
            }),
        );
    }
}

struct RuntimeCtx<'a> {
    id: NodeId,
    slots: &'a mut [Slot],
    blackboard: &'a mut Blackboard,
    observers: &'a mut [Box<dyn Observer>],
    clock: &'a dyn Clock,
    executor: &'a dyn Executor,
    tick_seq: u64,
}

impl NodeContext for RuntimeCtx<'_> {
    fn node_id(&self) -> NodeId {
        self.id
    }

    fn name(&self) -> &str {
        &self.slots[self.id.raw() as usize].name
    }

    fn full_path(&self) -> &str {
        &self.slots[self.id.raw() as usize].full_path
    }

    fn child_count(&self) -> usize {
        self.slots[self.id.raw() as usize].children.len()
    }

    fn tick_child(&mut self, index: usize) -> Result<TickOutcome, NodeError> {
        let idx = self.id.raw() as usize;
        let child = self.slots[idx]
            .children
            .get(index)
            .copied()
            .ok_or_else(|| NodeError::new(format!("child index {index} out of bounds")))?;
        execute_tick(
            &mut *self.slots,
            &mut *self.blackboard,
            &mut *self.observers,
            self.clock,
            self.executor,
            self.tick_seq,
            child,
        )
    }

    fn halt_child(&mut self, index: usize) -> Result<(), NodeError> {
        let idx = self.id.raw() as usize;
        let child = self.slots[idx]
            .children
            .get(index)
            .copied()
            .ok_or_else(|| NodeError::new(format!("child index {index} out of bounds")))?;
        halt_node(
            &mut *self.slots,
            &mut *self.blackboard,
            &mut *self.observers,
            self.clock,
            self.executor,
            self.tick_seq,
            child,
        )
    }

    fn blackboard(&self) -> &Blackboard {
        self.blackboard
    }

    fn blackboard_mut(&mut self) -> &mut Blackboard {
        self.blackboard
    }

    fn notify(&mut self, event: ObserverEvent) {
        emit(self.observers, &event);
    }

    fn clock(&self) -> &dyn Clock {
        self.clock
    }

    fn executor(&self) -> &dyn Executor {
        self.executor
    }

    fn tick_seq(&self) -> u64 {
        self.tick_seq
    }
}

pub(crate) fn execute_tick(
    slots: &mut [Slot],
    blackboard: &mut Blackboard,
    observers: &mut [Box<dyn Observer>],
    clock: &dyn Clock,
    executor: &dyn Executor,
    tick_seq: u64,
    id: NodeId,
) -> Result<TickOutcome, NodeError> {
    let idx = id.raw() as usize;
    let full_path = slots[idx].full_path.clone();

    // 1. guards
    let mut guards = std::mem::take(&mut slots[idx].guards);
    let was_running = slots[idx].state == NodeState::Running;
    let guard_result: Result<Option<GuardOutcome>, NodeError> = {
        let mut ctx = RuntimeCtx {
            id,
            slots,
            blackboard,
            observers,
            clock,
            executor,
            tick_seq,
        };
        let mut out = Ok(None);
        for guard in guards.iter_mut() {
            if was_running && guard.scope() == GuardScope::ActivationOnly {
                continue;
            }
            match guard.check(&mut ctx) {
                Ok(GuardOutcome::Continue) => {}
                Ok(other) => {
                    out = Ok(Some(other));
                    break;
                }
                Err(err) => {
                    out = Err(err);
                    break;
                }
            }
        }
        out
    };
    slots[idx].guards = guards;

    match guard_result {
        Err(err) => {
            let had_path = err.node().is_some();
            let err = ensure_path(err, &full_path);
            if !had_path {
                emit_node_error(observers, id, &err);
            }
            return Err(err);
        }
        Ok(Some(outcome)) => {
            if slots[idx].state == NodeState::Running {
                halt_node(slots, blackboard, observers, clock, executor, tick_seq, id)?;
            }
            let (new_state, tick_outcome, post_status) = match outcome {
                GuardOutcome::Skip => (NodeState::Skipped, TickOutcome::Skipped, None),
                GuardOutcome::Failure => (
                    NodeState::Failure,
                    TickOutcome::Failure,
                    Some(Status::Failure),
                ),
                GuardOutcome::Success => (
                    NodeState::Success,
                    TickOutcome::Success,
                    Some(Status::Success),
                ),
                GuardOutcome::Continue => unreachable!(),
            };
            if let Some(status) = post_status {
                let mut hooks = std::mem::take(&mut slots[idx].hooks);
                let after_result: Result<(), NodeError> = {
                    let mut ctx = RuntimeCtx {
                        id,
                        slots,
                        blackboard,
                        observers,
                        clock,
                        executor,
                        tick_seq,
                    };
                    let mut out = Ok(());
                    for hook in hooks.iter_mut() {
                        if let Err(err) = hook.after_tick(&mut ctx, status) {
                            out = Err(err);
                            break;
                        }
                    }
                    out
                };
                slots[idx].hooks = hooks;
                if let Err(err) = after_result {
                    let had_path = err.node().is_some();
                    let err = ensure_path(err, &full_path);
                    if !had_path {
                        emit_node_error(observers, id, &err);
                    }
                    return Err(err);
                }
            }
            set_state(slots, observers, tick_seq, id, new_state);
            return Ok(tick_outcome);
        }
        Ok(None) => {}
    }

    // 2. before_tick hooks
    let mut hooks = std::mem::take(&mut slots[idx].hooks);
    let before_result: Result<(), NodeError> = {
        let mut ctx = RuntimeCtx {
            id,
            slots,
            blackboard,
            observers,
            clock,
            executor,
            tick_seq,
        };
        let mut out = Ok(());
        for hook in hooks.iter_mut() {
            if let Err(err) = hook.before_tick(&mut ctx) {
                out = Err(err);
                break;
            }
        }
        out
    };
    slots[idx].hooks = hooks;
    if let Err(err) = before_result {
        let had_path = err.node().is_some();
        let err = ensure_path(err, &full_path);
        if !had_path {
            emit_node_error(observers, id, &err);
        }
        return Err(err);
    }

    // 3. node.tick
    let mut node = slots[idx].node.take().expect("node slot is empty");
    let tick_result = {
        let mut ctx = RuntimeCtx {
            id,
            slots,
            blackboard,
            observers,
            clock,
            executor,
            tick_seq,
        };
        node.tick(&mut ctx)
    };
    slots[idx].node = Some(node);
    let status = match tick_result {
        Ok(status) => status,
        Err(err) => {
            let had_path = err.node().is_some();
            let err = ensure_path(err, &full_path);
            if !had_path {
                emit_node_error(observers, id, &err);
            }
            return Err(err);
        }
    };

    // 4. after_tick hooks
    let mut hooks = std::mem::take(&mut slots[idx].hooks);
    let after_result: Result<(), NodeError> = {
        let mut ctx = RuntimeCtx {
            id,
            slots,
            blackboard,
            observers,
            clock,
            executor,
            tick_seq,
        };
        let mut out = Ok(());
        for hook in hooks.iter_mut() {
            if let Err(err) = hook.after_tick(&mut ctx, status) {
                out = Err(err);
                break;
            }
        }
        out
    };
    slots[idx].hooks = hooks;
    if let Err(err) = after_result {
        let had_path = err.node().is_some();
        let err = ensure_path(err, &full_path);
        if !had_path {
            emit_node_error(observers, id, &err);
        }
        return Err(err);
    }

    // 5. state update
    set_state(slots, observers, tick_seq, id, NodeState::from(status));
    Ok(TickOutcome::from(status))
}

pub(crate) fn halt_node(
    slots: &mut [Slot],
    blackboard: &mut Blackboard,
    observers: &mut [Box<dyn Observer>],
    clock: &dyn Clock,
    executor: &dyn Executor,
    tick_seq: u64,
    id: NodeId,
) -> Result<(), NodeError> {
    let idx = id.raw() as usize;
    let full_path = slots[idx].full_path.clone();

    if slots[idx].state != NodeState::Running {
        set_state(slots, observers, tick_seq, id, NodeState::Idle);
        return Ok(());
    }

    let mut node = slots[idx].node.take().expect("node slot is empty");
    let halt_result = {
        let mut ctx = RuntimeCtx {
            id,
            slots,
            blackboard,
            observers,
            clock,
            executor,
            tick_seq,
        };
        node.halt(&mut ctx)
    };
    slots[idx].node = Some(node);

    if let Err(err) = halt_result {
        set_state(slots, observers, tick_seq, id, NodeState::Idle);
        let had_path = err.node().is_some();
        let err = ensure_path(err, &full_path);
        if !had_path {
            emit_node_error(observers, id, &err);
        }
        return Err(err);
    }

    let mut hooks = std::mem::take(&mut slots[idx].hooks);
    let hook_result: Result<(), NodeError> = {
        let mut ctx = RuntimeCtx {
            id,
            slots,
            blackboard,
            observers,
            clock,
            executor,
            tick_seq,
        };
        let mut out = Ok(());
        for hook in hooks.iter_mut() {
            if let Err(err) = hook.after_halt(&mut ctx) {
                out = Err(err);
                break;
            }
        }
        out
    };
    slots[idx].hooks = hooks;
    if let Err(err) = hook_result {
        set_state(slots, observers, tick_seq, id, NodeState::Idle);
        let had_path = err.node().is_some();
        let err = ensure_path(err, &full_path);
        if !had_path {
            emit_node_error(observers, id, &err);
        }
        return Err(err);
    }

    set_state(slots, observers, tick_seq, id, NodeState::Idle);
    Ok(())
}
