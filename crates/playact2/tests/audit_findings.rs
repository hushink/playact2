use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use playact2::*;

mod common;
use common::ScriptNode;

fn port(name: &str, value: &str) -> PortValueDef {
    PortValueDef {
        port: name.into(),
        value: value.into(),
    }
}

#[derive(Clone)]
struct ManualClock {
    base: Instant,
    elapsed: Arc<Mutex<Duration>>,
}

impl ManualClock {
    fn new() -> Self {
        Self {
            base: Instant::now(),
            elapsed: Arc::new(Mutex::new(Duration::ZERO)),
        }
    }

    fn advance(&self, duration: Duration) {
        *self.elapsed.lock().unwrap() += duration;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        self.base + *self.elapsed.lock().unwrap()
    }
}

struct SkipGuard;

impl Guard for SkipGuard {
    fn check(&mut self, _ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        Ok(GuardOutcome::Skip)
    }
}

struct HaltFailNode {
    halt_calls: Arc<AtomicUsize>,
    fail_halt: bool,
}

impl Node for HaltFailNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Running)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.halt_calls.fetch_add(1, Ordering::SeqCst);
        if self.fail_halt {
            Err(NodeError::new("halt failed"))
        } else {
            Ok(())
        }
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn consume_queue_resumed_failure_stops_consumption_and_keeps_item() {
    let queue = Arc::new(Mutex::new(VecDeque::from([1, 2])));
    let mut bb = Blackboard::new();
    bb.set(&Key::<SharedQueue<i32>>::new("q"), Arc::clone(&queue))
        .unwrap();
    let consume = ConsumeQueue::<i32>::from_port_values(&[
        port("queue", "{q}"),
        port("popped_item", "{item}"),
    ])
    .unwrap();
    let (child, _) =
        ScriptNode::leaf(&[Status::Running, Status::Failure, Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(consume).child(node(child)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(queue.lock().unwrap().len(), 1);
}

#[test]
fn parallel_halt_continues_after_child_halt_error() {
    let c0_calls = Arc::new(AtomicUsize::new(0));
    let c1_calls = Arc::new(AtomicUsize::new(0));
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::default())
                .named("p")
                .child(
                    node(HaltFailNode {
                        halt_calls: Arc::clone(&c0_calls),
                        fail_halt: true,
                    })
                    .named("c0"),
                )
                .child(
                    node(HaltFailNode {
                        halt_calls: Arc::clone(&c1_calls),
                        fail_halt: false,
                    })
                    .named("c1"),
                ),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert!(tree.halt().is_err());
    assert_eq!(c0_calls.load(Ordering::SeqCst), 1);
    assert_eq!(c1_calls.load(Ordering::SeqCst), 1);
    let c1 = tree.node_id("p/c1").unwrap();
    assert_eq!(tree.state(c1), NodeState::Idle);
}

#[test]
fn try_catch_halt_reads_config_error_without_leaving_children_running() {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut bb = Blackboard::new();
    bb.set(&Key::<String>::new("bad"), "not-a-bool".into())
        .unwrap();
    let node_instance = TryCatch::from_port_values(&[port("catch_on_halt", "{bad}")]).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(node_instance)
                .named("tc")
                .child(
                    node(HaltFailNode {
                        halt_calls: Arc::clone(&calls),
                        fail_halt: false,
                    })
                    .named("work"),
                )
                .child(node(AlwaysSuccess::new()).named("catch")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    let _ = tree.halt();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let work = tree.node_id("tc/work").unwrap();
    assert_eq!(tree.state(work), NodeState::Idle);
}

#[test]
fn parallel_terminates_when_children_are_done_including_guarded_skips() {
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::new(2, 3))
                .named("p")
                .child(node(AlwaysSuccess::new()).named("ok"))
                .child(
                    node(AlwaysSuccess::new())
                        .named("s1")
                        .with_guard(Box::new(SkipGuard)),
                )
                .child(
                    node(AlwaysSuccess::new())
                        .named("s2")
                        .with_guard(Box::new(SkipGuard)),
                ),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    for path in ["p/ok", "p/s1", "p/s2"] {
        let id = tree.node_id(path).unwrap();
        assert_eq!(tree.state(id), NodeState::Idle, "{path}");
    }
}

#[test]
fn repeat_and_retry_preserve_progress_when_child_is_skipped() {
    let (repeat_child, _) = ScriptNode::leaf(&[
        Status::Success,
        Status::Running,
        Status::Skipped,
        Status::Success,
        Status::Running,
    ]);
    let mut tree = TreeBuilder::new()
        .build(node(Repeat::new(2)).child(node(repeat_child)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    // Progress before the skip is preserved: one more success completes num_cycles=2.
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let (retry_child, _) = ScriptNode::leaf(&[
        Status::Failure,
        Status::Running,
        Status::Skipped,
        Status::Failure,
        Status::Running,
    ]);
    let mut tree = TreeBuilder::new()
        .build(node(RetryUntilSuccessful::new(2)).child(node(retry_child)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    // Attempt 1 already counted before the skip: the next failure exhausts num_attempts=2.
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

#[test]
fn restore_blackboard_keeps_sequence_ids_monotonic() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("a"), 1).unwrap();
    let mut tree = TreeBuilder::new().with_blackboard(bb).build(always_success()).unwrap();
    let backup = tree.blackboard_backup();
    tree.set_blackboard(&Key::<i32>::new("a"), 2).unwrap();
    tree.set_blackboard(&Key::<i32>::new("a"), 3).unwrap();
    assert_eq!(tree.blackboard().sequence_id("a"), Some(3));
    tree.restore_blackboard(&backup);
    tree.set_blackboard(&Key::<i32>::new("a"), 4).unwrap();
    assert_eq!(tree.blackboard().sequence_id("a"), Some(4));
}

struct ContinueGuard;

impl Guard for ContinueGuard {
    fn check(&mut self, _ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        Ok(GuardOutcome::Continue)
    }
}

struct NoopHook;

impl Hook for NoopHook {}

struct DummyCompiler;

impl ConditionCompiler for DummyCompiler {
    fn compile_precondition(
        &self,
        _kind: PreconditionKind,
        _script: &str,
    ) -> Result<Box<dyn Guard>, Error> {
        Ok(Box::new(ContinueGuard))
    }

    fn compile_postcondition(
        &self,
        _kind: PostconditionKind,
        _script: &str,
    ) -> Result<Box<dyn Hook>, Error> {
        Ok(Box::new(NoopHook))
    }
}

#[test]
fn condition_only_runtime_subtree_ref_needs_no_remapping_opt_in() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.set_condition_compiler(Arc::new(DummyCompiler));
    factory
        .register_tree_definition(TreeDefinition::new("Sub", NodeDef::new("AlwaysSuccess")))
        .unwrap();
    let main = TreeDefinition::new(
        "Main",
        NodeDef::subtree_ref("Sub")
            .with_instance_name("call")
            .with_port("_failureIf", "x"),
    );
    let mut tree = factory.instantiate_tree(&main).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn dropping_status_subscription_releases_captured_callback() {
    let mut tree = TreeBuilder::new().build(always_success()).unwrap();
    let payload = Arc::new(1234u32);
    let weak = Arc::downgrade(&payload);
    let root = tree.root_id();
    let subscription = tree
        .subscribe_status_change(root, move |_, _| {
            let _ = &payload;
        })
        .unwrap();
    drop(subscription);
    assert!(weak.upgrade().is_none(), "captured callback was not released");
}

#[test]
fn manual_selector_does_not_cache_invalid_selection() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("choice"), 5).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(ManualSelector::new(true).with_selection_key("choice"))
                .child(node(AlwaysSuccess::new()).named("a"))
                .child(node(AlwaysSuccess::new()).named("b")),
        )
        .unwrap();
    assert!(tree.tick_once().is_err());
    tree.set_blackboard(&Key::<i64>::new("choice"), 0).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

struct PanicOnceNode {
    panicked: bool,
}

impl Node for PanicOnceNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if !self.panicked {
            self.panicked = true;
            panic!("boom");
        }
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn panic_in_node_tick_restores_slot_for_later_use() {
    let mut tree = TreeBuilder::new()
        .build(node(PanicOnceNode { panicked: false }))
        .unwrap();
    let first = catch_unwind(AssertUnwindSafe(|| tree.tick_once()));
    assert!(first.is_err());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

struct PanicOnceGuard {
    panicked: bool,
}

impl Guard for PanicOnceGuard {
    fn check(&mut self, _ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        if !self.panicked {
            self.panicked = true;
            panic!("guard boom");
        }
        Ok(GuardOutcome::Skip)
    }
}

#[test]
fn panic_in_guard_restores_guards_for_later_use() {
    let mut tree = TreeBuilder::new()
        .build(
            node(AlwaysSuccess::new())
                .with_guard(Box::new(PanicOnceGuard { panicked: false })),
        )
        .unwrap();
    let first = catch_unwind(AssertUnwindSafe(|| tree.tick_once()));
    assert!(first.is_err());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
}

#[test]
fn wake_up_signal_handles_max_timeout_and_broadcasts_to_all_waiters() {
    let tree = TreeBuilder::new().build(always_success()).unwrap();
    let signal = tree.wake_up_signal();
    let thread = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(10));
        signal.emit();
    });
    assert!(tree.sleep(Duration::MAX));
    thread.join().unwrap();

    let signal = tree.wake_up_signal();
    let waiters: Vec<_> = (0..2)
        .map(|_| {
            let signal = signal.clone();
            std::thread::spawn(move || signal.wait_timeout(Duration::from_millis(300)))
        })
        .collect();
    std::thread::sleep(Duration::from_millis(20));
    signal.emit();
    for waiter in waiters {
        assert!(waiter.join().unwrap(), "all waiters must be woken by one emit");
    }
}

#[test]
fn checked_tree_accessors_do_not_panic_for_invalid_nodes() {
    let tree = TreeBuilder::new().build(always_success()).unwrap();
    let invalid = NodeId::new(999);
    assert_eq!(tree.try_state(invalid), None);
    assert_eq!(tree.try_full_path(invalid), None);
}

#[test]
fn sleep_and_timeout_clear_stale_timer_when_disabled() {
    let clock = ManualClock::new();
    let mut bb = Blackboard::new();
    bb.set(&Key::<u64>::new("wait"), 1000).unwrap();
    let sleep_node = Sleep::from_port_values(&[port("msec", "{wait}")]).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb.clone())
        .with_clock(Box::new(clock.clone()))
        .build(node(sleep_node))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_secs(2));
    tree.set_blackboard(&Key::<u64>::new("wait"), 0).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    tree.set_blackboard(&Key::<u64>::new("wait"), 500).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);

    let clock = ManualClock::new();
    let mut bb = Blackboard::new();
    bb.set(&Key::<u64>::new("wait"), 0).unwrap();
    let timeout_node = Timeout::from_port_values(&[port("msec", "{wait}")]).unwrap();
    let (child, _) = ScriptNode::leaf(&[Status::Running]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .with_clock(Box::new(clock.clone()))
        .build(node(timeout_node).child(node(child)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_secs(2));
    tree.set_blackboard(&Key::<u64>::new("wait"), 500).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
}

#[test]
fn queue_output_type_error_does_not_lose_popped_item() {
    let queue = Arc::new(Mutex::new(VecDeque::from([1])));
    let mut bb = Blackboard::new();
    bb.set(&Key::<SharedQueue<i32>>::new("q"), Arc::clone(&queue))
        .unwrap();
    bb.set(&Key::<String>::new("out"), "bad".into()).unwrap();
    let pop = PopFromQueue::<i32>::from_port_values(&[
        port("queue", "{q}"),
        port("popped_item", "{out}"),
    ])
    .unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(pop))
        .unwrap();
    assert!(tree.tick_once().is_err());
    assert_eq!(queue.lock().unwrap().len(), 1);
    tree.blackboard_mut().unset("out");
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.blackboard().get(&Key::<i32>::new("out")).unwrap(), Some(1));
}

#[test]
fn manual_selector_and_parallel_all_reset_children_on_terminal_paths() {
    let mut tree = TreeBuilder::new()
        .build(
            node(ManualSelector::new(false).with_selection("0"))
                .named("sel")
                .child(node(AlwaysSuccess::new()).named("child")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let child = tree.node_id("sel/child").unwrap();
    assert_eq!(tree.state(child), NodeState::Idle);

    let (s1, _) = ScriptNode::leaf(&[Status::Skipped]);
    let (s2, _) = ScriptNode::leaf(&[Status::Skipped]);
    let mut tree = TreeBuilder::new()
        .build(
            node(ParallelAll::new(1))
                .named("p")
                .child(node(s1).named("a"))
                .child(node(s2).named("b")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    let a = tree.node_id("p/a").unwrap();
    let b = tree.node_id("p/b").unwrap();
    assert_eq!(tree.state(a), NodeState::Idle);
    assert_eq!(tree.state(b), NodeState::Idle);
}

#[test]
fn factory_built_nodes_can_be_assembled_into_tree_builder() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let built = factory.build("AlwaysSuccess").unwrap();
    let mut tree = TreeBuilder::new()
        .build(NodeBuilder::from_boxed(built, "built".to_string()))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

struct FlushCountingObserver {
    flushes: Arc<AtomicUsize>,
}

impl Observer for FlushCountingObserver {
    fn on_event(&mut self, _event: &ObserverEvent) {}

    fn flush(&mut self) {
        self.flushes.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn tree_flushes_observers() {
    let flushes = Arc::new(AtomicUsize::new(0));
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(FlushCountingObserver {
            flushes: Arc::clone(&flushes),
        }))
        .build(always_success())
        .unwrap();
    tree.tick_once().unwrap();
    assert!(flushes.load(Ordering::SeqCst) >= 1);
    let before = flushes.load(Ordering::SeqCst);
    tree.flush_observers();
    assert_eq!(flushes.load(Ordering::SeqCst), before + 1);
}

#[test]
fn tree_builder_rejects_excessive_nesting_depth() {
    let mut builder = always_success();
    for _ in 0..300 {
        builder = seq().child(builder);
    }
    let err = TreeBuilder::new()
        .build(builder)
        .err()
        .expect("deeply nested builder must be rejected");
    assert!(err.to_string().contains("depth"), "{err}");
}

#[test]
fn runtime_subtree_expansion_depth_is_bounded() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
        .register_tree_definition(TreeDefinition::new("T0", NodeDef::new("AlwaysSuccess")))
        .unwrap();
    for index in 1..=260 {
        factory
            .register_tree_definition(TreeDefinition::new(
                format!("T{index}"),
                NodeDef::subtree_ref(format!("T{}", index - 1)),
            ))
            .unwrap();
    }
    let main = TreeDefinition::new("Main", NodeDef::subtree_ref("T260"));
    let err = factory
        .instantiate_tree(&main)
        .err()
        .expect("excessively deep runtime subtrees must be rejected");
    assert!(err.to_string().contains("depth"), "{err}");
}
