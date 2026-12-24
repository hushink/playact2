use playact2::*;
use playact2_monitor::*;

#[test]
fn monitor_observer_receives_tree_snapshot_at_build_time() {
    let monitor = Monitor::new();
    let _tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(seq().named("root").child(always_success().named("done")))
        .unwrap();

    let snapshot = monitor
        .tree_snapshot()
        .expect("MonitorObserver should publish the snapshot passed to on_tree_snapshot");
    assert_eq!(snapshot.nodes.len(), 2);
    assert!(snapshot.nodes.iter().any(|node| node.name == "root"));
    assert!(snapshot.nodes.iter().any(|node| node.name == "done"));
}

#[test]
fn monitor_observer_added_at_runtime_receives_snapshot() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .build(always_success().named("root"))
        .unwrap();
    assert!(monitor.tree_snapshot().is_none());

    tree.add_observer(Box::new(monitor.observer()));
    let snapshot = monitor
        .tree_snapshot()
        .expect("runtime add_observer should publish the initial snapshot");
    assert_eq!(snapshot.nodes.len(), 1);
    assert_eq!(snapshot.nodes[0].name, "root");
}
