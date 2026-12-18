use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use playact2::*;

#[test]
fn async_action_fn_runs_spawn_poll_and_resets_after_completion() {
    let executor = ManualExecutor::new();
    let done = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicUsize::new(0));
    let done_for_start = Arc::clone(&done);
    let started_for_start = Arc::clone(&started);
    let done_for_poll = Arc::clone(&done);

    let async_node = async_action_fn(
        move |ctx| {
            started_for_start.fetch_add(1, Ordering::SeqCst);
            done_for_start.store(false, Ordering::SeqCst);
            let done = Arc::clone(&done_for_start);
            ctx.executor().spawn(Box::new(move |_token| {
                done.store(true, Ordering::SeqCst);
            }))?;
            Ok(())
        },
        move |_ctx| {
            Ok(if done_for_poll.load(Ordering::SeqCst) {
                Status::Success
            } else {
                Status::Running
            })
        },
        |_ctx| Ok(()),
    );
    let mut tree = TreeBuilder::new()
        .with_executor(Box::new(executor.clone()))
        .build(node(async_node).named("async_work"))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(started.load(Ordering::SeqCst), 1);
    executor.run_all();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(started.load(Ordering::SeqCst), 1);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(started.load(Ordering::SeqCst), 2);
    executor.run_all();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn async_action_fn_propagates_errors_and_resets_activation() {
    let started = Arc::new(AtomicUsize::new(0));
    let polls = Arc::new(AtomicUsize::new(0));
    let started_cb = Arc::clone(&started);
    let polls_cb = Arc::clone(&polls);
    let mut tree = TreeBuilder::new()
        .build(node(async_action_fn(
            move |_ctx| {
                started_cb.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
            move |_ctx| {
                if polls_cb.fetch_add(1, Ordering::SeqCst) == 0 {
                    Err(NodeError::new("poll failed"))
                } else {
                    Ok(Status::Success)
                }
            },
            |_ctx| Ok(()),
        )))
        .unwrap();

    assert!(tree.tick_once().is_err());
    assert_eq!(started.load(Ordering::SeqCst), 1);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(started.load(Ordering::SeqCst), 2);
}

#[test]
fn async_action_fn_halt_cancels_and_kind_is_action() {
    let cancelled = Arc::new(AtomicBool::new(false));
    let cancelled_cb = Arc::clone(&cancelled);
    let async_node = async_action_fn(
        |_ctx| Ok(()),
        |_ctx| Ok(Status::Running),
        move |_ctx| {
            cancelled_cb.store(true, Ordering::SeqCst);
            Ok(())
        },
    );
    assert_eq!(async_node.kind(), NodeKind::Action);

    let mut tree = TreeBuilder::new()
        .build(node(async_node).named("running"))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert!(cancelled.load(Ordering::SeqCst));
}

#[test]
fn fn_async_action_works_directly_with_async_node_adapter() {
    let started = Arc::new(AtomicBool::new(false));
    let started_cb = Arc::clone(&started);
    let adapter = AsyncNodeAdapter::from_fns(
        move |_ctx| {
            started_cb.store(true, Ordering::SeqCst);
            Ok(())
        },
        |_ctx| Ok(Status::Success),
        |_ctx| Ok(()),
    );
    let mut tree = TreeBuilder::new().build(node(adapter)).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(started.load(Ordering::SeqCst));

    let direct = AsyncNodeAdapter::new(FnAsyncAction::new(
        |_ctx| Ok(()),
        |_ctx| Ok(Status::Success),
        |_ctx| Ok(()),
    ));
    let mut tree = TreeBuilder::new().build(node(direct)).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}
