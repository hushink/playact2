mod common;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{ScriptHandle, ScriptNode};
use playact2::*;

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

    fn advance(&self, delta: Duration) {
        *self.elapsed.lock().unwrap() += delta;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        self.base + *self.elapsed.lock().unwrap()
    }
}

fn script_leaf(states: &[Status]) -> (ScriptNode, ScriptHandle) {
    ScriptNode::leaf(states)
}

// ---------------------------------------------------------------------------
// RunOnce
// ---------------------------------------------------------------------------

#[test]
fn run_once_runs_child_once_then_skips_by_default() {
    let (child, child_h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(run_once(true).named("once").child(node(child).named("c")))
        .unwrap();
    let child_id = tree.node_id("once/c").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child_h.ticks(), 1);
    assert_eq!(tree.state(child_id), NodeState::Idle);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(child_h.ticks(), 1);
}

#[test]
fn run_once_with_then_skip_false_replays_same_status_without_ticking() {
    let (child, child_h) = script_leaf(&[Status::Failure]);
    let mut tree = TreeBuilder::new()
        .build(run_once(false).named("once").child(node(child).named("c")))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(child_h.ticks(), 1);
}

#[test]
fn run_once_skipped_child_does_not_mark_as_ticked() {
    let (child, child_h) = script_leaf(&[Status::Skipped, Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(run_once(true).named("once").child(node(child).named("c")))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(child_h.ticks(), 2);
}

#[test]
fn run_once_halt_resets_child_but_keeps_remembered_result() {
    let (child, child_h) = script_leaf(&[Status::Running, Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(run_once(true).named("once").child(node(child).named("c")))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert_eq!(child_h.halts(), 1);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(child_h.ticks(), 2);
}

// ---------------------------------------------------------------------------
// KeepRunningUntilFailure
// ---------------------------------------------------------------------------

#[test]
fn keep_running_until_failure_loops_on_success_and_stops_on_failure() {
    let (child, child_h) = script_leaf(&[Status::Success, Status::Success, Status::Failure]);
    let mut tree = TreeBuilder::new()
        .build(
            keep_running_until_failure()
                .named("keep")
                .child(node(child).named("c")),
        )
        .unwrap();
    let child_id = tree.node_id("keep/c").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.state(child_id), NodeState::Idle);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(child_h.ticks(), 3);
    assert_eq!(tree.state(child_id), NodeState::Idle);
}

#[test]
fn keep_running_until_failure_keeps_running_on_running_and_skipped() {
    let (child, child_h) = script_leaf(&[Status::Running, Status::Success, Status::Failure]);
    let mut tree = TreeBuilder::new()
        .build(
            keep_running_until_failure()
                .named("keep")
                .child(node(child).named("c")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(child_h.ticks(), 3);

    let (child, _) = script_leaf(&[Status::Skipped]);
    let mut tree = TreeBuilder::new()
        .build(
            keep_running_until_failure()
                .named("keep")
                .child(node(child).named("c")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
}

// ---------------------------------------------------------------------------
// Timeout
// ---------------------------------------------------------------------------

#[test]
fn timeout_halts_running_child_after_deadline() {
    let clock = ManualClock::new();
    let (child, child_h) = script_leaf(&[Status::Running]);
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .build(timeout(50).named("t").child(node(child).named("c")))
        .unwrap();
    let child_id = tree.node_id("t/c").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child_h.ticks(), 1);
    clock.advance(Duration::from_millis(49));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child_h.ticks(), 2);

    clock.advance(Duration::from_millis(1));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(child_h.halts(), 1);
    assert_eq!(child_h.ticks(), 2);
    assert_eq!(tree.state(child_id), NodeState::Idle);
}

#[test]
fn timeout_zero_msec_never_times_out() {
    let clock = ManualClock::new();
    let (child, _) = script_leaf(&[Status::Running]);
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .build(timeout(0).named("t").child(node(child).named("c")))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_secs(60));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
}

#[test]
fn timeout_resets_timer_after_completion_and_respects_clock_across_ticks() {
    let clock = ManualClock::new();
    let (child, child_h) = script_leaf(&[
        Status::Success,
        Status::Running,
        Status::Running,
        Status::Running,
    ]);
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .build(timeout(50).named("t").child(node(child).named("c")))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    // A long interval after completion must not trigger a timeout: timing restarts only on the next tick.
    clock.advance(Duration::from_millis(100));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(49));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(1));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(child_h.ticks(), 3);
    assert_eq!(child_h.halts(), 1);
}

#[test]
fn timeout_halt_resets_timer() {
    let clock = ManualClock::new();
    let (child, child_h) = script_leaf(&[Status::Running, Status::Running]);
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .build(timeout(50).named("t").child(node(child).named("c")))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(30));
    tree.halt().unwrap();
    assert_eq!(child_h.halts(), 1);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(49));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(1));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

// ---------------------------------------------------------------------------
// Delay
// ---------------------------------------------------------------------------

#[test]
fn delay_waits_before_ticking_child() {
    let clock = ManualClock::new();
    let (child, child_h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .build(delay(50).named("d").child(node(child).named("c")))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child_h.ticks(), 0);
    clock.advance(Duration::from_millis(49));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child_h.ticks(), 0);
    clock.advance(Duration::from_millis(1));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child_h.ticks(), 1);

    // Restarts the delay after completion.
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child_h.ticks(), 1);
}

#[test]
fn delay_zero_msec_ticks_child_immediately() {
    let (child, child_h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(delay(0).named("d").child(node(child).named("c")))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child_h.ticks(), 1);
}

#[test]
fn delay_halt_resets_timer_and_child() {
    let clock = ManualClock::new();
    let (child, child_h) = script_leaf(&[Status::Success, Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .build(delay(50).named("d").child(node(child).named("c")))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(30));
    tree.halt().unwrap();
    assert_eq!(child_h.ticks(), 0);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(40));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(10));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn delay_running_child_and_skipped_child() {
    let (child, child_h) = script_leaf(&[Status::Running, Status::Skipped]);
    let mut tree = TreeBuilder::new()
        .build(delay(0).named("d").child(node(child).named("c")))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(child_h.ticks(), 2);
}

// ---------------------------------------------------------------------------
// TryCatch
// ---------------------------------------------------------------------------

fn try_catch_tree(
    catch_on_halt: bool,
    children: Vec<(ScriptNode, ScriptHandle)>,
) -> (Tree, Vec<ScriptHandle>) {
    let mut builder = try_catch(catch_on_halt).named("tc");
    let mut handles = Vec::new();
    for (index, (child, handle)) in children.into_iter().enumerate() {
        builder = builder.child(node(child).named(format!("c{index}")));
        handles.push(handle);
    }
    let tree = TreeBuilder::new().build(builder).unwrap();
    (tree, handles)
}

#[test]
fn try_catch_runs_all_try_children_and_skips_catch_on_success() {
    let (mut tree, handles) = try_catch_tree(
        false,
        vec![
            script_leaf(&[Status::Success]),
            script_leaf(&[Status::Success]),
            script_leaf(&[Status::Success]),
        ],
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(handles[0].ticks(), 1);
    assert_eq!(handles[1].ticks(), 1);
    assert_eq!(handles[2].ticks(), 0);
    assert_eq!(tree.state(tree.node_id("tc/c0").unwrap()), NodeState::Idle);
}

#[test]
fn try_catch_enters_catch_on_failure_and_returns_failure() {
    let (mut tree, handles) = try_catch_tree(
        false,
        vec![
            script_leaf(&[Status::Failure]),
            script_leaf(&[Status::Success]),
            script_leaf(&[Status::Success]),
        ],
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(handles[0].ticks(), 1);
    assert_eq!(handles[1].ticks(), 0);
    assert_eq!(handles[2].ticks(), 1); // catch child
    assert_eq!(tree.state(tree.node_id("tc/c0").unwrap()), NodeState::Idle);
    assert_eq!(tree.state(tree.node_id("tc/c2").unwrap()), NodeState::Idle);
}

#[test]
fn try_catch_all_try_skipped_returns_skipped() {
    let (mut tree, handles) = try_catch_tree(
        false,
        vec![
            script_leaf(&[Status::Skipped]),
            script_leaf(&[Status::Skipped]),
            script_leaf(&[Status::Success]),
        ],
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(handles[0].ticks(), 1);
    assert_eq!(handles[1].ticks(), 1);
    assert_eq!(handles[2].ticks(), 0);
}

#[test]
fn try_catch_resumes_try_and_catch_when_running() {
    let (mut tree, handles) = try_catch_tree(
        false,
        vec![
            script_leaf(&[Status::Running, Status::Failure]),
            script_leaf(&[Status::Success]),
            script_leaf(&[Status::Running, Status::Success]),
        ],
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(handles[0].ticks(), 1);
    assert_eq!(handles[2].ticks(), 0);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(handles[0].ticks(), 2);
    assert_eq!(handles[1].ticks(), 0);
    assert_eq!(handles[2].ticks(), 1);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(handles[1].ticks(), 0);
    assert_eq!(handles[2].ticks(), 2);
}

#[test]
fn try_catch_catch_child_skipped_still_returns_failure() {
    let (mut tree, handles) = try_catch_tree(
        false,
        vec![
            script_leaf(&[Status::Failure]),
            script_leaf(&[Status::Skipped]),
        ],
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(handles[1].ticks(), 1);
}

#[test]
fn try_catch_halt_runs_catch_only_when_catch_on_halt_enabled() {
    let (mut tree, handles) = try_catch_tree(
        true,
        vec![
            script_leaf(&[Status::Running]),
            script_leaf(&[Status::Success]),
            script_leaf(&[Status::Success]),
        ],
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert_eq!(handles[0].halts(), 1);
    assert_eq!(handles[1].ticks(), 0);
    assert_eq!(handles[2].ticks(), 1);

    let (mut tree, handles) = try_catch_tree(
        false,
        vec![
            script_leaf(&[Status::Running]),
            script_leaf(&[Status::Success]),
            script_leaf(&[Status::Success]),
        ],
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert_eq!(handles[0].halts(), 1);
    assert_eq!(handles[2].ticks(), 0);
}

#[test]
fn try_catch_validates_child_count() {
    let (child, _) = script_leaf(&[Status::Success]);
    let too_few = try_catch(false).named("tc").child(node(child).named("c"));
    match TreeBuilder::new().build(too_few) {
        Err(Error::Build(err)) => assert!(err.to_string().contains("at least 2"), "{err}"),
        other => panic!("expected build error, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// manifests / registration / definition instantiation
// ---------------------------------------------------------------------------

#[test]
fn advanced_nodes_register_and_instantiate_from_definition() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();

    let timeout_manifest = factory.manifest("Timeout").unwrap();
    assert_eq!(timeout_manifest.kind, NodeKind::Decorator);
    assert!(timeout_manifest.port("msec").unwrap().required);

    let delay_manifest = factory.manifest("Delay").unwrap();
    assert_eq!(delay_manifest.kind, NodeKind::Decorator);
    assert!(delay_manifest.port("delay_msec").unwrap().required);

    let run_once_manifest = factory.manifest("RunOnce").unwrap();
    assert_eq!(
        run_once_manifest.port("then_skip").unwrap().default_value,
        Some("true")
    );

    let keep_manifest = factory.manifest("KeepRunningUntilFailure").unwrap();
    assert_eq!(keep_manifest.kind, NodeKind::Decorator);
    assert!(keep_manifest.ports.is_empty());

    let try_catch_manifest = factory.manifest("TryCatch").unwrap();
    assert_eq!(try_catch_manifest.kind, NodeKind::Control);
    assert_eq!(
        try_catch_manifest
            .port("catch_on_halt")
            .unwrap()
            .default_value,
        Some("false")
    );

    // Constructed from a definition: RunOnce (then_skip defaults to true) + AlwaysSuccess
    let def = NodeDef::new("RunOnce")
        .with_instance_name("once")
        .with_child(NodeDef::new("AlwaysSuccess").with_instance_name("body"));
    let mut tree = factory
        .instantiate_tree(&TreeDefinition::new("Main", def))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);

    // Delay(0) + AlwaysSuccess completes immediately.
    let def = NodeDef::new("Delay")
        .with_instance_name("d")
        .with_port("delay_msec", "0")
        .with_child(NodeDef::new("AlwaysSuccess").with_instance_name("body"));
    let mut tree = factory
        .instantiate_tree(&TreeDefinition::new("Main", def))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn advanced_nodes_from_ports_errors_are_reported() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();

    let err = match factory.build_definition(&NodeDef::new("Timeout")) {
        Ok(_) => panic!("expected missing port error"),
        Err(err) => err,
    };
    assert!(matches!(
        err,
        Error::Port(PortError::MissingRequired { .. })
    ));

    let err = match factory.build_definition(&NodeDef::new("Delay")) {
        Ok(_) => panic!("expected missing port error"),
        Err(err) => err,
    };
    assert!(matches!(
        err,
        Error::Port(PortError::MissingRequired { .. })
    ));
}
