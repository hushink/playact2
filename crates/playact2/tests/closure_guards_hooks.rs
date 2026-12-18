use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use playact2::*;

#[test]
fn guard_fn_closure_supports_scope_state_and_outcomes() {
    let guard = guard_fn(GuardScope::ActivationOnly, |_ctx| {
        Ok(GuardOutcome::Continue)
    });
    assert_eq!(guard.scope(), GuardScope::ActivationOnly);

    let calls = Arc::new(AtomicUsize::new(0));
    let calls_cb = Arc::clone(&calls);
    let always = guard_fn(GuardScope::Always, move |_ctx| {
        let call = calls_cb.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(if call == 1 {
            GuardOutcome::Skip
        } else {
            GuardOutcome::Continue
        })
    });
    let mut tree = TreeBuilder::new()
        .build(node(AlwaysSuccess::new()).with_guard(always))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn hook_fn_closures_run_before_after_override_and_halt() {
    let events = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let tick_events = Arc::clone(&events);
    let before_events = Arc::clone(&events);
    let after_events = Arc::clone(&events);
    let mut tree = TreeBuilder::new()
        .build(
            action_fn("work", move |_ctx| {
                tick_events.lock().unwrap().push("tick");
                Ok(Status::Success)
            })
            .with_hook(before_tick_fn(move |_ctx| {
                before_events.lock().unwrap().push("before");
                Ok(())
            }))
            .with_hook(after_tick_fn(move |_ctx, status| {
                assert_eq!(status, Status::Success);
                after_events.lock().unwrap().push("after");
                Ok(())
            })),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(*events.lock().unwrap(), vec!["before", "tick", "after"]);

    let mut override_tree = TreeBuilder::new()
        .build(
            node(AlwaysSuccess::new()).with_hook(after_tick_override_fn(|_ctx, _status| {
                Ok(Some(Status::Failure))
            })),
        )
        .unwrap();
    assert_eq!(override_tree.tick_once().unwrap(), NodeState::Failure);

    let halted = Arc::new(AtomicBool::new(false));
    let halted_cb = Arc::clone(&halted);
    let mut running_tree = TreeBuilder::new()
        .build(
            action_fn("running", |_ctx| Ok(Status::Running)).with_hook(after_halt_fn(
                move |_ctx| {
                    halted_cb.store(true, Ordering::SeqCst);
                    Ok(())
                },
            )),
        )
        .unwrap();
    assert_eq!(running_tree.tick_once().unwrap(), NodeState::Running);
    running_tree.halt().unwrap();
    assert!(halted.load(Ordering::SeqCst));
}

#[test]
fn hook_fn_builder_composes_closures_and_preserves_after_tick_order() {
    let events = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let before_events = Arc::clone(&events);
    let after_events = Arc::clone(&events);
    let hook = Box::new(
        hook_fn()
            .before_tick(move |_ctx| {
                before_events.lock().unwrap().push("before");
                Ok(())
            })
            .after_tick(move |_ctx, _status| {
                after_events.lock().unwrap().push("after");
                Ok(())
            })
            .after_tick_override(|_ctx, _status| Ok(Some(Status::Failure))),
    );
    let mut tree = TreeBuilder::new()
        .build(node(AlwaysSuccess::new()).with_hook(hook))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(*events.lock().unwrap(), vec!["before", "after"]);
}
