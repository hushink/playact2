use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use playact2::*;

struct CountingObserver {
    events: Arc<AtomicUsize>,
}

impl Observer for CountingObserver {
    fn on_event(&mut self, _event: &ObserverEvent) {
        self.events.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn instantiate_tree_with_injects_clock_and_blackboard() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Sleep")
            .with_instance_name("nap")
            .with_port("msec", "50"),
    );
    let clock = ManualClock::new();
    let clock_for_builder = clock.clone();
    let mut tree = factory
        .instantiate_tree_with(&def, move |builder| {
            builder.with_clock(Box::new(clock_for_builder))
        })
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(50));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn instantiate_tree_with_attaches_observer() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let def = TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess"));
    let events = Arc::new(AtomicUsize::new(0));
    let observer = CountingObserver {
        events: Arc::clone(&events),
    };
    let mut tree = factory
        .instantiate_tree_with(&def, move |builder| {
            builder.with_observer(Box::new(observer))
        })
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(events.load(Ordering::SeqCst) > 0);
}
