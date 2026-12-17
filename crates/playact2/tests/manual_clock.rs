use std::time::Duration;

use playact2::*;

#[test]
fn manual_clock_advances_deterministically_and_shares_state() {
    let clock = ManualClock::new();
    let start = clock.now();
    assert_eq!(clock.elapsed(), Duration::ZERO);

    clock.advance(Duration::from_millis(10));
    assert_eq!(clock.now(), start + Duration::from_millis(10));
    assert_eq!(clock.elapsed(), Duration::from_millis(10));

    let clone = clock.clone();
    clone.advance(Duration::from_millis(5));
    assert_eq!(clock.now(), start + Duration::from_millis(15));
    assert_eq!(clone.elapsed(), Duration::from_millis(15));

    clock.set_elapsed(Duration::from_secs(1));
    assert_eq!(clone.now(), start + Duration::from_secs(1));
}

#[test]
fn manual_clock_drives_sleep_node_without_wall_clock() {
    let clock = ManualClock::new();
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .build(node(Sleep::new(50)).named("sleep"))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(49));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(1));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
}
