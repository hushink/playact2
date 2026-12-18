use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use playact2::*;

struct PendingOnce {
    polls: Arc<AtomicUsize>,
    result: Result<Status, &'static str>,
}

impl Future for PendingOnce {
    type Output = Result<Status, NodeError>;

    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
        let poll = self.polls.fetch_add(1, Ordering::SeqCst);
        if poll == 0 {
            Poll::Pending
        } else {
            Poll::Ready(self.result.map_err(NodeError::new))
        }
    }
}

#[test]
fn future_action_runs_polls_restarts_and_gets_context() {
    let futures_created = Arc::new(AtomicUsize::new(0));
    let created_cb = Arc::clone(&futures_created);
    let seen_name = Arc::new(Mutex::new(None::<String>));
    let seen_name_cb = Arc::clone(&seen_name);

    let async_node = future_action(move |ctx| {
        *seen_name_cb.lock().unwrap() = Some(ctx.name().to_string());
        let _created = created_cb.fetch_add(1, Ordering::SeqCst);
        let polls = Arc::new(AtomicUsize::new(0));
        async move {
            PendingOnce {
                polls,
                result: Ok(Status::Success),
            }
            .await
        }
    });
    let mut tree = TreeBuilder::new()
        .build(node(async_node).named("future_work"))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(futures_created.load(Ordering::SeqCst), 1);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(seen_name.lock().unwrap().as_deref(), Some("future_work"));

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(futures_created.load(Ordering::SeqCst), 2);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn from_future_propagates_errors_and_resets_activation() {
    let created = Arc::new(AtomicUsize::new(0));
    let created_cb = Arc::clone(&created);
    let adapter = AsyncNodeAdapter::from_future(move |_ctx| {
        let call = created_cb.fetch_add(1, Ordering::SeqCst);
        let polls = Arc::new(AtomicUsize::new(0));
        async move {
            if call == 0 {
                Err(NodeError::new("future failed"))
            } else {
                PendingOnce {
                    polls,
                    result: Ok(Status::Success),
                }
                .await
            }
        }
    });
    let mut tree = TreeBuilder::new().build(node(adapter)).unwrap();
    assert!(tree.tick_once().is_err());
    assert_eq!(created.load(Ordering::SeqCst), 1);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(created.load(Ordering::SeqCst), 2);
}

#[test]
fn future_action_halt_drops_future_and_restarts_on_next_tick() {
    let dropped = Arc::new(AtomicBool::new(false));
    let dropped_cb = Arc::clone(&dropped);
    let created = Arc::new(AtomicUsize::new(0));
    let created_cb = Arc::clone(&created);

    struct DropGuard(Arc<AtomicBool>);
    impl Drop for DropGuard {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    let async_node = future_action(move |_ctx| {
        let call = created_cb.fetch_add(1, Ordering::SeqCst);
        let guard = DropGuard(Arc::clone(&dropped_cb));
        async move {
            let _guard = guard;
            if call == 0 {
                std::future::pending::<()>().await;
                Ok(Status::Success)
            } else {
                Ok(Status::Success)
            }
        }
    });
    let mut tree = TreeBuilder::new().build(node(async_node)).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert!(!dropped.load(Ordering::SeqCst));
    tree.halt().unwrap();
    assert!(dropped.load(Ordering::SeqCst));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(created.load(Ordering::SeqCst), 2);
}

#[test]
fn future_waker_wakes_tree_signal_and_direct_future_action_works() {
    let waker_slot: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
    let slot_cb = Arc::clone(&waker_slot);

    struct WakeFuture {
        slot: Arc<Mutex<Option<Waker>>>,
    }
    impl Future for WakeFuture {
        type Output = Result<Status, NodeError>;
        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            *self.slot.lock().unwrap() = Some(cx.waker().clone());
            Poll::Pending
        }
    }

    let action = FutureAction::new(move |_ctx| WakeFuture {
        slot: Arc::clone(&slot_cb),
    });
    let adapter = AsyncNodeAdapter::new(action);
    let mut tree = TreeBuilder::new().build(node(adapter)).unwrap();
    let signal = tree.wake_up_signal();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);

    let waker = waker_slot
        .lock()
        .unwrap()
        .take()
        .expect("future should register its waker");
    std::thread::spawn(move || waker.wake()).join().unwrap();
    assert!(signal.wait_timeout(Duration::from_millis(100)));
}
