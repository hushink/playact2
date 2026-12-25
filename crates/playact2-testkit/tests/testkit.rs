use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use playact2::*;
use playact2_testkit::{
    TestKitError, TestTree, fail_after, running_then, status_sequence, succeed_after,
};

#[test]
fn test_tree_ticks_with_manual_clock_and_records_state_changes() {
    let mut tree = TestTree::new(
        seq()
            .named("root")
            .child(running_then(2, Status::Success).named("work"))
            .child(always_success().named("finish")),
    )
    .unwrap();

    assert_eq!(tree.clock().elapsed(), Duration::ZERO);
    tree.advance_clock(Duration::from_millis(50));
    assert_eq!(tree.clock().elapsed(), Duration::from_millis(50));

    assert_eq!(tree.tick().unwrap(), NodeState::Running);
    assert_eq!(tree.tick().unwrap(), NodeState::Running);
    assert_eq!(tree.state_at("root"), Some(NodeState::Running));

    assert_eq!(
        tree.tick_until_state("root", NodeState::Success, 5)
            .unwrap(),
        1
    );
    assert_eq!(tree.state_at("root/finish"), Some(NodeState::Idle));

    let work = tree.node_id("root/work").unwrap();
    let changes = tree.state_changes();
    assert!(
        changes
            .iter()
            .any(|change| change.node == work && change.new == NodeState::Running),
        "{changes:?}"
    );
    assert!(
        changes
            .iter()
            .any(|change| change.new == NodeState::Success),
        "{changes:?}"
    );

    tree.clear_events();
    assert!(tree.events().is_empty());
}

#[test]
fn tick_helpers_report_timeouts_missing_nodes_and_state_mismatches() {
    let mut tree = TestTree::new(fail_after(0).named("root")).unwrap();

    let err = tree
        .tick_until_state("root", NodeState::Success, 2)
        .unwrap_err();
    assert!(
        matches!(
            err,
            TestKitError::StateNotReached {
                ref path,
                expected: NodeState::Success,
                last_state: Some(NodeState::Failure),
                max_ticks: 2,
            } if path == "root"
        ),
        "{err}"
    );

    let err = tree
        .tick_until_state("missing", NodeState::Success, 1)
        .unwrap_err();
    assert!(
        matches!(err, TestKitError::NodeNotFound { ref path } if path == "missing"),
        "{err}"
    );

    let err = tree
        .tick_until(1, |tree| tree.state(tree.root_id()) == NodeState::Success)
        .unwrap_err();
    assert!(
        matches!(err, TestKitError::TickLimitExceeded { max_ticks: 1 }),
        "{err}"
    );

    tree.assert_state("root", NodeState::Failure).unwrap();
    let err = tree.assert_state("root", NodeState::Success).unwrap_err();
    assert!(
        matches!(
            err,
            TestKitError::StateMismatch {
                ref path,
                expected: NodeState::Success,
                actual: Some(NodeState::Failure),
            } if path == "root"
        ),
        "{err}"
    );
}

#[test]
fn status_sequence_and_blackboard_assertions_work() {
    let mut tree = TestTree::new(
        status_sequence([Status::Running, Status::Failure, Status::Success]).named("root"),
    )
    .unwrap();
    assert_eq!(tree.tick().unwrap(), NodeState::Running);
    assert_eq!(tree.tick().unwrap(), NodeState::Failure);
    assert_eq!(tree.tick().unwrap(), NodeState::Success);
    assert_eq!(tree.tick().unwrap(), NodeState::Success);

    tree.set_blackboard(&Key::<i32>::new("count"), 7).unwrap();
    tree.assert_blackboard("count", 7).unwrap();
    let err = tree.assert_blackboard("count", 8).unwrap_err();
    assert!(
        matches!(err, TestKitError::BlackboardMismatch { ref key, .. } if key == "count"),
        "{err}"
    );
    let err = tree.assert_blackboard("missing", 1).unwrap_err();
    assert!(
        matches!(err, TestKitError::BlackboardMismatch { ref key, .. } if key == "missing"),
        "{err}"
    );
}

#[test]
fn tick_n_and_succeed_after_helpers_work() {
    let mut tree = TestTree::new(succeed_after(2).named("root")).unwrap();
    let states = tree.tick_n(3).unwrap();
    assert_eq!(
        states,
        vec![NodeState::Running, NodeState::Running, NodeState::Success]
    );
}

#[test]
fn manual_executor_is_used_for_async_nodes() {
    let done = Arc::new(AtomicBool::new(false));
    let done_start = Arc::clone(&done);
    let done_poll = Arc::clone(&done);
    let root = node(async_action_fn(
        move |ctx| {
            let done = Arc::clone(&done_start);
            ctx.executor()
                .spawn(Box::new(move |_token| done.store(true, Ordering::SeqCst)))?;
            Ok(())
        },
        move |_ctx| {
            Ok(if done_poll.load(Ordering::SeqCst) {
                Status::Success
            } else {
                Status::Running
            })
        },
        |_ctx| Ok(()),
    ))
    .named("async_work");

    let mut tree = TestTree::new(root).unwrap();
    assert_eq!(tree.tick().unwrap(), NodeState::Running);
    assert_eq!(tree.executor().pending(), 1);
    assert_eq!(tree.run_executor(), 1);
    assert_eq!(tree.tick().unwrap(), NodeState::Success);
}

#[test]
fn builder_sets_tree_id_and_forwards_custom_observers() {
    let snapshots = Arc::new(Mutex::new(0usize));
    let seen = Arc::clone(&snapshots);
    let observer = ObserverFn::new().on_tree_snapshot(move |_| {
        *seen.lock().unwrap() += 1;
    });
    let tree = TestTree::builder()
        .named("Main")
        .with_observer(Box::new(observer))
        .build(always_success().named("root"))
        .unwrap();
    assert_eq!(tree.tree_id(), Some("Main"));
    assert_eq!(*snapshots.lock().unwrap(), 1);
}
