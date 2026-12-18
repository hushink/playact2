use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use playact2::*;

#[derive(Clone)]
struct ManualClock {
    base: Instant,
    elapsed: Arc<Mutex<Duration>>,
}

impl ManualClock {
    fn new() -> Self {
        Self {
            base: Instant::now(),
            elapsed: Arc::new(Mutex::new(Duration::ZERO)),
        }
    }

    fn advance(&self, delta: Duration) {
        *self.elapsed.lock().unwrap() += delta;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        self.base + *self.elapsed.lock().unwrap()
    }
}

#[test]
fn always_success_and_failure_actions() {
    let mut tree = TreeBuilder::new().build(always_success()).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut tree = TreeBuilder::new().build(always_failure()).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let mut tree = TreeBuilder::new()
        .build(node(AlwaysSuccess::new()))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let mut tree = TreeBuilder::new()
        .build(node(AlwaysFailure::new()))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

#[test]
fn sleep_zero_msec_completes_immediately() {
    let mut tree = TreeBuilder::new().build(sleep(0)).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn sleep_uses_injected_clock() {
    let clock = ManualClock::new();
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .build(sleep(50))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(49));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(1));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn sleep_halt_resets_timer() {
    let clock = ManualClock::new();
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .build(sleep(50))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(30));
    tree.halt().unwrap();
    assert_eq!(tree.state(tree.root_id()), NodeState::Idle);

    // After a restart, timing starts from the new instant.
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(40));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(10));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn sleep_restarts_after_success_when_ticked_again() {
    let clock = ManualClock::new();
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .build(node(Sleep::new(20)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(20));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(20));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}
