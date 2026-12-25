//! Core runtime engine: implements the tick/halt state machine according to Section 4 of docs/design/milestone-1-abstractions.md.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::time::{Duration, Instant};

use crate::api::{
    Blackboard, BlackboardMut, Clock, EventMeta, Executor, Guard, GuardId, GuardOutcome,
    GuardScope, Hook, HookId, Node, NodeContext, NodeError, NodeErrorEvent, NodeId, NodeKind,
    NodeState, NodeStateChange, Observer, ObserverEvent, PortDirection, PortValueDef,
    PortValueSource, ResolvedPortValue, Status, TickMonitorInfo, TickOutcome, ValueView,
    WakeUpSignal,
};

pub(crate) type TickMonitorCallback = Box<dyn FnMut(&TickMonitorInfo)>;

pub(crate) type PortValueCollector = RefCell<BTreeMap<(u32, String), ResolvedPortValue>>;

#[derive(Clone, Copy)]
pub(crate) struct Runtime<'a> {
    pub clock: &'a dyn Clock,
    pub executor: &'a dyn Executor,
    pub started_at: Instant,
    pub wake_up: &'a WakeUpSignal,
    pub port_values: Option<&'a PortValueCollector>,
}

pub(crate) struct Slot {
    pub node: Option<Box<dyn Node>>,
    pub name: String,
    pub full_path: String,
    pub registration_name: Option<String>,
    pub ports: Vec<PortValueDef>,
    pub kind: NodeKind,
    pub children: Vec<NodeId>,
    pub state: NodeState,
    pub guards: Vec<Box<dyn Guard>>,
    pub guard_ids: Vec<Option<GuardId>>,
    pub hooks: Vec<Box<dyn Hook>>,
    pub hook_ids: Vec<Option<HookId>>,
    pub tick_monitor: Option<TickMonitorCallback>,
}

pub(crate) fn build_meta(
    clock: &dyn Clock,
    started_at: Instant,
    tick_duration: Option<Duration>,
) -> EventMeta {
    let timestamp = clock.now();
    EventMeta {
        timestamp,
        elapsed: timestamp.saturating_duration_since(started_at),
        tick_duration,
    }
}

pub(crate) fn emit_with_meta(
    observers: &mut [Box<dyn Observer>],
    event: &ObserverEvent,
    meta: &EventMeta,
) {
    for observer in observers.iter_mut() {
        observer.on_event_with_meta(event, meta);
    }
}

pub(crate) fn emit(
    observers: &mut [Box<dyn Observer>],
    event: &ObserverEvent,
    clock: &dyn Clock,
    started_at: Instant,
) {
    let meta = build_meta(clock, started_at, None);
    emit_with_meta(observers, event, &meta);
}

fn ensure_path(err: NodeError, full_path: &str) -> NodeError {
    if err.node().is_some() {
        err
    } else {
        err.at(full_path)
    }
}

fn emit_node_error(
    observers: &mut [Box<dyn Observer>],
    clock: &dyn Clock,
    started_at: Instant,
    id: NodeId,
    err: &NodeError,
) {
    emit(
        observers,
        &ObserverEvent::NodeError(NodeErrorEvent {
            node: id,
            message: err.to_string(),
        }),
        clock,
        started_at,
    );
}

fn set_state(
    slots: &mut [Slot],
    observers: &mut [Box<dyn Observer>],
    clock: &dyn Clock,
    started_at: Instant,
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
            clock,
            started_at,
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
    started_at: Instant,
    wake_up: &'a WakeUpSignal,
    tick_seq: u64,
    port_values: Option<&'a PortValueCollector>,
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
            Runtime {
                clock: self.clock,
                executor: self.executor,
                started_at: self.started_at,
                wake_up: self.wake_up,
                port_values: self.port_values,
            },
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
            Runtime {
                clock: self.clock,
                executor: self.executor,
                started_at: self.started_at,
                wake_up: self.wake_up,
                port_values: self.port_values,
            },
            self.tick_seq,
            child,
        )
    }

    fn blackboard(&self) -> &Blackboard {
        self.blackboard
    }

    fn blackboard_mut(&mut self) -> BlackboardMut<'_> {
        BlackboardMut::tracked(
            &mut *self.blackboard,
            &mut *self.observers,
            self.clock,
            self.started_at,
        )
    }

    fn notify(&mut self, event: ObserverEvent) {
        emit(self.observers, &event, self.clock, self.started_at);
    }

    fn emit_wake_up_signal(&self) {
        self.wake_up.emit();
    }

    fn wake_up_signal(&self) -> Option<WakeUpSignal> {
        Some(self.wake_up.clone())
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

    fn port_capture_enabled(&self) -> bool {
        self.port_values.is_some()
    }

    fn record_resolved_port(
        &self,
        port: &str,
        key: &str,
        direction: PortDirection,
        value: ValueView,
        source: PortValueSource,
    ) {
        if let Some(collector) = self.port_values {
            let type_name = value.type_name().to_string();
            let record = ResolvedPortValue {
                node: self.id,
                port: port.to_string(),
                key: key.to_string(),
                direction,
                type_name,
                value,
                source,
                tick_seq: self.tick_seq,
            };
            collector
                .borrow_mut()
                .insert((self.id.raw(), port.to_string()), record);
        }
    }

    fn script_breakpoint(
        &mut self,
        line: usize,
        column: Option<usize>,
    ) -> Result<(), NodeError> {
        let node = self.id;
        for observer in self.observers.iter_mut() {
            observer.on_script_breakpoint(node, line, column)?;
        }
        Ok(())
    }
}

pub(crate) fn execute_tick(
    slots: &mut [Slot],
    blackboard: &mut Blackboard,
    observers: &mut [Box<dyn Observer>],
    runtime: Runtime<'_>,
    tick_seq: u64,
    id: NodeId,
) -> Result<TickOutcome, NodeError> {
    let Runtime {
        clock,
        executor,
        started_at,
        wake_up,
        port_values,
    } = runtime;
    let idx = id.raw() as usize;
    let full_path = slots[idx].full_path.clone();

    // 1. guards
    let mut guards = std::mem::take(&mut slots[idx].guards);
    let was_running = slots[idx].state == NodeState::Running;
    let guard_result = catch_unwind(AssertUnwindSafe(|| {
        let mut ctx = RuntimeCtx {
            id,
            slots,
            blackboard,
            observers,
            clock,
            executor,
            started_at,
            wake_up,
            tick_seq,
            port_values,
        };
        let mut out: Result<Option<GuardOutcome>, NodeError> = Ok(None);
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
    }));
    slots[idx].guards = guards;
    let guard_result = match guard_result {
        Ok(result) => result,
        Err(payload) => resume_unwind(payload),
    };

    match guard_result {
        Err(err) => {
            let had_path = err.node().is_some();
            let err = ensure_path(err, &full_path);
            if !had_path {
                emit_node_error(observers, clock, started_at, id, &err);
            }
            return Err(err);
        }
        Ok(Some(outcome)) => {
            if slots[idx].state == NodeState::Running {
                halt_node(
                    slots,
                    blackboard,
                    observers,
                    Runtime {
                        clock,
                        executor,
                        started_at,
                        wake_up,
                        port_values,
                    },
                    tick_seq,
                    id,
                )?;
            }
            let post_status = match outcome {
                GuardOutcome::Skip => None,
                GuardOutcome::Failure => Some(Status::Failure),
                GuardOutcome::Success => Some(Status::Success),
                GuardOutcome::Continue => unreachable!(),
            };
            let final_status = if let Some(status) = post_status {
                let mut hooks = std::mem::take(&mut slots[idx].hooks);
                let after_result = catch_unwind(AssertUnwindSafe(|| {
                    let mut ctx = RuntimeCtx {
                        id,
                        slots,
                        blackboard,
                        observers,
                        clock,
                        executor,
                        started_at,
                        wake_up,
                        tick_seq,
                        port_values,
                    };
                    let mut current = status;
                    let mut out: Result<Status, NodeError> = Ok(current);
                    for hook in hooks.iter_mut() {
                        match hook.after_tick_with_duration(&mut ctx, current, Duration::ZERO) {
                            Ok(Some(updated)) => {
                                current = updated;
                                out = Ok(updated);
                            }
                            Ok(None) => {}
                            Err(err) => {
                                out = Err(err);
                                break;
                            }
                        }
                    }
                    out
                }));
                slots[idx].hooks = hooks;
                let after_result = match after_result {
                    Ok(result) => result,
                    Err(payload) => resume_unwind(payload),
                };
                match after_result {
                    Ok(status) => Some(status),
                    Err(err) => {
                        let had_path = err.node().is_some();
                        let err = ensure_path(err, &full_path);
                        if !had_path {
                            emit_node_error(observers, clock, started_at, id, &err);
                        }
                        return Err(err);
                    }
                }
            } else {
                None
            };
            let (new_state, tick_outcome) = match final_status {
                Some(status) => (NodeState::from(status), TickOutcome::from(status)),
                None => (NodeState::Skipped, TickOutcome::Skipped),
            };
            set_state(slots, observers, clock, started_at, tick_seq, id, new_state);
            return Ok(tick_outcome);
        }
        Ok(None) => {}
    }

    // 2. before_tick hooks
    let mut hooks = std::mem::take(&mut slots[idx].hooks);
    let before_result = catch_unwind(AssertUnwindSafe(|| {
        let mut ctx = RuntimeCtx {
            id,
            slots,
            blackboard,
            observers,
            clock,
            executor,
            started_at,
            wake_up,
            tick_seq,
            port_values,
        };
        let mut out: Result<(), NodeError> = Ok(());
        for hook in hooks.iter_mut() {
            if let Err(err) = hook.before_tick(&mut ctx) {
                out = Err(err);
                break;
            }
        }
        out
    }));
    slots[idx].hooks = hooks;
    let before_result = match before_result {
        Ok(result) => result,
        Err(payload) => resume_unwind(payload),
    };
    if let Err(err) = before_result {
        let had_path = err.node().is_some();
        let err = ensure_path(err, &full_path);
        if !had_path {
            emit_node_error(observers, clock, started_at, id, &err);
        }
        return Err(err);
    }

    // 3. node.tick
    let mut node = slots[idx].node.take().expect("node slot is empty");
    let tick_started = clock.now();
    let tick_result = catch_unwind(AssertUnwindSafe(|| {
        let mut ctx = RuntimeCtx {
            id,
            slots,
            blackboard,
            observers,
            clock,
            executor,
            started_at,
            wake_up,
            tick_seq,
            port_values,
        };
        node.tick(&mut ctx)
    }));
    let tick_finished = clock.now();
    let node_tick_duration = tick_finished.saturating_duration_since(tick_started);
    slots[idx].node = Some(node);
    let tick_result = match tick_result {
        Ok(result) => result,
        Err(payload) => resume_unwind(payload),
    };
    let status = match tick_result {
        Ok(status) => {
            if let Some(callback) = slots[idx].tick_monitor.as_mut() {
                callback(&TickMonitorInfo {
                    node: id,
                    status,
                    duration: node_tick_duration,
                    timestamp: tick_finished,
                    tick_seq,
                });
            }
            status
        }
        Err(err) => {
            let had_path = err.node().is_some();
            let err = ensure_path(err, &full_path);
            if !had_path {
                emit_node_error(observers, clock, started_at, id, &err);
            }
            return Err(err);
        }
    };

    // 4. after_tick hooks
    let mut hooks = std::mem::take(&mut slots[idx].hooks);
    let after_result = catch_unwind(AssertUnwindSafe(|| {
        let mut ctx = RuntimeCtx {
            id,
            slots,
            blackboard,
            observers,
            clock,
            executor,
            started_at,
            wake_up,
            tick_seq,
            port_values,
        };
        let mut current = status;
        let mut out: Result<Status, NodeError> = Ok(current);
        for hook in hooks.iter_mut() {
            match hook.after_tick_with_duration(&mut ctx, current, node_tick_duration) {
                Ok(Some(updated)) => {
                    current = updated;
                    out = Ok(updated);
                }
                Ok(None) => {}
                Err(err) => {
                    out = Err(err);
                    break;
                }
            }
        }
        out
    }));
    slots[idx].hooks = hooks;
    let after_result = match after_result {
        Ok(result) => result,
        Err(payload) => resume_unwind(payload),
    };
    let status = match after_result {
        Ok(status) => status,
        Err(err) => {
            let had_path = err.node().is_some();
            let err = ensure_path(err, &full_path);
            if !had_path {
                emit_node_error(observers, clock, started_at, id, &err);
            }
            return Err(err);
        }
    };

    // 5. state update
    set_state(
        slots,
        observers,
        clock,
        started_at,
        tick_seq,
        id,
        NodeState::from(status),
    );
    Ok(TickOutcome::from(status))
}

pub(crate) fn halt_node(
    slots: &mut [Slot],
    blackboard: &mut Blackboard,
    observers: &mut [Box<dyn Observer>],
    runtime: Runtime<'_>,
    tick_seq: u64,
    id: NodeId,
) -> Result<(), NodeError> {
    let Runtime {
        clock,
        executor,
        started_at,
        wake_up,
        port_values,
    } = runtime;
    let idx = id.raw() as usize;
    let full_path = slots[idx].full_path.clone();

    if slots[idx].state != NodeState::Running {
        set_state(
            slots,
            observers,
            clock,
            started_at,
            tick_seq,
            id,
            NodeState::Idle,
        );
        return Ok(());
    }

    let mut node = slots[idx].node.take().expect("node slot is empty");
    let halt_result = catch_unwind(AssertUnwindSafe(|| {
        let mut ctx = RuntimeCtx {
            id,
            slots,
            blackboard,
            observers,
            clock,
            executor,
            started_at,
            wake_up,
            tick_seq,
            port_values,
        };
        node.halt(&mut ctx)
    }));
    slots[idx].node = Some(node);
    let halt_result = match halt_result {
        Ok(result) => result,
        Err(payload) => {
            set_state(
                slots,
                observers,
                clock,
                started_at,
                tick_seq,
                id,
                NodeState::Idle,
            );
            resume_unwind(payload)
        }
    };

    if let Err(err) = halt_result {
        set_state(
            slots,
            observers,
            clock,
            started_at,
            tick_seq,
            id,
            NodeState::Idle,
        );
        let had_path = err.node().is_some();
        let err = ensure_path(err, &full_path);
        if !had_path {
            emit_node_error(observers, clock, started_at, id, &err);
        }
        return Err(err);
    }

    let mut hooks = std::mem::take(&mut slots[idx].hooks);
    let hook_result = catch_unwind(AssertUnwindSafe(|| {
        let mut ctx = RuntimeCtx {
            id,
            slots,
            blackboard,
            observers,
            clock,
            executor,
            started_at,
            wake_up,
            tick_seq,
            port_values,
        };
        let mut out: Result<(), NodeError> = Ok(());
        for hook in hooks.iter_mut() {
            if let Err(err) = hook.after_halt(&mut ctx) {
                out = Err(err);
                break;
            }
        }
        out
    }));
    slots[idx].hooks = hooks;
    let hook_result = match hook_result {
        Ok(result) => result,
        Err(payload) => {
            set_state(
                slots,
                observers,
                clock,
                started_at,
                tick_seq,
                id,
                NodeState::Idle,
            );
            resume_unwind(payload)
        }
    };
    if let Err(err) = hook_result {
        set_state(
            slots,
            observers,
            clock,
            started_at,
            tick_seq,
            id,
            NodeState::Idle,
        );
        let had_path = err.node().is_some();
        let err = ensure_path(err, &full_path);
        if !had_path {
            emit_node_error(observers, clock, started_at, id, &err);
        }
        return Err(err);
    }

    set_state(
        slots,
        observers,
        clock,
        started_at,
        tick_seq,
        id,
        NodeState::Idle,
    );
    Ok(())
}
