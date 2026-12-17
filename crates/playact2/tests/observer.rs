mod common;

use common::{RecordingObserver, StubContext};
use playact2::{
    BlackboardChange, BlackboardChangeKind, NodeContext, NodeErrorEvent, NodeId, NodeState,
    NodeStateChange, ObserverEvent, ValueView,
};

#[test]
fn events_are_delivered_to_observers_in_order() {
    let mut ctx = StubContext::new();
    let (observer, events) = RecordingObserver::new();
    ctx.observers.push(Box::new(observer));

    ctx.notify(ObserverEvent::TreeTickStarted { sequence: 1 });
    ctx.notify(ObserverEvent::NodeStateChanged(NodeStateChange {
        node: NodeId::new(0),
        old: NodeState::Idle,
        new: NodeState::Running,
        tick_seq: 1,
    }));
    ctx.notify(ObserverEvent::BlackboardChanged(BlackboardChange::written(
        "speed",
        ValueView::new(1.5f64),
    )));
    ctx.notify(ObserverEvent::BlackboardChanged(BlackboardChange::removed(
        "speed",
    )));
    ctx.notify(ObserverEvent::NodeError(NodeErrorEvent {
        node: NodeId::new(0),
        message: "boom".to_string(),
    }));
    ctx.notify(ObserverEvent::TreeTickFinished {
        sequence: 1,
        root_state: NodeState::Running,
    });

    let recorded = events.borrow();
    assert_eq!(recorded.len(), 6);
    match &recorded[1] {
        ObserverEvent::NodeStateChanged(change) => {
            assert_eq!(change.node, NodeId::new(0));
            assert_eq!(change.old, NodeState::Idle);
            assert_eq!(change.new, NodeState::Running);
            assert_eq!(change.tick_seq, 1);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    match &recorded[2] {
        ObserverEvent::BlackboardChanged(change) => {
            assert_eq!(change.key, "speed");
            match &change.kind {
                BlackboardChangeKind::Written(view) => {
                    assert_eq!(view.downcast_ref::<f64>(), Some(&1.5));
                }
                other => panic!("unexpected kind: {other:?}"),
            }
        }
        other => panic!("unexpected event: {other:?}"),
    }
    match &recorded[3] {
        ObserverEvent::BlackboardChanged(change) => {
            assert!(matches!(change.kind, BlackboardChangeKind::Removed));
        }
        other => panic!("unexpected event: {other:?}"),
    }
    match &recorded[4] {
        ObserverEvent::NodeError(err) => {
            assert_eq!(err.node, NodeId::new(0));
            assert_eq!(err.message, "boom");
        }
        other => panic!("unexpected event: {other:?}"),
    }
    match &recorded[5] {
        ObserverEvent::TreeTickFinished {
            sequence,
            root_state,
        } => {
            assert_eq!(*sequence, 1);
            assert_eq!(*root_state, NodeState::Running);
        }
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn events_are_cloneable_for_buffering() {
    let event = ObserverEvent::TreeTickStarted { sequence: 7 };
    let cloned = event.clone();
    assert!(matches!(
        cloned,
        ObserverEvent::TreeTickStarted { sequence: 7 }
    ));
}
