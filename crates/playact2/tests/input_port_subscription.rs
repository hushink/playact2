mod common;

use std::sync::{Arc, Mutex};
use std::time::Instant;

use common::StubContext;
use playact2::{Blackboard, BlackboardError, InOut, Input, Key};

#[test]
fn input_subscribe_receives_writes_and_removals() {
    let mut ctx = StubContext::new();
    let input = Input::<u32>::new(Key::new("target"));
    let seen = Arc::new(Mutex::new(Vec::<Option<u32>>::new()));
    let seen_cb = Arc::clone(&seen);
    let sub = input.subscribe(&ctx, move |value| {
        seen_cb.lock().unwrap().push(value.copied())
    });

    ctx.blackboard.set(&Key::<u32>::new("other"), 1).unwrap();
    ctx.blackboard.set(&Key::<u32>::new("target"), 7).unwrap();
    ctx.blackboard.set(&Key::<u32>::new("target"), 8).unwrap();
    ctx.blackboard.unset("target");
    assert_eq!(*seen.lock().unwrap(), vec![Some(7), Some(8), None]);

    drop(sub);
    ctx.blackboard.set(&Key::<u32>::new("target"), 9).unwrap();
    assert_eq!(seen.lock().unwrap().len(), 3);
}

#[test]
fn inout_subscribe_receives_writes_and_respects_halt_lifecycle_from_node() {
    let mut ctx = StubContext::new();
    let port = InOut::<u32>::new(Key::new("counter"));
    let seen = Arc::new(Mutex::new(Vec::<Option<u32>>::new()));
    let seen_cb = Arc::clone(&seen);
    let _sub = port.subscribe(&ctx, move |value| {
        seen_cb.lock().unwrap().push(value.copied())
    });
    port.set(&mut ctx, 3).unwrap();
    ctx.blackboard.remove(&Key::<u32>::new("counter")).unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![Some(3), None]);
}

#[test]
fn input_subscribe_with_wrong_key_type_receives_none() {
    let mut ctx = StubContext::new();
    let input = Input::<String>::new(Key::new("value"));
    let seen = Arc::new(Mutex::new(Vec::<bool>::new()));
    let seen_cb = Arc::clone(&seen);
    let _sub = input.subscribe(&ctx, move |value| {
        seen_cb.lock().unwrap().push(value.is_some())
    });
    ctx.blackboard.set(&Key::<u32>::new("value"), 5).unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![false]);
}

#[test]
fn get_stamped_reports_sequence_and_time_and_updates_on_writes() {
    let mut bb = Blackboard::new();
    let key = Key::<u32>::new("x");
    assert!(bb.get_stamped(&key).unwrap().is_none());

    let before = Instant::now();
    bb.set(&key, 1).unwrap();
    let after = Instant::now();
    let first = bb.get_stamped(&key).unwrap().unwrap();
    assert_eq!(first.value, 1);
    assert_eq!(first.sequence_id, bb.sequence_id("x").unwrap());
    assert!(first.timestamp >= before && first.timestamp <= after);

    bb.set(&key, 2).unwrap();
    let second = bb.get_stamped(&key).unwrap().unwrap();
    assert_eq!(second.value, 2);
    assert!(second.sequence_id > first.sequence_id);
    assert!(second.timestamp >= first.timestamp);

    // Failed writes leave the entry and its stamp untouched.
    assert!(matches!(
        bb.set(&Key::<String>::new("x"), "oops".to_string()),
        Err(BlackboardError::TypeMismatch { .. })
    ));
    let after_failure = bb.get_stamped(&key).unwrap().unwrap();
    assert_eq!(after_failure.sequence_id, second.sequence_id);
    assert_eq!(after_failure.timestamp, second.timestamp);

    assert!(bb.copy_entry("x", "y").unwrap());
    let copied = bb.get_stamped(&Key::<u32>::new("y")).unwrap().unwrap();
    assert_eq!(copied.value, 2);
    assert!(copied.sequence_id > second.sequence_id);

    assert!(matches!(
        bb.get_stamped(&Key::<String>::new("x")),
        Err(BlackboardError::TypeMismatch { .. })
    ));

    bb.remove(&key).unwrap();
    assert!(bb.get_stamped(&key).unwrap().is_none());
}
