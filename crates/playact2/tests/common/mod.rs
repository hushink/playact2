#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use playact2::{
    Blackboard, BlackboardMut, Clock, Executor, Node, NodeContext, NodeError, NodeId, NodeKind,
    Observer, ObserverEvent, Status, SystemClock, ThreadExecutor, TickOutcome,
};

/// Test observer that records all observer events.
pub struct RecordingObserver {
    pub events: Rc<RefCell<Vec<ObserverEvent>>>,
}

impl RecordingObserver {
    pub fn new() -> (Self, Rc<RefCell<Vec<ObserverEvent>>>) {
        let events = Rc::new(RefCell::new(Vec::new()));
        (
            Self {
                events: Rc::clone(&events),
            },
            events,
        )
    }
}

impl Observer for RecordingObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        self.events.borrow_mut().push(event.clone());
    }
}

/// Stub context that directly drives ports/Observers (no children).
pub struct StubContext {
    pub id: NodeId,
    pub name: String,
    pub full_path: String,
    pub blackboard: Blackboard,
    pub observers: Vec<Box<dyn Observer>>,
    pub clock: Box<dyn Clock>,
    pub executor: Box<dyn Executor>,
    started_at: std::time::Instant,
}

impl StubContext {
    pub fn new() -> Self {
        Self {
            id: NodeId::new(0),
            name: "stub".to_string(),
            full_path: "stub".to_string(),
            blackboard: Blackboard::new(),
            observers: Vec::new(),
            clock: Box::new(SystemClock::new()),
            executor: Box::new(ThreadExecutor::new()),
            started_at: std::time::Instant::now(),
        }
    }
}

impl NodeContext for StubContext {
    fn node_id(&self) -> NodeId {
        self.id
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn full_path(&self) -> &str {
        &self.full_path
    }

    fn child_count(&self) -> usize {
        0
    }

    fn tick_child(&mut self, _index: usize) -> Result<TickOutcome, NodeError> {
        Err(NodeError::new("stub context has no children"))
    }

    fn halt_child(&mut self, _index: usize) -> Result<(), NodeError> {
        Err(NodeError::new("stub context has no children"))
    }

    fn blackboard(&self) -> &Blackboard {
        &self.blackboard
    }

    fn blackboard_mut(&mut self) -> BlackboardMut<'_> {
        BlackboardMut::tracked(
            &mut self.blackboard,
            &mut self.observers,
            self.clock.as_ref(),
            self.started_at,
        )
    }

    fn notify(&mut self, event: ObserverEvent) {
        for observer in &mut self.observers {
            observer.on_event(&event);
        }
    }

    fn clock(&self) -> &dyn Clock {
        self.clock.as_ref()
    }

    fn executor(&self) -> &dyn Executor {
        self.executor.as_ref()
    }
}

/// Scripted test node: returns preset statuses in order (repeats the last one once exhausted) and counts ticks/halts.
pub struct ScriptState {
    script: Mutex<VecDeque<Status>>,
    last: Status,
    ticks: AtomicUsize,
    halts: AtomicUsize,
}

#[derive(Clone)]
pub struct ScriptHandle(Arc<ScriptState>);

impl ScriptHandle {
    pub fn ticks(&self) -> usize {
        self.0.ticks.load(Ordering::SeqCst)
    }

    pub fn halts(&self) -> usize {
        self.0.halts.load(Ordering::SeqCst)
    }
}

pub struct ScriptNode {
    kind: NodeKind,
    state: Arc<ScriptState>,
}

impl ScriptNode {
    pub fn new(kind: NodeKind, states: &[Status]) -> (Self, ScriptHandle) {
        let last = *states.last().unwrap_or(&Status::Success);
        let state = Arc::new(ScriptState {
            script: Mutex::new(states.iter().copied().collect()),
            last,
            ticks: AtomicUsize::new(0),
            halts: AtomicUsize::new(0),
        });
        (
            Self {
                kind,
                state: Arc::clone(&state),
            },
            ScriptHandle(state),
        )
    }

    pub fn leaf(states: &[Status]) -> (Self, ScriptHandle) {
        Self::new(NodeKind::Action, states)
    }
}

impl Node for ScriptNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.state.ticks.fetch_add(1, Ordering::SeqCst);
        let mut script = self.state.script.lock().unwrap();
        Ok(script.pop_front().unwrap_or(self.state.last))
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.state.halts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        self.kind
    }
}
