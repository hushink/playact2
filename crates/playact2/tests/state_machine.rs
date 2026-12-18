mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::{RecordingObserver, StubContext};
use playact2::*;

type Log = Arc<Mutex<Vec<String>>>;

fn new_log() -> Log {
    Arc::new(Mutex::new(Vec::new()))
}

fn entries(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}

struct TestNode {
    kind: NodeKind,
    on_tick: Box<dyn FnMut(&mut dyn NodeContext) -> Result<Status, NodeError> + Send>,
    on_halt: Box<dyn FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send>,
}

fn halt_all_children(ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
    for i in 0..ctx.child_count() {
        ctx.halt_child(i)?;
    }
    Ok(())
}

fn tick_first_child(ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
    Ok(match ctx.tick_child(0)? {
        TickOutcome::Running => Status::Running,
        TickOutcome::Success => Status::Success,
        TickOutcome::Failure => Status::Failure,
        TickOutcome::Skipped => Status::Skipped,
    })
}

impl TestNode {
    fn build(
        kind: NodeKind,
        label: &'static str,
        log: &Log,
        mut on_tick: impl FnMut(&mut dyn NodeContext) -> Result<Status, NodeError> + Send + 'static,
        mut on_halt: impl FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send + 'static,
    ) -> Self {
        let log_tick = Arc::clone(log);
        let log_halt = Arc::clone(log);
        Self {
            kind,
            on_tick: Box::new(move |ctx| {
                log_tick.lock().unwrap().push(format!("tick:{label}"));
                on_tick(ctx)
            }),
            on_halt: Box::new(move |ctx| {
                log_halt.lock().unwrap().push(format!("halt:{label}"));
                on_halt(ctx)
            }),
        }
    }

    fn leaf(
        label: &'static str,
        log: &Log,
        on_tick: impl FnMut(&mut dyn NodeContext) -> Result<Status, NodeError> + Send + 'static,
    ) -> Self {
        Self::build(NodeKind::Action, label, log, on_tick, |_| Ok(()))
    }

    fn leaf_with_halt(
        label: &'static str,
        log: &Log,
        on_tick: impl FnMut(&mut dyn NodeContext) -> Result<Status, NodeError> + Send + 'static,
        on_halt: impl FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send + 'static,
    ) -> Self {
        Self::build(NodeKind::Action, label, log, on_tick, on_halt)
    }

    fn control(
        label: &'static str,
        log: &Log,
        on_tick: impl FnMut(&mut dyn NodeContext) -> Result<Status, NodeError> + Send + 'static,
    ) -> Self {
        Self::build(NodeKind::Control, label, log, on_tick, halt_all_children)
    }
}

impl Node for TestNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        (self.on_tick)(ctx)
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        (self.on_halt)(ctx)
    }

    fn kind(&self) -> NodeKind {
        self.kind
    }
}

struct CallbackGuard {
    f: Box<dyn FnMut(&mut dyn NodeContext) -> Result<GuardOutcome, NodeError> + Send>,
}

impl CallbackGuard {
    fn new(
        f: impl FnMut(&mut dyn NodeContext) -> Result<GuardOutcome, NodeError> + Send + 'static,
    ) -> Self {
        Self { f: Box::new(f) }
    }
}

impl Guard for CallbackGuard {
    fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        (self.f)(ctx)
    }
}

#[derive(Default)]
struct TestHook {
    before: Option<Box<dyn FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send>>,
    after: Option<Box<dyn FnMut(&mut dyn NodeContext, Status) -> Result<(), NodeError> + Send>>,
    after_halt: Option<Box<dyn FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send>>,
}

impl TestHook {
    fn new() -> Self {
        Self::default()
    }

    fn on_before(
        mut self,
        f: impl FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send + 'static,
    ) -> Self {
        self.before = Some(Box::new(f));
        self
    }

    fn on_after(
        mut self,
        f: impl FnMut(&mut dyn NodeContext, Status) -> Result<(), NodeError> + Send + 'static,
    ) -> Self {
        self.after = Some(Box::new(f));
        self
    }

    fn on_after_halt(
        mut self,
        f: impl FnMut(&mut dyn NodeContext) -> Result<(), NodeError> + Send + 'static,
    ) -> Self {
        self.after_halt = Some(Box::new(f));
        self
    }
}

impl Hook for TestHook {
    fn before_tick(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        match &mut self.before {
            Some(f) => f(ctx),
            None => Ok(()),
        }
    }

    fn after_tick(&mut self, ctx: &mut dyn NodeContext, status: Status) -> Result<(), NodeError> {
        match &mut self.after {
            Some(f) => f(ctx, status),
            None => Ok(()),
        }
    }

    fn after_halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        match &mut self.after_halt {
            Some(f) => f(ctx),
            None => Ok(()),
        }
    }
}

#[test]
fn leaf_tick_transitions_and_observer_events() {
    let log = new_log();
    let (observer, events) = RecordingObserver::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(node(TestNode::leaf("leaf", &log, |_| Ok(Status::Success))).named("leaf"))
        .unwrap();
    let root = tree.root_id();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.state(root), NodeState::Success);
    {
        let ev = events.borrow();
        assert_eq!(ev.len(), 3);
        assert!(matches!(
            ev[0],
            ObserverEvent::TreeTickStarted { sequence: 1 }
        ));
        match &ev[1] {
            ObserverEvent::NodeStateChanged(c) => {
                assert_eq!(c.node, root);
                assert_eq!(c.old, NodeState::Idle);
                assert_eq!(c.new, NodeState::Success);
                assert_eq!(c.tick_seq, 1);
            }
            other => panic!("unexpected event: {other:?}"),
        }
        match &ev[2] {
            ObserverEvent::TreeTickFinished {
                sequence: 1,
                root_state: NodeState::Success,
            } => {}
            other => panic!("unexpected event: {other:?}"),
        }
    }

    // Same state: no duplicate NodeStateChanged event
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let ev = events.borrow();
    assert_eq!(ev.len(), 5);
    assert!(matches!(
        ev[3],
        ObserverEvent::TreeTickStarted { sequence: 2 }
    ));
    match &ev[4] {
        ObserverEvent::TreeTickFinished {
            sequence: 2,
            root_state: NodeState::Success,
        } => {}
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn running_node_re_ticked_until_success() {
    let log = new_log();
    let (observer, events) = RecordingObserver::new();
    let ticks = Arc::new(AtomicUsize::new(0));
    let ticks_for_node = Arc::clone(&ticks);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(
            node(TestNode::leaf("leaf", &log, move |_| {
                let n = ticks_for_node.fetch_add(1, Ordering::SeqCst);
                Ok(if n == 0 {
                    Status::Running
                } else {
                    Status::Success
                })
            }))
            .named("leaf"),
        )
        .unwrap();
    let root = tree.root_id();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.state(root), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.state(root), NodeState::Success);
    assert_eq!(ticks.load(Ordering::SeqCst), 2);

    let ev = events.borrow();
    let states: Vec<(NodeState, NodeState, u64)> = ev
        .iter()
        .filter_map(|e| match e {
            ObserverEvent::NodeStateChanged(c) => Some((c.old, c.new, c.tick_seq)),
            _ => None,
        })
        .collect();
    assert_eq!(
        states,
        vec![
            (NodeState::Idle, NodeState::Running, 1),
            (NodeState::Running, NodeState::Success, 2)
        ]
    );
}

#[test]
fn halt_propagates_to_running_children_and_resets_states() {
    let log = new_log();
    let (observer, events) = RecordingObserver::new();
    let halt_calls = Arc::new(AtomicUsize::new(0));
    let halt_calls_for_child = Arc::clone(&halt_calls);

    let root_builder = node(TestNode::control("root", &log, tick_first_child))
        .named("root")
        .child(
            node(TestNode::leaf_with_halt(
                "child",
                &log,
                |_| Ok(Status::Running),
                move |_| {
                    halt_calls_for_child.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            ))
            .named("child"),
        );
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(root_builder)
        .unwrap();
    let root = tree.root_id();
    let child = tree.node_id("root/child").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.state(root), NodeState::Running);
    assert_eq!(tree.state(child), NodeState::Running);

    tree.halt().unwrap();
    assert_eq!(tree.state(root), NodeState::Idle);
    assert_eq!(tree.state(child), NodeState::Idle);
    assert_eq!(halt_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        entries(&log),
        vec!["tick:root", "tick:child", "halt:root", "halt:child"]
    );

    let ev = events.borrow();
    let transitions: Vec<(NodeId, NodeState, NodeState)> = ev
        .iter()
        .filter_map(|e| match e {
            ObserverEvent::NodeStateChanged(c) => Some((c.node, c.old, c.new)),
            _ => None,
        })
        .collect();
    assert_eq!(
        transitions,
        vec![
            (child, NodeState::Idle, NodeState::Running),
            (root, NodeState::Idle, NodeState::Running),
            (child, NodeState::Running, NodeState::Idle),
            (root, NodeState::Running, NodeState::Idle),
        ]
    );
}

#[test]
fn halt_resets_completed_node_without_calling_halt() {
    let log = new_log();
    let mut tree = TreeBuilder::new()
        .build(node(TestNode::leaf("leaf", &log, |_| Ok(Status::Success))).named("leaf"))
        .unwrap();
    let root = tree.root_id();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    tree.halt().unwrap();
    assert_eq!(tree.state(root), NodeState::Idle);
    assert_eq!(entries(&log), vec!["tick:leaf"]);
}

#[test]
fn tick_error_propagates_with_node_path_and_single_error_event() {
    let log = new_log();
    let (observer, events) = RecordingObserver::new();
    let root_builder = node(TestNode::control("root", &log, tick_first_child))
        .named("root")
        .child(node(TestNode::leaf("bad", &log, |_| Err(NodeError::new("boom")))).named("bad"));
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(root_builder)
        .unwrap();
    let root = tree.root_id();
    let bad = tree.node_id("root/bad").unwrap();

    let err = match tree.tick_once() {
        Ok(state) => panic!("expected error, got {state:?}"),
        Err(err) => err,
    };
    match &err {
        Error::Node(node_err) => {
            assert_eq!(node_err.node(), Some("root/bad"));
            assert_eq!(node_err.to_string(), "node 'root/bad': boom");
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(tree.state(root), NodeState::Idle);
    assert_eq!(tree.state(bad), NodeState::Idle);

    let ev = events.borrow();
    assert_eq!(ev.len(), 2);
    assert!(matches!(
        ev[0],
        ObserverEvent::TreeTickStarted { sequence: 1 }
    ));
    match &ev[1] {
        ObserverEvent::NodeError(e) => {
            assert_eq!(e.node, bad);
            assert_eq!(e.message, "node 'root/bad': boom");
        }
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn halt_error_resets_state_and_skips_after_halt_hook() {
    let log = new_log();
    let hook_log = Arc::clone(&log);
    let (observer, events) = RecordingObserver::new();
    let root_builder = node(TestNode::leaf_with_halt(
        "leaf",
        &log,
        |_| Ok(Status::Running),
        |_| Err(NodeError::new("halt boom")),
    ))
    .named("leaf")
    .with_hook(Box::new(TestHook::new().on_after_halt(move |_| {
        hook_log.lock().unwrap().push("after_halt".into());
        Ok(())
    })));
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(root_builder)
        .unwrap();
    let root = tree.root_id();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    let err = match tree.halt() {
        Ok(()) => panic!("expected halt error"),
        Err(err) => err,
    };
    match &err {
        Error::Node(node_err) => {
            assert_eq!(node_err.node(), Some("leaf"));
            assert_eq!(node_err.to_string(), "node 'leaf': halt boom");
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(tree.state(root), NodeState::Idle);
    assert!(!entries(&log).contains(&"after_halt".to_string()));

    let ev = events.borrow();
    let has_running_to_idle = ev.iter().any(|e| {
        matches!(
            e,
            ObserverEvent::NodeStateChanged(c)
                if c.node == root && c.old == NodeState::Running && c.new == NodeState::Idle
        )
    });
    assert!(has_running_to_idle);
    assert!(
        ev.iter()
            .any(|e| matches!(e, ObserverEvent::NodeError(e) if e.node == root))
    );
}

#[test]
fn guard_skip_sets_skipped_without_calling_tick() {
    let log = new_log();
    let (observer, events) = RecordingObserver::new();
    let root_builder = node(TestNode::leaf("leaf", &log, |_| Ok(Status::Success)))
        .named("leaf")
        .with_guard(Box::new(CallbackGuard::new(|_| Ok(GuardOutcome::Skip))));
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(root_builder)
        .unwrap();
    let root = tree.root_id();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(tree.state(root), NodeState::Skipped);
    assert!(entries(&log).is_empty());

    let ev = events.borrow();
    match &ev[1] {
        ObserverEvent::NodeStateChanged(c) => {
            assert_eq!(c.node, root);
            assert_eq!(c.old, NodeState::Idle);
            assert_eq!(c.new, NodeState::Skipped);
            assert_eq!(c.tick_seq, 1);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    match &ev[2] {
        ObserverEvent::TreeTickFinished {
            sequence: 1,
            root_state: NodeState::Skipped,
        } => {}
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn guard_failure_sets_failure_without_calling_tick() {
    let log = new_log();
    let root_builder = node(TestNode::leaf("leaf", &log, |_| Ok(Status::Success)))
        .named("leaf")
        .with_guard(Box::new(CallbackGuard::new(|_| Ok(GuardOutcome::Failure))));
    let mut tree = TreeBuilder::new().build(root_builder).unwrap();
    let root = tree.root_id();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(tree.state(root), NodeState::Failure);
    assert!(entries(&log).is_empty());
}

#[test]
fn guards_run_in_order_and_first_short_circuit_wins() {
    let log = new_log();
    let g1_log = Arc::clone(&log);
    let g2_log = Arc::clone(&log);
    let root_builder = node(TestNode::leaf("leaf", &log, |_| Ok(Status::Success)))
        .named("leaf")
        .with_guard(Box::new(CallbackGuard::new(move |_| {
            g1_log.lock().unwrap().push("guard1".into());
            Ok(GuardOutcome::Continue)
        })))
        .with_guard(Box::new(CallbackGuard::new(move |_| {
            g2_log.lock().unwrap().push("guard2".into());
            Ok(GuardOutcome::Skip)
        })));
    let mut tree = TreeBuilder::new().build(root_builder).unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(entries(&log), vec!["guard1", "guard2"]);
}

#[test]
fn guard_error_propagates_without_running_tick_or_later_guards() {
    let log = new_log();
    let second_log = Arc::clone(&log);
    let (observer, events) = RecordingObserver::new();
    let root_builder = node(TestNode::leaf("leaf", &log, |_| Ok(Status::Success)))
        .named("leaf")
        .with_guard(Box::new(CallbackGuard::new(|_| {
            Err(NodeError::new("guard boom"))
        })))
        .with_guard(Box::new(CallbackGuard::new(move |_| {
            second_log.lock().unwrap().push("guard2".into());
            Ok(GuardOutcome::Continue)
        })));
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(root_builder)
        .unwrap();
    let root = tree.root_id();

    let err = match tree.tick_once() {
        Ok(state) => panic!("expected error, got {state:?}"),
        Err(err) => err,
    };
    match &err {
        Error::Node(e) => {
            assert_eq!(e.node(), Some("leaf"));
            assert_eq!(e.to_string(), "node 'leaf': guard boom");
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(tree.state(root), NodeState::Idle);
    assert!(entries(&log).is_empty());
    let ev = events.borrow();
    assert!(
        ev.iter()
            .any(|e| matches!(e, ObserverEvent::NodeError(e) if e.node == root))
    );
}

#[test]
fn guard_short_circuit_halts_a_running_node_first() {
    let log = new_log();
    let hook_log = Arc::clone(&log);
    let (observer, events) = RecordingObserver::new();
    let outcome = Arc::new(Mutex::new(GuardOutcome::Continue));
    let outcome_for_guard = Arc::clone(&outcome);
    let root_builder = node(TestNode::leaf_with_halt(
        "leaf",
        &log,
        |_| Ok(Status::Running),
        |_| Ok(()),
    ))
    .named("leaf")
    .with_guard(Box::new(CallbackGuard::new(move |_| {
        Ok(*outcome_for_guard.lock().unwrap())
    })))
    .with_hook(Box::new(TestHook::new().on_after_halt(move |_| {
        hook_log.lock().unwrap().push("after_halt".into());
        Ok(())
    })));
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(root_builder)
        .unwrap();
    let root = tree.root_id();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    *outcome.lock().unwrap() = GuardOutcome::Skip;
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(tree.state(root), NodeState::Skipped);
    assert_eq!(entries(&log), vec!["tick:leaf", "halt:leaf", "after_halt"]);

    let ev = events.borrow();
    let transitions: Vec<(NodeState, NodeState, u64)> = ev
        .iter()
        .filter_map(|e| match e {
            ObserverEvent::NodeStateChanged(c) => Some((c.old, c.new, c.tick_seq)),
            _ => None,
        })
        .collect();
    assert_eq!(
        transitions,
        vec![
            (NodeState::Idle, NodeState::Running, 1),
            (NodeState::Running, NodeState::Idle, 2),
            (NodeState::Idle, NodeState::Skipped, 2),
        ]
    );
}

#[test]
fn hooks_run_before_and_after_tick_with_status() {
    let log = new_log();
    let hook_log = Arc::clone(&log);
    let before_log = Arc::clone(&log);
    let after_log = Arc::clone(&log);
    let ticks = Arc::new(AtomicUsize::new(0));
    let ticks_for_node = Arc::clone(&ticks);

    let root_builder = node(TestNode::leaf("leaf", &log, move |_| {
        Ok(if ticks_for_node.fetch_add(1, Ordering::SeqCst) == 0 {
            Status::Running
        } else {
            Status::Success
        })
    }))
    .named("leaf")
    .with_hook(Box::new(
        TestHook::new()
            .on_before(move |_| {
                before_log.lock().unwrap().push("before".into());
                Ok(())
            })
            .on_after(move |_, status| {
                after_log.lock().unwrap().push(format!("after:{status:?}"));
                Ok(())
            })
            .on_after_halt(move |_| {
                hook_log.lock().unwrap().push("after_halt".into());
                Ok(())
            }),
    ));
    let mut tree = TreeBuilder::new().build(root_builder).unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    tree.halt().unwrap(); // Not Running: neither halt nor after_halt is called

    assert_eq!(
        entries(&log),
        vec![
            "before",
            "tick:leaf",
            "after:Running",
            "before",
            "tick:leaf",
            "after:Success",
        ]
    );
}

#[test]
fn after_halt_hook_runs_when_halting_running_node() {
    let log = new_log();
    let hook_log = Arc::clone(&log);
    let root_builder = node(TestNode::leaf_with_halt(
        "leaf",
        &log,
        |_| Ok(Status::Running),
        |_| Ok(()),
    ))
    .named("leaf")
    .with_hook(Box::new(TestHook::new().on_after_halt(move |_| {
        hook_log.lock().unwrap().push("after_halt".into());
        Ok(())
    })));
    let mut tree = TreeBuilder::new().build(root_builder).unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert_eq!(entries(&log), vec!["tick:leaf", "halt:leaf", "after_halt"]);
}

#[test]
fn before_tick_hook_error_prevents_tick_and_keeps_state() {
    let log = new_log();
    let (observer, events) = RecordingObserver::new();
    let root_builder = node(TestNode::leaf("leaf", &log, |_| Ok(Status::Success)))
        .named("leaf")
        .with_hook(Box::new(
            TestHook::new().on_before(|_| Err(NodeError::new("hook boom"))),
        ));
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(root_builder)
        .unwrap();
    let root = tree.root_id();

    let err = match tree.tick_once() {
        Ok(state) => panic!("expected error, got {state:?}"),
        Err(err) => err,
    };
    match &err {
        Error::Node(e) => assert_eq!(e.to_string(), "node 'leaf': hook boom"),
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(tree.state(root), NodeState::Idle);
    assert!(entries(&log).is_empty());
    assert!(
        events
            .borrow()
            .iter()
            .any(|e| matches!(e, ObserverEvent::NodeError(e) if e.node == root))
    );
}

#[test]
fn after_tick_hook_error_does_not_update_state() {
    let log = new_log();
    let root_builder = node(TestNode::leaf("leaf", &log, |_| Ok(Status::Success)))
        .named("leaf")
        .with_hook(Box::new(
            TestHook::new().on_after(|_, _| Err(NodeError::new("after boom"))),
        ));
    let mut tree = TreeBuilder::new().build(root_builder).unwrap();
    let root = tree.root_id();

    let err = match tree.tick_once() {
        Ok(state) => panic!("expected error, got {state:?}"),
        Err(err) => err,
    };
    match &err {
        Error::Node(e) => assert_eq!(e.to_string(), "node 'leaf': after boom"),
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(tree.state(root), NodeState::Idle);
    assert_eq!(entries(&log), vec!["tick:leaf"]);
}

#[test]
fn child_index_out_of_bounds_returns_error() {
    let log = new_log();
    let root_builder = node(TestNode::control("root", &log, |ctx| {
        ctx.tick_child(3)?;
        Ok(Status::Success)
    }))
    .named("root")
    .child(node(TestNode::leaf("dummy", &log, |_| Ok(Status::Success))).named("dummy"));
    let mut tree = TreeBuilder::new().build(root_builder).unwrap();
    let root = tree.root_id();
    let err = match tree.tick_once() {
        Ok(state) => panic!("expected error, got {state:?}"),
        Err(err) => err,
    };
    match &err {
        Error::Node(e) => {
            assert_eq!(e.node(), Some("root"));
            assert!(e.to_string().contains("out of bounds"));
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(tree.state(root), NodeState::Idle);
}

// StubContext is only used to ensure the common module is referenced (other test files use it).
#[test]
fn stub_context_still_compiles() {
    let ctx = StubContext::new();
    assert_eq!(ctx.child_count(), 0);
}
