use std::sync::{Arc, Mutex};

use playact2::{Blackboard, Key};

#[test]
fn subscribe_key_filters_by_name_and_downcasts_values() {
    let mut bb = Blackboard::new();
    let log = Arc::new(Mutex::new(Vec::<Option<u32>>::new()));
    let log_for_cb = Arc::clone(&log);
    let count = Key::<u32>::new("count");
    let _sub = bb.subscribe_key(&count, move |value| {
        log_for_cb.lock().unwrap().push(value.copied());
    });

    bb.set(&Key::<u32>::new("other"), 1).unwrap();
    bb.set(&count, 7).unwrap();
    bb.set(&count, 8).unwrap();
    bb.copy_entry("count", "copy").unwrap();
    assert_eq!(bb.remove(&count).unwrap(), Some(8));
    assert!(!bb.unset("count"));
    assert!(bb.unset("copy"));

    assert_eq!(*log.lock().unwrap(), vec![Some(7), Some(8), None]);
}

#[test]
fn subscribe_key_with_mismatched_type_receives_none() {
    let mut bb = Blackboard::new();
    let log = Arc::new(Mutex::new(Vec::<bool>::new()));
    let log_for_cb = Arc::clone(&log);
    let wrong = Key::<String>::new("count");
    let _sub = bb.subscribe_key(&wrong, move |value| {
        log_for_cb.lock().unwrap().push(value.is_some());
    });
    bb.set(&Key::<u32>::new("count"), 5).unwrap();
    assert_eq!(*log.lock().unwrap(), vec![false]);

    drop(_sub);
    bb.set(&Key::<u32>::new("count"), 6).unwrap();
    assert_eq!(*log.lock().unwrap(), vec![false]);
}
