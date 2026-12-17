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
