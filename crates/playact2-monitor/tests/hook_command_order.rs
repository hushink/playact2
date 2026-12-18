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

fn drain_control(
    rx: &mut tokio::sync::broadcast::Receiver<ControlNotification>,
) -> Vec<ControlNotification> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

struct CountingNode {
    out: Output<u32>,
    counter: u32,
}

impl Node for CountingNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.counter += 1;
        self.out.set(ctx, self.counter)?;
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
fn queued_blackboard_edit_applies_behind_pending_halt_while_paused_at_hook() {
    let monitor = Monitor::new();
    monitor.add_breakpoint("bp", BreakpointCondition::NodeBeforeTick { node: 0 });
    let mut control_rx = monitor.subscribe_control();
    let host_ticks = Arc::new(AtomicUsize::new(0));
    let host_ticks_thread = Arc::clone(&host_ticks);
    let monitor_thread = monitor.clone();
    let handle = std::thread::spawn(move || {
        let mut tree = TreeBuilder::new()
            .with_observer(Box::new(monitor_thread.observer()))
            .build(
                node(CountingNode {
                    out: Output::new(Key::new("count")),
                    counter: 0,
                })
                .named("counter"),
            )
            .unwrap();
        monitor_thread.set_tree_snapshot(tree.tree_snapshot());
        while monitor_thread.before_tick(&mut tree) {
            let _ = tree.tick_once();
            host_ticks_thread.fetch_add(1, Ordering::SeqCst);
        }
    });

    wait_until(|| {
        drain_control(&mut control_rx)
            .iter()
            .any(|n| matches!(n, ControlNotification::BreakpointHit(hit) if hit.id == "bp"))
    });
    assert!(monitor.control_state().paused);
    assert_eq!(host_ticks.load(Ordering::SeqCst), 0);

    // Halt cannot be applied immediately inside the hook, but online blackboard edits queued after it must still apply immediately.
    monitor.queue_halt(Some("h1".into()), None);
    monitor.queue_blackboard_edit(Some("r1".into()), "edited", json!(55), Some("u32".into()));
    wait_until(|| {
        drain_control(&mut control_rx).iter().any(|n| {
            matches!(n, ControlNotification::CommandResult(result) if result.request_id.as_deref() == Some("r1") && result.ok)
        })
    });
    let snapshot = monitor.blackboard_snapshot();
    let edited = snapshot
        .entries
        .iter()
        .find(|entry| entry.key == "edited")
        .expect("edited key visible while paused behind halting command");
    assert_eq!(edited.value.value, Some(json!(55)));
    assert_eq!(host_ticks.load(Ordering::SeqCst), 0);

    monitor.resume();
    wait_until(|| host_ticks.load(Ordering::SeqCst) >= 1);
    wait_until(|| {
        drain_control(&mut control_rx).iter().any(|n| {
            matches!(n, ControlNotification::CommandResult(result) if result.request_id.as_deref() == Some("h1") && result.ok)
        })
    });
    monitor.request_shutdown();
    handle.join().unwrap();
}
