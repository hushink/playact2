use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use playact2::*;

#[test]
fn child_status_counts_record_totals_and_reset() {
    let mut counts = ChildStatusCounts::new();
    assert_eq!(counts.total(), 0);
    counts.record(Status::Success);
    counts.record(Status::Success);
    counts.record(Status::Failure);
    counts.record(Status::Skipped);
    counts.record(Status::Running);
    assert_eq!(counts.success, 2);
    assert_eq!(counts.failure, 1);
    assert_eq!(counts.skipped, 1);
    assert_eq!(counts.running, 1);
    assert_eq!(counts.total(), 5);
    assert_eq!(counts.completed(), 4);
    counts.observe(TickOutcome::Failure);
    assert_eq!(counts.failure, 2);
    assert_eq!(counts.total(), 6);
    counts.reset();
    assert_eq!(counts.total(), 0);
    assert_eq!(counts, ChildStatusCounts::default());
}

#[test]
fn running_child_tracks_selected_index_and_halts_tracked_child() {
    let tracker = Arc::new(Mutex::new(RunningChild::new()));
    let tick_tracker = Arc::clone(&tracker);
    let halt_tracker = Arc::clone(&tracker);
    let control = FnNode::new(NodeKind::Control, move |ctx| {
        let mut tracker = tick_tracker.lock().unwrap();
        tracker.tick(ctx, 1)
    })
    .with_halt(move |ctx| halt_tracker.lock().unwrap().halt(ctx));

    let halted = Arc::new(AtomicBool::new(false));
    let halted_cb = Arc::clone(&halted);
    let child = FnNode::action(|_ctx| Ok(Status::Running)).with_halt(move |_ctx| {
        halted_cb.store(true, Ordering::SeqCst);
        Ok(())
    });
    let mut tree = TreeBuilder::new()
        .build(
            node(control)
                .named("root")
                .child(always_success().named("first"))
                .child(node(child).named("second")),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tracker.lock().unwrap().current(), Some(1));
    assert!(tracker.lock().unwrap().is_active());
    tree.halt().unwrap();
    assert!(halted.load(Ordering::SeqCst));
    assert_eq!(tracker.lock().unwrap().current(), None);
    assert!(!tracker.lock().unwrap().is_active());
}

#[test]
fn running_child_clears_when_child_completes() {
    let tracker = Arc::new(Mutex::new(RunningChild::new()));
    let tick_tracker = Arc::clone(&tracker);
    let decorator = FnNode::new(NodeKind::Decorator, move |ctx| {
        tick_tracker.lock().unwrap().tick_single(ctx)
    });
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_cb = Arc::clone(&calls);
    let child = action_fn("child", move |_ctx| {
        let call = calls_cb.fetch_add(1, Ordering::SeqCst);
        Ok(if call == 0 {
            Status::Running
        } else {
            Status::Success
        })
    });
    let mut tree = TreeBuilder::new()
        .build(node(decorator).named("decorator").child(child))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tracker.lock().unwrap().current(), Some(0));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tracker.lock().unwrap().current(), None);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    tracker.lock().unwrap().reset();
    assert_eq!(tracker.lock().unwrap().current(), None);
}

#[test]
fn halt_and_reset_children_continue_after_errors() {
    let halted = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let h0 = Arc::clone(&halted);
    let h1 = Arc::clone(&halted);
    let h2 = Arc::clone(&halted);
    let failing = FnNode::action(|_ctx| Ok(Status::Running)).with_halt(move |_ctx| {
        h0.lock().unwrap().push("zero");
        Err(NodeError::new("halt failed"))
    });
    let first = FnNode::action(|_ctx| Ok(Status::Running)).with_halt(move |_ctx| {
        h1.lock().unwrap().push("one");
        Ok(())
    });
    let second = FnNode::action(|_ctx| Ok(Status::Running)).with_halt(move |_ctx| {
        h2.lock().unwrap().push("two");
        Ok(())
    });

    let mut first_tick = true;
    let control = FnNode::new(NodeKind::Control, move |ctx| {
        if first_tick {
            first_tick = false;
            for index in 0..ctx.child_count() {
                assert_eq!(ctx.tick_child(index)?, TickOutcome::Running);
            }
            Ok(Status::Running)
        } else {
            halt_children(ctx)?;
            Ok(Status::Success)
        }
    });
    let mut tree = TreeBuilder::new()
        .build(
            node(control)
                .named("root")
                .child(node(failing).named("zero"))
                .child(node(first).named("one"))
                .child(node(second).named("two")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("halt failed"), "{err}");
    let mut recorded = halted.lock().unwrap().clone();
    recorded.sort();
    assert_eq!(recorded, vec!["one", "two", "zero"]);
    for path in ["root/zero", "root/one", "root/two"] {
        let id = tree.node_id(path).unwrap();
        assert_eq!(tree.state(id), NodeState::Idle, "{path}");
    }

    let ran = Arc::new(AtomicBool::new(false));
    let ran_cb = Arc::clone(&ran);
    let reset_control = FnNode::new(NodeKind::Control, move |ctx| {
        reset_children(ctx)?;
        ran_cb.store(true, Ordering::SeqCst);
        Ok(Status::Success)
    });
    let mut tree = TreeBuilder::new()
        .build(
            node(reset_control)
                .named("root")
                .child(always_success().named("child")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(ran.load(Ordering::SeqCst));
    assert_eq!(
        tree.state(tree.node_id("root/child").unwrap()),
        NodeState::Idle
    );
}
