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
fn node_before_tick_breakpoint_pauses_before_node_and_steps() {
    let monitor = Monitor::new();
    let node_ticks = Arc::new(AtomicUsize::new(0));
    monitor.add_breakpoint("bp", BreakpointCondition::NodeBeforeTick { node: 0 });
    let mut rx = monitor.subscribe_control();
    let monitor_thread = monitor.clone();
    let node_ticks_thread = Arc::clone(&node_ticks);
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
        let mut host_ticks = 0usize;
        while monitor_thread.before_tick(&mut tree) {
            let _ = tree.tick_once();
            host_ticks += 1;
        }
        host_ticks
    });

    wait_until(|| {
        drain_control(&mut rx)
            .iter()
            .any(|n| matches!(n, ControlNotification::BreakpointHit(hit) if hit.id == "bp" && hit.node == 0))
    });
    assert!(monitor.control_state().paused);
    assert_eq!(node_ticks.load(Ordering::SeqCst), 0);

    // Stepping past a node breakpoint: the node executes once, then pauses at the next tick boundary.
    monitor.step();
    wait_until(|| node_ticks.load(Ordering::SeqCst) == 1);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(node_ticks.load(Ordering::SeqCst), 1);
    assert!(monitor.control_state().paused);

    // Remove the breakpoint and resume: subsequent ticks no longer pause.
    assert!(monitor.remove_breakpoint("bp"));
    monitor.resume();
    wait_until(|| node_ticks.load(Ordering::SeqCst) >= 3);
    assert!(!monitor.control_state().paused);

    monitor.request_shutdown();
    let host_ticks = handle.join().unwrap();
    assert!(host_ticks >= 3, "host_ticks={host_ticks}");
}

#[test]
fn node_before_tick_breakpoint_added_while_running_pauses() {
    let monitor = Monitor::new();
    let node_ticks = Arc::new(AtomicUsize::new(0));
    let mut rx = monitor.subscribe_control();
    let monitor_thread = monitor.clone();
    let node_ticks_thread = Arc::clone(&node_ticks);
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
            std::thread::sleep(Duration::from_millis(1));
        }
    });

    wait_until(|| node_ticks.load(Ordering::SeqCst) >= 1);
    monitor.add_breakpoint("late", BreakpointCondition::NodeBeforeTick { node: 0 });
    wait_until(|| {
        drain_control(&mut rx)
            .iter()
            .any(|n| matches!(n, ControlNotification::BreakpointHit(hit) if hit.id == "late"))
    });
    assert!(monitor.control_state().paused);
    let paused_at = node_ticks.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(
        node_ticks.load(Ordering::SeqCst),
        paused_at,
        "node ticked while paused at node_before_tick breakpoint"
    );

    monitor.remove_breakpoint("late");
    monitor.resume();
    wait_until(|| node_ticks.load(Ordering::SeqCst) >= paused_at + 2);

    monitor.request_shutdown();
    handle.join().unwrap();
}

#[test]
fn node_before_tick_breakpoint_for_missing_node_does_not_pause() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(node(AlwaysSuccess::new()).named("leaf"))
        .unwrap();
    monitor.add_breakpoint("miss", BreakpointCondition::NodeBeforeTick { node: 99 });
    assert!(monitor.before_tick(&mut tree));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(!monitor.control_state().paused);
}

#[test]
fn node_before_tick_breakpoint_wire_format_and_schema() {
    let condition = BreakpointCondition::NodeBeforeTick { node: 4 };
    let value = serde_json::to_value(&condition).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"kind": "node_before_tick", "node": 4})
    );
    let back: BreakpointCondition = serde_json::from_value(value).unwrap();
    assert_eq!(back, condition);
    let schema = protocol_schema().to_string();
    assert!(schema.contains("node_before_tick"), "{schema}");
}
