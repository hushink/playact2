mod common;

use common::RecordingObserver;
use playact2::{BlackboardChangeKind, Key, NodeState, ObserverEvent, always_success};

#[test]
fn observer_added_at_runtime_receives_subsequent_events() {
    let mut tree = playact2::TreeBuilder::new()
        .build(always_success())
        .unwrap();
    let (observer, events) = RecordingObserver::new();
    tree.add_observer(Box::new(observer));

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    tree.set_blackboard(&Key::<u32>::new("count"), 5).unwrap();

    let recorded = events.borrow();
    assert!(
        recorded
            .iter()
            .any(|event| matches!(event, ObserverEvent::TreeTickStarted { sequence: 1 }))
    );
    assert!(recorded.iter().any(|event| matches!(
        event,
        ObserverEvent::NodeStateChanged(change)
            if change.old == NodeState::Idle && change.new == NodeState::Success
    )));
    assert!(recorded.iter().any(|event| matches!(
        event,
        ObserverEvent::TreeTickFinished {
            sequence: 1,
            root_state: NodeState::Success
        }
    )));
    assert!(recorded.iter().any(|event| matches!(
        event,
        ObserverEvent::BlackboardChanged(change)
            if change.key == "count"
                && matches!(change.kind, BlackboardChangeKind::Written(_))
    )));
}
