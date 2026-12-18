mod common;

use std::sync::{Arc, Mutex};

use common::StubContext;
use playact2::{Blackboard, Input, Key};

#[test]
fn key_subscription_ends_when_entry_is_unset_or_removed() {
    let mut bb = Blackboard::new();
    let seen = Arc::new(Mutex::new(Vec::<Option<u32>>::new()));
    let seen_cb = Arc::clone(&seen);
    let _sub = bb.subscribe_key(&Key::<u32>::new("x"), move |value| {
        seen_cb.lock().unwrap().push(value.copied())
    });
    bb.set(&Key::<u32>::new("x"), 1).unwrap();
    bb.unset("x");
    bb.set(&Key::<u32>::new("x"), 2).unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![Some(1), None]);

    let seen = Arc::new(Mutex::new(Vec::<Option<u32>>::new()));
    let seen_cb = Arc::clone(&seen);
    let _sub = bb.subscribe_key(&Key::<u32>::new("x"), move |value| {
        seen_cb.lock().unwrap().push(value.copied())
    });
    bb.set(&Key::<u32>::new("x"), 3).unwrap();
    bb.remove(&Key::<u32>::new("x")).unwrap();
    bb.set(&Key::<u32>::new("x"), 4).unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![Some(3), None]);
}

#[test]
fn clear_ends_key_subscriptions_and_global_listener_keeps_working() {
    let mut bb = Blackboard::new();
    let key_seen = Arc::new(Mutex::new(Vec::<Option<u32>>::new()));
    let key_seen_cb = Arc::clone(&key_seen);
    let _key_sub = bb.subscribe_key(&Key::<u32>::new("x"), move |value| {
        key_seen_cb.lock().unwrap().push(value.copied())
    });
    let global = Arc::new(Mutex::new(Vec::<(String, Option<u32>)>::new()));
    let global_cb = Arc::clone(&global);
    let _global_sub = bb.subscribe_entry(move |key, value| {
        global_cb.lock().unwrap().push((
            key.to_string(),
            value.and_then(|view| view.downcast_ref::<u32>().copied()),
        ));
    });

    bb.set(&Key::<u32>::new("x"), 1).unwrap();
    bb.clear();
    bb.set(&Key::<u32>::new("x"), 2).unwrap();

    assert_eq!(*key_seen.lock().unwrap(), vec![Some(1), None]);
    assert_eq!(
        *global.lock().unwrap(),
        vec![
            ("x".to_string(), Some(1)),
            ("x".to_string(), None),
            ("x".to_string(), Some(2)),
        ]
    );
}

#[test]
fn input_subscribe_is_bound_to_the_entry_lifetime() {
    let mut ctx = StubContext::new();
    let input = Input::<u32>::new(Key::new("target"));
    let seen = Arc::new(Mutex::new(Vec::<Option<u32>>::new()));
    let seen_cb = Arc::clone(&seen);
    let _sub = input.subscribe(&ctx, move |value| {
        seen_cb.lock().unwrap().push(value.copied())
    });
    ctx.blackboard.set(&Key::<u32>::new("target"), 7).unwrap();
    ctx.blackboard.unset("target");
    ctx.blackboard.set(&Key::<u32>::new("target"), 8).unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![Some(7), None]);
}
