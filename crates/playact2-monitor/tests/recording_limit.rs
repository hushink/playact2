use playact2::*;
use playact2_monitor::Monitor;

#[test]
fn recording_limit_caps_buffered_events_until_cleared() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();

    monitor.set_recording_limit(Some(2));
    monitor.start_recording();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(monitor.recorded_events().len(), 2);

    monitor.set_recording_limit(Some(0));
    monitor.start_recording();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(monitor.recorded_events().is_empty());

    monitor.set_recording_limit(None);
    monitor.start_recording();
    let mut fresh_tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    assert_eq!(fresh_tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(monitor.recorded_events().len(), 3);
}

#[test]
fn recording_limit_applies_across_multiple_ticks() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    monitor.set_recording_limit(Some(4));
    monitor.start_recording();
    tree.tick_once().unwrap();
    tree.tick_once().unwrap();
    assert_eq!(monitor.recorded_events().len(), 4);
    monitor.stop_recording();
    tree.tick_once().unwrap();
    assert_eq!(monitor.recorded_events().len(), 4);
}
