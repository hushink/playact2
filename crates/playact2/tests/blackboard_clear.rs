use std::sync::{Arc, Mutex};

use playact2::{
    AlwaysSuccess, Blackboard, BlackboardChangeKind, Key, Observer, ObserverEvent, Tree,
    TreeBuilder, node,
};

struct RecordingObserver {
    events: Arc<Mutex<Vec<ObserverEvent>>>,
}

impl Observer for RecordingObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        self.events.lock().unwrap().push(event.clone());
    }
}

fn tree_with_observer() -> (Tree, Arc<Mutex<Vec<ObserverEvent>>>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let observer = RecordingObserver {
        events: Arc::clone(&events),
    };
    let tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(node(AlwaysSuccess::new()).named("leaf"))
        .unwrap();
    (tree, events)
}

#[test]
fn blackboard_clear_removes_all_entries_and_notifies_sorted() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<u32>::new("b"), 2).unwrap();
    bb.set(&Key::<u32>::new("a"), 1).unwrap();
    let log = Arc::new(Mutex::new(Vec::<(String, bool)>::new()));
    let log_for_cb = Arc::clone(&log);
    let _sub = bb.subscribe_entry(move |key, value| {
        log_for_cb
            .lock()
            .unwrap()
            .push((key.to_string(), value.is_some()));
    });

    assert_eq!(bb.clear(), vec!["a".to_string(), "b".to_string()]);
    assert!(bb.is_empty());
    assert_eq!(
        *log.lock().unwrap(),
        vec![("a".to_string(), false), ("b".to_string(), false)]
    );

    assert!(bb.clear().is_empty());
    assert_eq!(log.lock().unwrap().len(), 2);
}

#[test]
fn tree_clear_blackboard_emits_removed_events_in_sorted_order() {
    let (mut tree, events) = tree_with_observer();
    tree.blackboard_mut().set(&Key::<u32>::new("z"), 1).unwrap();
    tree.blackboard_mut()
        .set(&Key::<String>::new("a"), "x".to_string())
        .unwrap();

    assert_eq!(
        tree.clear_blackboard(),
        vec!["a".to_string(), "z".to_string()]
    );
    assert!(tree.blackboard().is_empty());
    let removed: Vec<String> = events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|event| match event {
            ObserverEvent::BlackboardChanged(change)
                if matches!(change.kind, BlackboardChangeKind::Removed) =>
            {
                Some(change.key.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(removed, vec!["a".to_string(), "z".to_string()]);

    assert!(tree.clear_blackboard().is_empty());
}
