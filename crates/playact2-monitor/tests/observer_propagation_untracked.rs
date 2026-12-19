use std::sync::{Arc, Mutex};

use playact2::*;
use playact2_monitor::*;
use serde_json::json;

struct RecordingObserver(Arc<Mutex<Vec<ObserverEvent>>>);

impl Observer for RecordingObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        self.0.lock().unwrap().push(event.clone());
    }
}

#[test]
fn online_edit_propagates_when_monitor_observer_was_created_but_not_attached() {
    let monitor = Monitor::new();
    let _unused_observer = monitor.observer();
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(RecordingObserver(Arc::clone(&recorded))))
        .build(always_success())
        .unwrap();
    tree.blackboard_mut().set(&Key::<u32>::new("a"), 1).unwrap();
    recorded.lock().unwrap().clear();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

    monitor.queue_blackboard_edit(Some("r1".into()), "a", json!(2), None);
    monitor.apply_pending_commands(&mut tree);
    assert_eq!(
        tree.blackboard().get(&Key::<u32>::new("a")).unwrap(),
        Some(2)
    );
    let snapshot = monitor.blackboard_snapshot();
    assert_eq!(
        snapshot.entries[0].value.value,
        Some(json!(2)),
        "monitor mirror must still update"
    );
    let recorded = recorded.lock().unwrap();
    assert_eq!(recorded.len(), 1, "{recorded:?}");
    assert!(matches!(
        &recorded[0],
        ObserverEvent::BlackboardChanged(change)
            if change.key == "a"
                && matches!(&change.kind, BlackboardChangeKind::Written(view)
                    if view.downcast_ref::<u32>() == Some(&2))
    ));
}
