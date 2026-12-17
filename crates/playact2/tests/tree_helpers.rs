use playact2::*;

mod common;
use common::RecordingObserver;

#[test]
fn apply_visitor_visits_every_node_with_snapshot_info() {
    let tree = TreeBuilder::new()
        .build(
            seq()
                .named("root")
                .child(node(AlwaysSuccess::new()).named("left"))
                .child(node(AlwaysFailure::new()).named("right")),
        )
        .unwrap();
    let mut visited = Vec::new();
    tree.apply_visitor(|snapshot| {
        visited.push((snapshot.full_path.clone(), snapshot.state));
    });
    assert_eq!(
        visited,
        vec![
            ("root".to_string(), NodeState::Idle),
            ("root/left".to_string(), NodeState::Idle),
            ("root/right".to_string(), NodeState::Idle),
        ]
    );
}

#[test]
fn blackboard_backup_and_restore_restore_entries_and_notify_observers() {
    let mut initial = Blackboard::new();
    initial.set(&Key::<i32>::new("a"), 1).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(initial)
        .build(always_success())
        .unwrap();
    let (observer, events) = RecordingObserver::new();
    tree.add_observer(Box::new(observer));
    let backup = tree.blackboard_backup();

    tree.set_blackboard(&Key::<i32>::new("a"), 2).unwrap();
    tree.set_blackboard(&Key::<i32>::new("b"), 3).unwrap();
    events.borrow_mut().clear();

    tree.restore_blackboard(&backup);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("a")).unwrap(),
        Some(1)
    );
    assert!(!tree.blackboard().contains("b"));

    let recorded = events.borrow();
    let removed_b = recorded.iter().any(|event| {
        matches!(
            event,
            ObserverEvent::BlackboardChanged(BlackboardChange {
                key,
                kind: BlackboardChangeKind::Removed
            }) if key == "b"
        )
    });
    let written_a = recorded.iter().any(|event| {
        matches!(
            event,
            ObserverEvent::BlackboardChanged(BlackboardChange {
                key,
                kind: BlackboardChangeKind::Written(view)
            }) if key == "a" && view.downcast_ref::<i32>() == Some(&1)
        )
    });
    assert!(removed_b, "expected Removed event for b");
    assert!(written_a, "expected Written event for restored a");
}
