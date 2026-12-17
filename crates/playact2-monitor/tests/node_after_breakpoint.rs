use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use playact2::*;
use playact2_monitor::*;

fn wait_until(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if predicate() {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("condition not met before deadline");
}

fn drain_control(
    rx: &mut tokio::sync::broadcast::Receiver<ControlNotification>,
) -> Vec<ControlNotification> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

struct CountingNode {
    ticks: Arc<AtomicUsize>,
}

impl Node for CountingNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.ticks.fetch_add(1, Ordering::SeqCst);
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
fn node_after_tick_breakpoint_pauses_after_node_before_tick_completes() {
    let monitor = Monitor::new();
    let node_ticks = Arc::new(AtomicUsize::new(0));
    let host_ticks = Arc::new(AtomicUsize::new(0));
    monitor.add_breakpoint("bp", BreakpointCondition::NodeAfterTick { node: 0 });
    let mut rx = monitor.subscribe_control();

    let monitor_thread = monitor.clone();
    let node_ticks_thread = Arc::clone(&node_ticks);
    let host_ticks_thread = Arc::clone(&host_ticks);
    let handle = std::thread::spawn(move || {
        let mut tree = TreeBuilder::new()
            .with_observer(Box::new(monitor_thread.observer()))
            .build(
                node(CountingNode {
                    ticks: node_ticks_thread,
                })
                .named("leaf"),
            )
            .unwrap();
        monitor_thread.set_tree_snapshot(tree.tree_snapshot());
        while monitor_thread.before_tick(&mut tree) {
            let _ = tree.tick_once();
            host_ticks_thread.fetch_add(1, Ordering::SeqCst);
        }
    });

    wait_until(|| {
        drain_control(&mut rx)
            .iter()
            .any(|n| matches!(n, ControlNotification::BreakpointHit(hit) if hit.id == "bp" && hit.node == 0))
    });
    assert!(monitor.control_state().paused);
    assert_eq!(node_ticks.load(Ordering::SeqCst), 1);
    assert_eq!(host_ticks.load(Ordering::SeqCst), 0);

    monitor.step();
    wait_until(|| host_ticks.load(Ordering::SeqCst) == 1);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(node_ticks.load(Ordering::SeqCst), 1);
    assert_eq!(host_ticks.load(Ordering::SeqCst), 1);
    assert!(monitor.control_state().paused);

    assert!(monitor.remove_breakpoint("bp"));
    monitor.resume();
    wait_until(|| host_ticks.load(Ordering::SeqCst) >= 3);
    assert!(!monitor.control_state().paused);

    monitor.request_shutdown();
    handle.join().unwrap();
}

#[test]
fn node_after_tick_breakpoint_for_missing_node_does_not_pause() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(node(AlwaysSuccess::new()).named("leaf"))
        .unwrap();
    monitor.add_breakpoint("miss", BreakpointCondition::NodeAfterTick { node: 99 });
    assert!(monitor.before_tick(&mut tree));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(!monitor.control_state().paused);
}

#[test]
fn node_after_tick_breakpoint_wire_format_and_schema() {
    let condition = BreakpointCondition::NodeAfterTick { node: 5 };
    let value = serde_json::to_value(&condition).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"kind": "node_after_tick", "node": 5})
    );
    let back: BreakpointCondition = serde_json::from_value(value).unwrap();
    assert_eq!(back, condition);
    let schema = protocol_schema_v2().to_string();
    assert!(schema.contains("node_after_tick"), "{schema}");
}
