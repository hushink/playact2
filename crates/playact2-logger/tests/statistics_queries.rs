use std::time::Duration;

use playact2::*;
use playact2_logger::StatisticsObserver;

fn transition(node: u32, old: NodeState, new: NodeState) -> ObserverEvent {
    ObserverEvent::NodeStateChanged(NodeStateChange {
        node: NodeId::new(node),
        old,
        new,
        tick_seq: 1,
    })
}

#[test]
fn statistics_observer_tracks_last_timestamp_and_reset() {
    let observer = StatisticsObserver::new();
    let handle = observer.handle();
    let mut observer = observer;
    Observer::on_event_with_meta(
        &mut observer,
        &transition(0, NodeState::Idle, NodeState::Running),
        &EventMeta {
            timestamp: std::time::Instant::now(),
            elapsed: Duration::from_millis(5),
            tick_duration: None,
        },
    );
    Observer::on_event_with_meta(
        &mut observer,
        &transition(0, NodeState::Running, NodeState::Success),
        &EventMeta {
            timestamp: std::time::Instant::now(),
            elapsed: Duration::from_millis(40),
            tick_duration: None,
        },
    );
    let node = handle.stats().nodes[&0].clone();
    assert_eq!(node.last_timestamp, Some(Duration::from_millis(40)));
    assert_eq!(node.transitions_count, 2);

    observer.reset_statistics();
    assert!(handle.stats().nodes.is_empty());
}

#[test]
fn statistics_observer_exposes_path_and_uid_lookups_from_tree_snapshot() {
    let observer = StatisticsObserver::new();
    let handle = observer.handle();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(
            seq()
                .named("root")
                .child(always_success().named("a"))
                .child(always_failure().named("b")),
        )
        .unwrap();
    tree.tick_once().unwrap();

    let root = tree.node_id("root").unwrap();
    let a = tree.node_id("root/a").unwrap();
    assert_eq!(handle.path_to_uid("root/a"), Some(a));
    assert_eq!(handle.uid_to_path(a).as_deref(), Some("root/a"));
    assert_eq!(handle.path_to_uid("missing"), None);
    assert_eq!(handle.uid_to_path(NodeId::new(99)), None);

    let a_stats = handle.get_statistics_by_path("root/a").unwrap();
    assert_eq!(a_stats.success, 1);
    assert_eq!(handle.get_statistics_by_uid(a).unwrap(), a_stats);
    assert_eq!(handle.get_statistics_by_uid(root).unwrap().failure, 1);
    assert!(handle.get_statistics_by_path("missing").is_none());

    let stats = handle.stats();
    assert_eq!(stats.ticks_started, 1);
}
