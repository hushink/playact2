use std::sync::{Arc, Mutex};

use playact2::*;
use playact2_monitor::*;
use serde_json::json;

struct RecordingObserver {
    events: Arc<Mutex<Vec<ObserverEvent>>>,
}

impl Observer for RecordingObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        self.events.lock().unwrap().push(event.clone());
    }
}

#[test]
fn monitor_online_edits_notify_other_tree_observers() {
    let monitor = Monitor::new();
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(RecordingObserver {
            events: Arc::clone(&events),
        }))
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    tree.blackboard_mut().set(&Key::<u32>::new("a"), 1).unwrap();
    events.lock().unwrap().clear();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

    monitor.queue_blackboard_edit(Some("s1".into()), "a", json!(2), None);
    monitor.apply_pending_commands(&mut tree);
    assert_eq!(
        monitor.blackboard_snapshot().entries[0].value.value,
        Some(json!(2))
    );
    {
        let log = events.lock().unwrap();
        assert_eq!(log.len(), 1);
        assert!(matches!(
            &log[0],
            ObserverEvent::BlackboardChanged(change)
                if change.key == "a"
                    && matches!(&change.kind, BlackboardChangeKind::Written(view)
                        if view.downcast_ref::<u32>() == Some(&2))
        ));
    }

    events.lock().unwrap().clear();
    monitor.queue_blackboard_unset(Some("d1".into()), "a");
    monitor.apply_pending_commands(&mut tree);
    assert!(monitor.blackboard_snapshot().entries.is_empty());
    {
        let log = events.lock().unwrap();
        assert_eq!(log.len(), 1);
        assert!(matches!(
            &log[0],
            ObserverEvent::BlackboardChanged(change)
                if change.key == "a" && matches!(change.kind, BlackboardChangeKind::Removed)
        ));
    }

    tree.blackboard_mut().set(&Key::<u32>::new("b"), 1).unwrap();
    tree.blackboard_mut().set(&Key::<u32>::new("c"), 2).unwrap();
    events.lock().unwrap().clear();
    monitor.queue_blackboard_clear(Some("c1".into()));
    monitor.apply_pending_commands(&mut tree);
    assert!(monitor.blackboard_snapshot().entries.is_empty());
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
    assert_eq!(removed, vec!["b".to_string(), "c".to_string()]);
}

#[test]
fn monitor_without_observer_still_updates_mirror_on_manual_apply() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new().build(always_success()).unwrap();
    tree.blackboard_mut().set(&Key::<u32>::new("a"), 1).unwrap();
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    monitor.queue_blackboard_edit(Some("s1".into()), "a", json!(5), None);
    monitor.apply_pending_commands(&mut tree);
    assert_eq!(
        monitor.blackboard_snapshot().entries[0].value.value,
        Some(json!(5))
    );
}
