use std::cell::RefCell;
use std::rc::Rc;

use playact2::*;

#[test]
fn observer_builder_runs_event_snapshot_and_flush_callbacks() {
    let events = Rc::new(RefCell::new(Vec::<String>::new()));
    let events_cb = Rc::clone(&events);
    let snapshots = Rc::new(RefCell::new(0usize));
    let snapshots_cb = Rc::clone(&snapshots);
    let flushed = Rc::new(RefCell::new(0usize));
    let flushed_cb = Rc::clone(&flushed);

    let observer = ObserverFn::new()
        .on_event(move |event| events_cb.borrow_mut().push(format!("{event:?}")))
        .on_tree_snapshot(move |snapshot| *snapshots_cb.borrow_mut() = snapshot.nodes.len())
        .flush(move || *flushed_cb.borrow_mut() += 1);

    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(always_success().named("root"))
        .unwrap();
    assert_eq!(*snapshots.borrow(), 1);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(!events.borrow().is_empty());
    assert_eq!(*flushed.borrow(), 1);
}

#[test]
fn observer_builder_composes_event_and_meta_callbacks() {
    let seen = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let plain = Rc::clone(&seen);
    let with_meta = Rc::clone(&seen);
    let observer = ObserverFn::new()
        .on_event(move |_| plain.borrow_mut().push("event"))
        .on_event_with_meta(move |_, _| with_meta.borrow_mut().push("meta"));
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(always_success().named("root"))
        .unwrap();
    tree.tick_once().unwrap();
    let seen = seen.borrow();
    assert!(seen.contains(&"event"));
    assert!(seen.contains(&"meta"));
}

#[test]
fn observer_fn_convenience_returns_boxed_observer_and_supports_meta() {
    let count = Rc::new(RefCell::new(0usize));
    let count_cb = Rc::clone(&count);
    let observer: Box<dyn Observer> = observer_fn(move |event| {
        if matches!(event, ObserverEvent::TreeTickFinished { .. }) {
            *count_cb.borrow_mut() += 1;
        }
    });
    let mut tree = TreeBuilder::new()
        .with_observer(observer)
        .build(always_success().named("root"))
        .unwrap();
    tree.tick_once().unwrap();
    assert_eq!(*count.borrow(), 1);

    let meta_count = Rc::new(RefCell::new(0usize));
    let meta_count_cb = Rc::clone(&meta_count);
    let meta_observer = observer_fn_with_meta(move |_event, meta| {
        assert!(meta.tick_duration.is_some() || meta.elapsed >= std::time::Duration::ZERO);
        *meta_count_cb.borrow_mut() += 1;
    });
    let mut tree = TreeBuilder::new()
        .with_observer(meta_observer)
        .build(always_success().named("root"))
        .unwrap();
    tree.tick_once().unwrap();
    assert!(*meta_count.borrow() > 0);
}
