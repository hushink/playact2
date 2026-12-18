use std::time::{Duration, Instant};

use playact2::*;

#[test]
fn tree_sleep_times_out_without_signal() {
    let tree = TreeBuilder::new().build(always_success()).unwrap();
    let start = Instant::now();
    assert!(!tree.sleep(Duration::from_millis(10)));
    assert!(start.elapsed() >= Duration::from_millis(10));
}

#[test]
fn wake_up_signal_interrupts_tree_sleep() {
    let tree = TreeBuilder::new().build(always_success()).unwrap();
    let signal = tree.wake_up_signal();
    let handle = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(10));
        signal.emit();
    });
    let start = Instant::now();
    assert!(tree.sleep(Duration::from_secs(2)));
    assert!(start.elapsed() < Duration::from_secs(2));
    handle.join().unwrap();
}

#[test]
fn pre_emitted_wake_up_signal_is_consumed_by_sleep() {
    let tree = TreeBuilder::new().build(always_success()).unwrap();
    tree.emit_wake_up_signal();
    assert!(tree.sleep(Duration::ZERO));
    assert!(!tree.sleep(Duration::from_millis(5)));
}

struct WakeOnTick;

impl Node for WakeOnTick {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        ctx.emit_wake_up_signal();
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
fn node_emitted_wake_up_signal_wakes_tree_sleep() {
    let mut tree = TreeBuilder::new().build(node(WakeOnTick)).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(tree.sleep(Duration::ZERO));
}
