use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use playact2::*;

mod common;
use common::{RecordingObserver, ScriptNode};

fn port(name: &str, value: &str) -> PortValueDef {
    PortValueDef {
        port: name.into(),
        value: value.into(),
    }
}

struct FailOnceNode {
    failed: bool,
}

impl Node for FailOnceNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if !self.failed {
            self.failed = true;
            Err(NodeError::new("fail once"))
        } else {
            Ok(Status::Success)
        }
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn runtime_subtree_expansion_is_bounded_even_when_branching() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
        .register_tree_definition(TreeDefinition::new("T0", NodeDef::new("AlwaysSuccess")))
        .unwrap();
    for level in 1..=15 {
        let previous = format!("T{}", level - 1);
        let def = TreeDefinition::new(
            format!("T{level}"),
            NodeDef::new("Sequence")
                .with_child(NodeDef::subtree_ref(&previous))
                .with_child(NodeDef::subtree_ref(&previous)),
        );
        factory.register_tree_definition(def).unwrap();
    }
    let main = TreeDefinition::new("Main", NodeDef::subtree_ref("T15"));
    let err = match factory.instantiate_tree(&main) {
        Ok(_) => panic!("exponential subtree expansion must be rejected"),
        Err(err) => err,
    };
    assert!(err.to_string().contains("node limit"), "{err}");
}

#[test]
fn runtime_definition_depth_is_bounded() {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let mut factory = Factory::new();
            factory.register_builtins().unwrap();
            let mut allowed = NodeDef::new("AlwaysSuccess");
            for _ in 0..255 {
                allowed = NodeDef::new("Sequence").with_child(allowed);
            }
            assert!(
                factory.build_definition(&allowed).is_ok(),
                "depth 256 must be allowed"
            );

            let mut def = NodeDef::new("AlwaysSuccess");
            for _ in 0..300 {
                def = NodeDef::new("Sequence").with_child(def);
            }
            let err = match factory.build_definition(&def) {
                Ok(_) => panic!("deep definition must be rejected"),
                Err(err) => err,
            };
            assert!(err.to_string().contains("depth"), "{err}");
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn sequence_error_resets_progress_so_next_tick_restarts() {
    let (first, first_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            seq()
                .child(node(first).named("first"))
                .child(node(FailOnceNode { failed: false }).named("flaky")),
        )
        .unwrap();
    assert!(tree.tick_once().is_err());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        first_handle.ticks(),
        2,
        "sequence must restart from the first child after an error"
    );
}

#[test]
fn parallel_error_halts_running_sibling_and_resets_progress() {
    let (running, running_handle) = ScriptNode::leaf(&[Status::Running, Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::new(1, 1))
                .named("p")
                .child(node(running).named("running"))
                .child(node(FailOnceNode { failed: false }).named("flaky")),
        )
        .unwrap();
    assert!(tree.tick_once().is_err());
    let running_id = tree.node_id("p/running").unwrap();
    assert_eq!(tree.state(running_id), NodeState::Idle);
    assert_eq!(running_handle.halts(), 1);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn parallel_retries_skipped_children_on_later_ticks() {
    let (skipping, _) = ScriptNode::leaf(&[Status::Skipped, Status::Success]);
    let (slow, _) = ScriptNode::leaf(&[Status::Running, Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::new(2, 2))
                .named("p")
                .child(node(skipping).named("skip_then_ok"))
                .child(node(slow).named("slow")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(
        tree.tick_once().unwrap(),
        NodeState::Success,
        "skipped children must be reticked on subsequent ticks"
    );
}

#[test]
fn required_pointer_ports_fail_when_blackboard_key_is_missing() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    for (name, port_name, needs_child) in [
        ("Sleep", "msec", false),
        ("Repeat", "num_cycles", true),
        ("RetryUntilSuccessful", "num_attempts", true),
        ("Timeout", "msec", true),
        ("Delay", "delay_msec", true),
    ] {
        let mut node_def = NodeDef::new(name).with_port(port_name, "{missing}");
        if needs_child {
            node_def = node_def.with_child(NodeDef::new("AlwaysSuccess"));
        }
        let def = TreeDefinition::new("Main", node_def);
        let mut tree = factory.instantiate_tree(&def).unwrap();
        let err = match tree.tick_once() {
            Ok(state) => panic!("{name}: expected missing-pointer error, got {state:?}"),
            Err(err) => err,
        };
        assert!(err.to_string().contains("missing"), "{name}: {err}");
    }
}

#[test]
fn status_subscription_can_cancel_itself_inside_callback() {
    let mut tree = TreeBuilder::new().build(always_success()).unwrap();
    let root = tree.root_id();
    let slot: Rc<RefCell<Option<StatusSubscription>>> = Rc::new(RefCell::new(None));
    let fired = Rc::new(Cell::new(0usize));
    let slot_ref = Rc::clone(&slot);
    let fired_ref = Rc::clone(&fired);
    let subscription = tree
        .subscribe_status_change(root, move |_, _| {
            fired_ref.set(fired_ref.get() + 1);
            *slot_ref.borrow_mut() = None;
        })
        .unwrap();
    *slot.borrow_mut() = Some(subscription);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(fired.get(), 1);
}

struct FailGuard;

impl Guard for FailGuard {
    fn check(&mut self, _ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        Ok(GuardOutcome::Failure)
    }
}

struct FailingAfterHook;

impl Hook for FailingAfterHook {
    fn after_tick(&mut self, _ctx: &mut dyn NodeContext, _status: Status) -> Result<(), NodeError> {
        Err(NodeError::new("hook boom"))
    }
}

#[test]
fn guard_short_circuit_hook_error_has_path_and_emits_node_error() {
    let (observer, events) = RecordingObserver::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(
            node(AlwaysSuccess::new())
                .named("leaf")
                .with_guard(Box::new(FailGuard))
                .with_hook(Box::new(FailingAfterHook)),
        )
        .unwrap();
    let err = tree.tick_once().unwrap_err();
    let node_err = match err {
        Error::Node(err) => err,
        other => panic!("expected NodeError, got {other:?}"),
    };
    assert_eq!(node_err.node(), Some("leaf"));
    assert!(node_err.to_string().contains("hook boom"));
    assert!(
        events
            .borrow()
            .iter()
            .any(|event| matches!(event, ObserverEvent::NodeError(err) if err.message.contains("hook boom"))),
        "missing NodeError observer event: {:?}",
        events.borrow()
    );
}

struct PanicHaltNode {
    panicked: bool,
}

impl Node for PanicHaltNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Running)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        if !self.panicked {
            self.panicked = true;
            panic!("halt panic");
        }
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn panic_in_halt_resets_running_state_to_idle() {
    let mut tree = TreeBuilder::new()
        .build(node(PanicHaltNode { panicked: false }))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    let root = tree.root_id();
    let result = catch_unwind(AssertUnwindSafe(|| tree.halt()));
    assert!(result.is_err());
    assert_eq!(tree.state(root), NodeState::Idle);
}

struct PanicAfterHaltHook;

impl Hook for PanicAfterHaltHook {
    fn after_halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        panic!("after_halt panic");
    }
}

#[test]
fn panic_in_after_halt_hook_resets_running_state_to_idle() {
    let mut tree = TreeBuilder::new()
        .build(node(ScriptNode::leaf(&[Status::Running]).0).with_hook(Box::new(PanicAfterHaltHook)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    let root = tree.root_id();
    let result = catch_unwind(AssertUnwindSafe(|| tree.halt()));
    assert!(result.is_err());
    assert_eq!(tree.state(root), NodeState::Idle);
}

struct HaltFailNode;

impl Node for HaltFailNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Running)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Err(NodeError::new("main halt failed"))
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn finally_halt_cleans_up_even_when_main_halt_fails() {
    let (cleanup, cleanup_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Finally::new())
                .named("finally")
                .child(node(HaltFailNode).named("main"))
                .child(node(cleanup).named("cleanup")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    let result = tree.halt();
    assert!(result.is_err());
    assert_eq!(cleanup_handle.ticks(), 1);
    let root = tree.root_id();
    assert_eq!(tree.state(root), NodeState::Idle);
}

#[test]
fn finally_halt_ignores_cleanup_halt_errors_and_resets_state() {
    let mut tree = TreeBuilder::new()
        .build(
            node(Finally::new())
                .named("finally")
                .child(node(AlwaysSuccess::new()).named("main"))
                .child(node(HaltFailNode).named("cleanup")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert!(tree.halt().is_ok());
    let root = tree.root_id();
    assert_eq!(tree.state(root), NodeState::Idle);
}

#[derive(BTNode)]
#[node(name = "CopyNode", kind = "action")]
struct CopyNode {
    #[port(input)]
    src: Input<u32>,
    #[port(output)]
    dst: Output<u32>,
}

impl Node for CopyNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let value = self.src.get(ctx)?;
        self.dst.set(ctx, value + 1)?;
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
fn runtime_subtree_remapping_resolves_self_pointers() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.register_ports::<CopyNode>().unwrap();
    factory.set_runtime_subtree_remapping(true);
    factory
        .register_tree_definition(TreeDefinition::new(
            "Sub",
            NodeDef::new("CopyNode")
                .with_port("src", "{x}")
                .with_port("dst", "{out}"),
        ))
        .unwrap();
    let main = TreeDefinition::new(
        "Main",
        NodeDef::subtree_ref("Sub")
            .with_instance_name("call")
            .with_port("x", "{=}")
            .with_port("out", "{final_out}"),
    );
    let mut bb = Blackboard::new();
    bb.set(&Key::<u32>::new("x"), 41).unwrap();
    let mut tree = factory
        .instantiate_tree_with(&main, |builder| builder.with_blackboard(bb))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<u32>::new("final_out"))
            .unwrap(),
        Some(42)
    );
}

const SIMPLE_PORTS: &[PortManifest] = &[
    PortManifest::convertible::<i32>("delta", PortDirection::Input),
    PortManifest::convertible::<i32>("out", PortDirection::Output),
];

#[test]
fn simple_ports_enforce_direction_and_declared_type() {
    let flags = Arc::new(Mutex::new(Vec::<bool>::new()));
    let flags_clone = Arc::clone(&flags);
    let mut factory = Factory::new();
    factory
        .register_simple_action_with_ports(
            NodeManifestInfo::new("Checked", NodeKind::Action, SIMPLE_PORTS),
            move |ctx, ports| {
                let set_input_err = ports.set::<i32>(ctx, "delta", 9).is_err();
                let set_type_err = ports.set::<String>(ctx, "out", "oops".into()).is_err();
                let get_output_err = matches!(
                    ports.get::<i32>(ctx, "out"),
                    Err(Error::Port(PortError::WrongDirection { .. }))
                );
                flags_clone
                    .lock()
                    .unwrap()
                    .extend([set_input_err, set_type_err, get_output_err]);
                Ok(Status::Success)
            },
        )
        .unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Checked")
            .with_port("delta", "{x}")
            .with_port("out", "{y}"),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(*flags.lock().unwrap(), vec![true, true, true]);
    assert!(
        tree.blackboard()
            .get(&Key::<i32>::new("x"))
            .unwrap()
            .is_none()
    );
    assert!(
        tree.blackboard()
            .get(&Key::<String>::new("y"))
            .unwrap()
            .is_none()
    );
}

#[derive(BTNode)]
#[node(name = "WideInputs", kind = "condition")]
struct WideInputs {
    #[port(input)]
    count: Input<usize>,
    #[port(input)]
    big: Input<i128>,
}

impl Node for WideInputs {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let count = self.count.get(ctx)?;
        let big = self.big.get(ctx)?;
        Ok(if count == 42 && big == i128::MAX {
            Status::Success
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

#[test]
fn usize_and_wide_integer_ports_support_literals() {
    let mut factory = Factory::new();
    factory.register_ports::<WideInputs>().unwrap();
    let big = i128::MAX.to_string();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("WideInputs")
            .with_port("count", "42")
            .with_port("big", big),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut bb = Blackboard::new();
    bb.set(&Key::<usize>::new("u"), 0usize).unwrap();
    bb.set(&Key::<i128>::new("i"), 0i128).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            seq()
                .child(node(SetBlackboard::new("u", "7")))
                .child(node(SetBlackboard::new("i", "-5"))),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<usize>::new("u")).unwrap(),
        Some(7)
    );
    assert_eq!(
        tree.blackboard().get(&Key::<i128>::new("i")).unwrap(),
        Some(-5)
    );
}

struct RetryUpdateChild {
    ticks: Arc<AtomicUsize>,
}

impl Node for RetryUpdateChild {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let call = self.ticks.fetch_add(1, Ordering::SeqCst) + 1;
        if call == 1 {
            ctx.blackboard_mut()
                .set(&Key::<i32>::new("n"), 2)
                .map_err(NodeError::from)?;
            Ok(Status::Failure)
        } else {
            Ok(Status::Success)
        }
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn retry_refreshes_num_attempts_after_child_failure() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("n"), 1).unwrap();
    let retry = RetryUntilSuccessful::from_port_values(&[port("num_attempts", "{n}")]).unwrap();
    let ticks = Arc::new(AtomicUsize::new(0));
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(retry).named("retry").child(node(RetryUpdateChild {
            ticks: Arc::clone(&ticks),
        })))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(ticks.load(Ordering::SeqCst), 2);
}

#[test]
fn manually_rolled_back_clock_does_not_stall_timers() {
    let clock = ManualClock::new();
    clock.set_elapsed(Duration::from_millis(100));
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .build(node(Sleep::new(50)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.set_elapsed(Duration::ZERO);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(50));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}
