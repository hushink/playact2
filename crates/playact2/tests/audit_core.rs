use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use playact2::*;

#[derive(Clone)]
struct SharedEvents {
    inner: Arc<Mutex<Vec<(ObserverEvent, EventMeta)>>>,
}

impl SharedEvents {
    fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn snapshot(&self) -> Vec<(ObserverEvent, EventMeta)> {
        self.inner.lock().unwrap().clone()
    }
}

struct MetaObserver {
    events: SharedEvents,
    snapshots: Arc<Mutex<Vec<TreeSnapshot>>>,
}

impl Observer for MetaObserver {
    fn on_event(&mut self, _event: &ObserverEvent) {
        panic!("engine should call on_event_with_meta");
    }

    fn on_event_with_meta(&mut self, event: &ObserverEvent, meta: &EventMeta) {
        self.events
            .inner
            .lock()
            .unwrap()
            .push((event.clone(), *meta));
    }

    fn on_tree_snapshot(&mut self, snapshot: &TreeSnapshot) {
        self.snapshots.lock().unwrap().push(snapshot.clone());
    }
}

struct SlowNode {
    clock: ManualClock,
    duration: Duration,
}

impl Node for SlowNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.clock.advance(self.duration);
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn events_carry_engine_clock_timestamp_and_finished_tick_duration() {
    let clock = ManualClock::new();
    let events = SharedEvents::new();
    let snapshots = Arc::new(Mutex::new(Vec::new()));
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .with_observer(Box::new(MetaObserver {
            events: events.clone(),
            snapshots: Arc::clone(&snapshots),
        }))
        .build(node(SlowNode {
            clock: clock.clone(),
            duration: Duration::from_millis(25),
        }))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(snapshots.lock().unwrap().len(), 1);
    assert_eq!(snapshots.lock().unwrap()[0].nodes.len(), 1);
    assert_eq!(tree.last_tick_duration(), Some(Duration::from_millis(25)));

    let recorded = events.snapshot();
    let started = recorded
        .iter()
        .find(|(event, _)| matches!(event, ObserverEvent::TreeTickStarted { sequence: 1 }))
        .expect("tick started");
    let changed = recorded
        .iter()
        .find(|(event, _)| matches!(event, ObserverEvent::NodeStateChanged(_)))
        .expect("state changed");
    let finished = recorded
        .iter()
        .find(|(event, _)| matches!(event, ObserverEvent::TreeTickFinished { sequence: 1, .. }))
        .expect("tick finished");

    assert_eq!(started.1.elapsed, Duration::ZERO);
    assert_eq!(changed.1.elapsed, Duration::from_millis(25));
    assert_eq!(changed.1.tick_duration, None);
    assert_eq!(finished.1.elapsed, Duration::from_millis(25));
    assert_eq!(finished.1.tick_duration, Some(Duration::from_millis(25)));
    assert_eq!(
        finished.1.timestamp.duration_since(started.1.timestamp),
        Duration::from_millis(25)
    );

    clock.advance(Duration::from_millis(5));
    tree.set_blackboard(&Key::<i32>::new("x"), 1).unwrap();
    let recorded = events.snapshot();
    let bb = recorded
        .iter()
        .rev()
        .find(|(event, _)| matches!(event, ObserverEvent::BlackboardChanged(_)))
        .expect("blackboard changed");
    assert_eq!(bb.1.elapsed, Duration::from_millis(30));
    assert_eq!(bb.1.tick_duration, None);
}

#[test]
fn default_observer_on_event_receives_events_without_meta_impl() {
    struct LegacyObserver(Arc<Mutex<usize>>);
    impl Observer for LegacyObserver {
        fn on_event(&mut self, _event: &ObserverEvent) {
            *self.0.lock().unwrap() += 1;
        }
    }
    let count = Arc::new(Mutex::new(0));
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(LegacyObserver(Arc::clone(&count))))
        .build(always_success())
        .unwrap();
    tree.tick_once().unwrap();
    assert!(*count.lock().unwrap() >= 3);
}

#[derive(Clone)]
struct CallbackLog {
    events: Arc<Mutex<Vec<(NodeStateChange, EventMeta)>>>,
}

impl CallbackLog {
    fn new() -> Self {
        Self {
            events: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

#[test]
fn subscribe_status_change_filters_node_and_stops_on_cancel_or_drop() {
    let mut tree = TreeBuilder::new()
        .build(
            seq()
                .named("root")
                .child(always_success().named("a"))
                .child(always_failure().named("b")),
        )
        .unwrap();
    let a = tree.node_id("root/a").unwrap();
    let log = CallbackLog::new();
    let log_clone = log.clone();
    let sub = tree
        .subscribe_status_change(a, move |change, meta| {
            log_clone
                .events
                .lock()
                .unwrap()
                .push((change.clone(), *meta));
        })
        .unwrap();
    assert!(sub.is_active());

    tree.tick_once().unwrap();
    let recorded = log.events.lock().unwrap().clone();
    assert!(!recorded.is_empty());
    assert!(recorded.iter().all(|(change, _)| change.node == a));
    assert!(recorded[0].0.new == NodeState::Success);
    assert!(recorded[0].1.elapsed < Duration::from_secs(1));

    sub.cancel();
    assert!(!sub.is_active());
    log.events.lock().unwrap().clear();
    tree.tick_once().unwrap();
    assert!(log.events.lock().unwrap().is_empty());

    {
        let log2 = log.clone();
        let _sub = tree
            .subscribe_status_change(a, move |change, meta| {
                log2.events.lock().unwrap().push((change.clone(), *meta));
            })
            .unwrap();
        tree.tick_once().unwrap();
        assert!(!log.events.lock().unwrap().is_empty());
        log.events.lock().unwrap().clear();
    }
    tree.tick_once().unwrap();
    assert!(log.events.lock().unwrap().is_empty());

    let err = match tree.subscribe_status_change(NodeId::new(99), |_, _| {}) {
        Ok(_) => panic!("expected invalid node id error"),
        Err(err) => err,
    };
    assert!(err.to_string().contains("99"), "{err}");
}

#[test]
fn tick_monitor_callback_reports_status_and_duration() {
    let clock = ManualClock::new();
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .build(node(SlowNode {
            clock: clock.clone(),
            duration: Duration::from_millis(7),
        }))
        .unwrap();
    let root = tree.root_id();
    let infos = Arc::new(Mutex::new(Vec::new()));
    let infos_clone = Arc::clone(&infos);
    tree.set_tick_monitor_callback(root, move |info: &TickMonitorInfo| {
        infos_clone.lock().unwrap().push(*info);
    })
    .unwrap();

    tree.tick_once().unwrap();
    let recorded = infos.lock().unwrap().clone();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].node, root);
    assert_eq!(recorded[0].status, Status::Success);
    assert_eq!(recorded[0].duration, Duration::from_millis(7));
    assert_eq!(recorded[0].tick_seq, 1);
    assert!(recorded[0].timestamp > Instant::now() - Duration::from_secs(5));

    assert!(tree.clear_tick_monitor_callback(root).unwrap());
    assert!(!tree.clear_tick_monitor_callback(root).unwrap());
    tree.tick_once().unwrap();
    assert_eq!(infos.lock().unwrap().len(), 1);

    let err = match tree.set_tick_monitor_callback(NodeId::new(99), |_| {}) {
        Ok(()) => panic!("expected invalid node id error"),
        Err(err) => err,
    };
    assert!(err.to_string().contains("99"), "{err}");
}

struct OverrideHook;
impl Hook for OverrideHook {
    fn after_tick_override(
        &mut self,
        _ctx: &mut dyn NodeContext,
        status: Status,
    ) -> Result<Option<Status>, NodeError> {
        Ok(Some(match status {
            Status::Failure => Status::Success,
            other => other,
        }))
    }
}

#[test]
fn hook_can_override_post_tick_status() {
    let mut tree = TreeBuilder::new()
        .build(node(AlwaysFailure::new()).with_hook(Box::new(OverrideHook)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.state(tree.root_id()), NodeState::Success);
}

struct DurationHook {
    seen: Arc<Mutex<Vec<Duration>>>,
}
impl Hook for DurationHook {
    fn after_tick_with_duration(
        &mut self,
        _ctx: &mut dyn NodeContext,
        status: Status,
        duration: Duration,
    ) -> Result<Option<Status>, NodeError> {
        self.seen.lock().unwrap().push(duration);
        Ok(Some(status))
    }
}

#[test]
fn hook_after_tick_with_duration_receives_node_tick_duration() {
    let clock = ManualClock::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .build(
            node(SlowNode {
                clock: clock.clone(),
                duration: Duration::from_millis(7),
            })
            .with_hook(Box::new(DurationHook {
                seen: Arc::clone(&seen),
            })),
        )
        .unwrap();
    tree.tick_once().unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![Duration::from_millis(7)]);
}
