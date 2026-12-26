use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use playact2::*;

fn counting_status(status: Status, counter: Arc<AtomicUsize>) -> NodeBuilder {
    action_fn("counted", move |_ctx| {
        counter.fetch_add(1, Ordering::SeqCst);
        Ok(status)
    })
}

#[test]
fn loop_code_constructors_and_helpers_work() {
    let mut tree = TreeBuilder::new()
        .build(
            node(LoopInt::new("1;2", "item").unwrap())
                .named("loop")
                .child(always_success()),
        )
        .unwrap();
    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("item")).unwrap(),
        Some(2)
    );

    let mut bb = Blackboard::new();
    bb.set(&Key::<String>::new("empty_status"), "FAILURE".to_string())
        .unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(
                LoopString::new("", "item")
                    .unwrap()
                    .with_if_empty_key("empty_status"),
            )
            .child(always_success()),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let mut tree = TreeBuilder::new()
        .build(
            node(
                LoopBool::new("", "item")
                    .unwrap()
                    .with_if_empty(Status::Skipped),
            )
            .child(always_success()),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);

    let mut tree = TreeBuilder::new()
        .build(loop_int("3;4", "value").unwrap().child(always_success()))
        .unwrap();
    assert!(tree.node_id("LoopInt").is_some());
    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("value")).unwrap(),
        Some(4)
    );

    assert!(loop_bool("true;false", "value").is_ok());
    assert!(loop_double("1.5;2.5", "value").is_ok());
    assert!(loop_string("a;b", "value").is_ok());

    let mut tree = TreeBuilder::new()
        .build(
            loop_node::<String>("a;b", "value")
                .unwrap()
                .child(always_success()),
        )
        .unwrap();
    assert!(tree.node_id("LoopNode").is_some());
    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("value")).unwrap(),
        Some("b".to_string())
    );
}

#[test]
fn switch_constructors_and_helpers_configure_ports() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<String>::new("mode"), "run".to_string())
        .unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(Switch2::new("{mode}", ["idle", "run"]))
                .child(always_failure().named("idle"))
                .child(always_success().named("run"))
                .child(always_failure().named("default")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut tree = TreeBuilder::new()
        .build(
            node(
                Switch3::default()
                    .with_variable("C")
                    .with_cases(["A", "B", "C"]),
            )
            .child(always_failure())
            .child(always_failure())
            .child(always_success())
            .child(always_failure()),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut bb = Blackboard::new();
    bb.set(&Key::<String>::new("mode"), "run".to_string())
        .unwrap();
    bb.set(&Key::<String>::new("case_run"), "run".to_string())
        .unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            switch2_with("{mode}", ["idle", "{case_run}"])
                .child(always_failure())
                .child(always_success())
                .child(always_failure()),
        )
        .unwrap();
    assert!(tree.node_id("Switch2").is_some());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn finally_code_timeout_helpers_work() {
    let mut tree = TreeBuilder::new()
        .build(
            finally_with_timeout(25)
                .child(always_success())
                .child(always_success()),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let metadata = tree.tree_metadata_snapshot();
    let root = metadata
        .nodes
        .iter()
        .find(|node| node.id == metadata.root)
        .unwrap();
    assert!(
        root.ports
            .iter()
            .any(|port| port.port == "halt_timeout_msec" && port.value == "25"),
        "{:?}",
        root.ports
    );

    let mut tree = TreeBuilder::new()
        .build(
            node(Finally::new().with_halt_timeout_msec(25))
                .child(always_success())
                .child(always_success()),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let cleanup_ticks = Arc::new(AtomicUsize::new(0));
    let cleanup_counter = Arc::clone(&cleanup_ticks);
    let cleanup = action_fn("cleanup", move |_ctx| {
        cleanup_counter.fetch_add(1, Ordering::SeqCst);
        Ok(Status::Running)
    });
    let mut bb = Blackboard::new();
    bb.set(&Key::<u64>::new("halt_wait"), 11).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(Finally::new().with_halt_timeout_msec_key("halt_wait"))
                .child(sleep(1000).named("main"))
                .child(cleanup),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert!(
        cleanup_ticks.load(Ordering::SeqCst) >= 2,
        "cleanup ticks: {}",
        cleanup_ticks.load(Ordering::SeqCst)
    );
}

#[test]
fn key_configuration_methods_resolve_blackboard_ports() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<bool>::new("skip"), false).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(RunOnce::new(true).with_then_skip_key("skip")).child(always_failure()))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let mut bb = Blackboard::new();
    bb.set(&Key::<u64>::new("wait"), 0).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(Delay::new(1000).with_delay_msec_key("wait")).child(always_success()))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let clock = ManualClock::new();
    let mut bb = Blackboard::new();
    bb.set(&Key::<u64>::new("limit"), 10).unwrap();
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .with_blackboard(bb)
        .build(node(Timeout::new(1000).with_msec_key("limit")).child(sleep(1000)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(10));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("need"), 1).unwrap();
    bb.set(&Key::<i32>::new("bad"), 2).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(
                Parallel::new(0, 0)
                    .with_success_count_key("need")
                    .with_failure_count_key("bad"),
            )
            .child(always_success())
            .child(always_failure()),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("max_bad"), 2).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(ParallelAll::new(0).with_max_failures_key("max_bad"))
                .child(always_success())
                .child(always_failure()),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let catch_ticks = Arc::new(AtomicUsize::new(0));
    let catch_counter = Arc::clone(&catch_ticks);
    let mut bb = Blackboard::new();
    bb.set(&Key::<bool>::new("do_catch"), true).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(TryCatch::new(false).with_catch_on_halt_key("do_catch"))
                .child(sleep(1000).named("main"))
                .child(counting_status(Status::Success, catch_counter)),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert_eq!(catch_ticks.load(Ordering::SeqCst), 1);

    let mut bb = Blackboard::new();
    bb.set(&Key::<bool>::new("repeat"), true).unwrap();
    bb.set(&Key::<String>::new("choice"), "0".to_string())
        .unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(
                ManualSelector::new(false)
                    .with_repeat_last_selection_key("repeat")
                    .with_selection("{choice}"),
            )
            .child(always_failure().named("first"))
            .child(always_success().named("second")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    tree.set_blackboard(&Key::<String>::new("choice"), "1".to_string())
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let repeat_ticks = Arc::new(AtomicUsize::new(0));
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("cycles"), 2).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(Repeat::new(0).with_num_cycles_key("cycles"))
                .child(counting_status(Status::Success, Arc::clone(&repeat_ticks))),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(repeat_ticks.load(Ordering::SeqCst), 2);

    let retry_ticks = Arc::new(AtomicUsize::new(0));
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("attempts"), 3).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(RetryUntilSuccessful::new(0).with_num_attempts_key("attempts"))
                .child(counting_status(Status::Failure, Arc::clone(&retry_ticks))),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(retry_ticks.load(Ordering::SeqCst), 3);
}

#[test]
fn retry_until_succesful_alias_is_registered_and_callable() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    assert!(factory.contains("RetryUntilSuccesful"));

    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("RetryUntilSuccesful")
            .with_port("num_attempts", "1")
            .with_child(NodeDef::new("AlwaysFailure")),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let mut tree = TreeBuilder::new()
        .build(retry_until_succesful(1).child(always_success()))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}
