use playact2::*;
use playact2_monitor::Monitor;
use tokio::sync::broadcast::error::TryRecvError;

#[test]
fn custom_event_buffer_capacity_reports_lag() {
    let monitor = Monitor::with_buffer_capacities(2, 4);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    let mut rx = monitor.subscribe();
    tree.tick_once().unwrap();
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Lagged(1))));
}

#[test]
fn zero_buffer_capacity_is_clamped_to_one() {
    let monitor = Monitor::with_buffer_capacities(0, 0);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    let mut rx = monitor.subscribe();
    tree.tick_once().unwrap();
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Lagged(2))));
}
