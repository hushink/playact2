use playact2::{NodeId, NodeState, NodeStateChange, Observer, ObserverEvent};
use playact2_logger::{LogNodeState, StatisticsObserver};

fn transition(node: u32, old: NodeState, new: NodeState) -> ObserverEvent {
    ObserverEvent::NodeStateChanged(NodeStateChange {
        node: NodeId::new(node),
        old,
        new,
        tick_seq: 1,
    })
}

#[test]
fn statistics_track_current_status_last_result_and_transitions() {
    let mut observer = StatisticsObserver::new();
    assert_eq!(
        observer.stats().nodes.get(&0).map(|n| n.current_status),
        None
    );

    observer.on_event(&transition(0, NodeState::Idle, NodeState::Running));
    let node = observer.stats().nodes[&0].clone();
    assert_eq!(node.current_status, LogNodeState::Running);
    assert_eq!(node.last_result, LogNodeState::Idle);
    assert_eq!(node.transitions_count, 1);

    observer.on_event(&transition(0, NodeState::Running, NodeState::Success));
    let node = observer.stats().nodes[&0].clone();
    assert_eq!(node.current_status, LogNodeState::Success);
    assert_eq!(node.last_result, LogNodeState::Success);
    assert_eq!(node.transitions_count, 2);

    observer.on_event(&transition(0, NodeState::Success, NodeState::Running));
    let node = observer.stats().nodes[&0].clone();
    assert_eq!(node.current_status, LogNodeState::Running);
    assert_eq!(node.last_result, LogNodeState::Success);
    assert_eq!(node.transitions_count, 3);

    observer.on_event(&transition(0, NodeState::Running, NodeState::Skipped));
    let node = observer.stats().nodes[&0].clone();
    assert_eq!(node.current_status, LogNodeState::Skipped);
    assert_eq!(node.last_result, LogNodeState::Success);
    assert_eq!(node.transitions_count, 4);

    observer.on_event(&transition(0, NodeState::Skipped, NodeState::Idle));
    let node = observer.stats().nodes[&0].clone();
    assert_eq!(node.current_status, LogNodeState::Idle);
    assert_eq!(node.last_result, LogNodeState::Success);
    assert_eq!(node.transitions_count, 4);
}

#[test]
fn statistics_state_fields_are_serialized() {
    let mut observer = StatisticsObserver::new();
    observer.on_event(&transition(1, NodeState::Idle, NodeState::Failure));
    let json = serde_json::to_value(observer.stats()).unwrap();
    assert_eq!(json["nodes"]["1"]["current_status"], "failure");
    assert_eq!(json["nodes"]["1"]["last_result"], "failure");
    assert_eq!(json["nodes"]["1"]["transitions_count"], 1);
}
