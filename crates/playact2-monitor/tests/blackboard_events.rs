use playact2::*;
use playact2_monitor::*;
use serde_json::json;

#[test]
fn tree_blackboard_mutations_update_monitor_mirror() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    let mut events = monitor.subscribe();

    let key = Key::<u32>::new("count");
    tree.set_blackboard(&key, 5).unwrap();
    let snapshot = monitor.blackboard_snapshot();
    assert_eq!(snapshot.entries.len(), 1);
    assert_eq!(snapshot.entries[0].key, "count");
    assert_eq!(snapshot.entries[0].value.value, Some(json!(5)));
    assert!(matches!(
        events.try_recv().unwrap(),
        ObserverEvent::BlackboardChanged(change)
            if change.key == "count"
                && matches!(change.kind, BlackboardChangeKind::Written(_))
    ));

    tree.copy_blackboard_entry("count", "count_copy").unwrap();
    assert_eq!(monitor.blackboard_snapshot().entries.len(), 2);
    assert!(is_written(&events.try_recv().unwrap(), "count_copy"));

    tree.remove_blackboard(&key).unwrap();
    let snapshot = monitor.blackboard_snapshot();
    assert_eq!(snapshot.entries.len(), 1);
    assert_eq!(snapshot.entries[0].key, "count_copy");

    tree.unset_blackboard("count_copy");
    assert!(monitor.blackboard_snapshot().entries.is_empty());
}

fn is_written(event: &ObserverEvent, key: &str) -> bool {
    matches!(
        event,
        ObserverEvent::BlackboardChanged(change)
            if change.key == key && matches!(change.kind, BlackboardChangeKind::Written(_))
    )
}
