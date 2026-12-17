use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use playact2::*;
use playact2_monitor::*;
use serde_json::json;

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

struct RunningNode;

impl Node for RunningNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Running)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn unattached_monitor_updates_snapshot_and_broadcasts_hook_edits() {
    let monitor = Monitor::new();
    monitor.add_breakpoint("bp", BreakpointCondition::NodeBeforeTick { node: 0 });
    let mut control_rx = monitor.subscribe_control();
    let mut events_rx = monitor.subscribe();
    let host_ticks = Arc::new(AtomicUsize::new(0));
    let host_ticks_thread = Arc::clone(&host_ticks);
    let monitor_thread = monitor.clone();
    let handle = std::thread::spawn(move || {
        let mut tree = TreeBuilder::new()
            .build(node(RunningNode).named("root"))
            .unwrap();
        monitor_thread.set_tree_snapshot(tree.tree_snapshot());
        monitor_thread.set_blackboard_snapshot(tree.blackboard_snapshot());
        while monitor_thread.before_tick(&mut tree) {
            let _ = tree.tick_once();
            host_ticks_thread.fetch_add(1, Ordering::SeqCst);
        }
    });

    wait_until(|| {
        std::iter::from_fn(|| control_rx.try_recv().ok())
            .any(|n| matches!(n, ControlNotification::BreakpointHit(hit) if hit.id == "bp"))
    });
    assert_eq!(host_ticks.load(Ordering::SeqCst), 0);

    monitor.queue_blackboard_edit(Some("r1".into()), "count", json!(77), Some("u32".into()));
    wait_until(|| {
        std::iter::from_fn(|| control_rx.try_recv().ok()).any(|n| {
            matches!(n, ControlNotification::CommandResult(result) if result.request_id.as_deref() == Some("r1") && result.ok)
        })
    });

    let snapshot = monitor.blackboard_snapshot();
    let count = snapshot
        .entries
        .iter()
        .find(|entry| entry.key == "count")
        .expect("edited key visible in monitor snapshot");
    assert_eq!(count.value.value, Some(json!(77)));
    let saw_event = std::iter::from_fn(|| events_rx.try_recv().ok()).any(|event| {
        matches!(
            event,
            ObserverEvent::BlackboardChanged(change)
                if change.key == "count" && matches!(change.kind, BlackboardChangeKind::Written(_))
        )
    });
    assert!(saw_event, "expected broadcast blackboard change event");

    monitor.resume();
    wait_until(|| host_ticks.load(Ordering::SeqCst) >= 1);
    monitor.request_shutdown();
    handle.join().unwrap();
}
