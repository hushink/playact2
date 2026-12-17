mod common;

use common::RecordingObserver;
use playact2::{NodeState, ObserverEvent, TreeBuilder, always_success};

#[test]
fn remove_observer_stops_delivery_and_returns_false_for_unknown_id() {
    let mut tree = TreeBuilder::new().build(always_success()).unwrap();
    let (observer1, events1) = RecordingObserver::new();
    let (observer2, events2) = RecordingObserver::new();
    let id1 = tree.add_observer(Box::new(observer1));
    let id2 = tree.add_observer(Box::new(observer2));
    assert_ne!(id1, id2);

    assert!(tree.remove_observer(id1));
    assert!(!tree.remove_observer(id1));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(events1.borrow().is_empty());
    assert_eq!(events2.borrow().len(), 3);
    assert!(
        events2
            .borrow()
            .iter()
            .any(|event| matches!(event, ObserverEvent::TreeTickStarted { sequence: 1 }))
    );

    assert!(tree.remove_observer(id2));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(events2.borrow().len(), 3);
}

#[test]
fn removing_runtime_observer_keeps_builder_observers() {
    let (builder_observer, builder_events) = RecordingObserver::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(builder_observer))
        .build(always_success())
        .unwrap();
    let (runtime_observer, runtime_events) = RecordingObserver::new();
    let id = tree.add_observer(Box::new(runtime_observer));

    assert!(tree.remove_observer(id));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(runtime_events.borrow().is_empty());
    assert_eq!(builder_events.borrow().len(), 3);
}
