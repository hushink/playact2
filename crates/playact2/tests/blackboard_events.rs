use std::sync::{Arc, Mutex};

use playact2::{
    AlwaysSuccess, BlackboardChangeKind, BlackboardError, Key, NodeBuilder, Observer,
    ObserverEvent, Tree, TreeBuilder, node,
};

struct RecordingObserver {
    events: Arc<Mutex<Vec<ObserverEvent>>>,
}

impl Observer for RecordingObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        self.events.lock().unwrap().push(event.clone());
    }
}

fn setup(root: NodeBuilder) -> (Tree, Arc<Mutex<Vec<ObserverEvent>>>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let observer = RecordingObserver {
        events: Arc::clone(&events),
    };
    let tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(root)
        .unwrap();
    (tree, events)
}

fn drain(events: &Arc<Mutex<Vec<ObserverEvent>>>) -> Vec<ObserverEvent> {
    std::mem::take(&mut *events.lock().unwrap())
}

#[test]
fn tree_set_and_remove_blackboard_emit_observer_events() {
    let (mut tree, events) = setup(node(AlwaysSuccess::new()).named("leaf"));
    let count = Key::<u32>::new("count");

    tree.set_blackboard(&count, 3).unwrap();
    assert_eq!(tree.blackboard().get(&count).unwrap(), Some(3));
    let emitted = drain(&events);
    assert_eq!(emitted.len(), 1);
    match &emitted[0] {
        ObserverEvent::BlackboardChanged(change) => {
            assert_eq!(change.key, "count");
            match &change.kind {
                BlackboardChangeKind::Written(view) => {
                    assert_eq!(view.downcast_ref::<u32>(), Some(&3));
                }
                other => panic!("unexpected change kind: {other:?}"),
            }
        }
        other => panic!("unexpected event: {other:?}"),
    }

    let mismatch = tree.set_blackboard(&Key::<String>::new("count"), "oops".to_string());
    assert!(matches!(
        mismatch,
        Err(BlackboardError::TypeMismatch { .. })
    ));
    assert!(drain(&events).is_empty());
    assert_eq!(tree.blackboard().get(&count).unwrap(), Some(3));

    assert_eq!(tree.remove_blackboard(&count).unwrap(), Some(3));
    assert_eq!(tree.blackboard().get(&count).unwrap(), None);
    let emitted = drain(&events);
    assert_eq!(emitted.len(), 1);
    assert!(matches!(
        &emitted[0],
        ObserverEvent::BlackboardChanged(change)
            if change.key == "count"
                && matches!(change.kind, BlackboardChangeKind::Removed)
    ));

    assert_eq!(tree.remove_blackboard(&count).unwrap(), None);
    assert!(drain(&events).is_empty());
}

#[test]
fn tree_unset_and_copy_blackboard_emit_only_on_change() {
    let (mut tree, events) = setup(node(AlwaysSuccess::new()).named("leaf"));
    let a = Key::<u32>::new("a");
    tree.blackboard_mut().set(&a, 7).unwrap();
    tree.blackboard_mut()
        .set(&Key::<String>::new("b"), "hi".to_string())
        .unwrap();
    let emitted = drain(&events);
    assert_eq!(emitted.len(), 2, "{emitted:?}");
    assert!(matches!(
        &emitted[0],
        ObserverEvent::BlackboardChanged(change)
            if change.key == "a"
                && matches!(&change.kind, BlackboardChangeKind::Written(view)
                    if view.downcast_ref::<u32>() == Some(&7))
    ));
    assert!(matches!(
        &emitted[1],
        ObserverEvent::BlackboardChanged(change)
            if change.key == "b"
                && matches!(&change.kind, BlackboardChangeKind::Written(view)
                    if view.downcast_ref::<String>().map(String::as_str) == Some("hi"))
    ));

    let mismatch = tree.copy_blackboard_entry("a", "b");
    assert!(matches!(
        mismatch,
        Err(BlackboardError::TypeMismatch { .. })
    ));
    assert!(drain(&events).is_empty());

    assert!(tree.copy_blackboard_entry("a", "c").unwrap());
    assert_eq!(
        tree.blackboard().get(&Key::<u32>::new("c")).unwrap(),
        Some(7)
    );
    let emitted = drain(&events);
    assert_eq!(emitted.len(), 1);
    match &emitted[0] {
        ObserverEvent::BlackboardChanged(change) => {
            assert_eq!(change.key, "c");
            match &change.kind {
                BlackboardChangeKind::Written(view) => {
                    assert_eq!(view.downcast_ref::<u32>(), Some(&7));
                }
                other => panic!("unexpected change kind: {other:?}"),
            }
        }
        other => panic!("unexpected event: {other:?}"),
    }

    assert!(!tree.copy_blackboard_entry("missing", "d").unwrap());
    assert!(!tree.blackboard().contains("d"));
    assert!(drain(&events).is_empty());

    assert!(tree.unset_blackboard("a"));
    assert!(!tree.blackboard().contains("a"));
    let emitted = drain(&events);
    assert_eq!(emitted.len(), 1);
    assert!(matches!(
        &emitted[0],
        ObserverEvent::BlackboardChanged(change)
            if change.key == "a" && matches!(change.kind, BlackboardChangeKind::Removed)
    ));

    assert!(!tree.unset_blackboard("a"));
    assert!(drain(&events).is_empty());

    let wrong_type = tree.remove_blackboard(&Key::<String>::new("c"));
    assert!(matches!(
        wrong_type,
        Err(BlackboardError::TypeMismatch { .. })
    ));
    assert!(tree.blackboard().contains("c"));
    assert!(drain(&events).is_empty());
}
