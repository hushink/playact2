use std::collections::HashSet;

use playact2::{Blackboard, BlackboardError, Error, Key};

#[derive(Debug, Clone, PartialEq)]
struct Pose {
    x: f64,
    y: f64,
}

#[test]
fn missing_key_returns_none() {
    let bb = Blackboard::new();
    assert_eq!(bb.get(&Key::<u32>::new("count")).unwrap(), None);
    assert!(!bb.contains("count"));
    assert!(bb.is_empty());
    assert_eq!(bb.len(), 0);
}

#[test]
fn set_and_get_arbitrary_rust_types() {
    let mut bb = Blackboard::new();
    let count = Key::<u32>::new("count");
    let pose = Key::<Pose>::new("pose");
    let name = Key::<String>::new("name");

    bb.set(&count, 7).unwrap();
    bb.set(&pose, Pose { x: 1.5, y: -2.0 }).unwrap();
    bb.set(&name, "robot".to_string()).unwrap();

    assert_eq!(bb.get(&count).unwrap(), Some(7));
    assert_eq!(bb.get(&pose).unwrap(), Some(Pose { x: 1.5, y: -2.0 }));
    assert_eq!(bb.get(&name).unwrap().as_deref(), Some("robot"));
    assert!(bb.contains("count"));
    assert_eq!(bb.len(), 3);
}

#[test]
fn set_type_mismatch_errors_and_keeps_old_value() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<u32>::new("value"), 1).unwrap();

    let err = bb.set(&Key::<f64>::new("value"), 1.0).unwrap_err();
    match &err {
        BlackboardError::TypeMismatch {
            key,
            expected,
            actual,
        } => {
            assert_eq!(key, "value");
            assert!(expected.contains("f64"), "unexpected expected: {expected}");
            assert!(actual.contains("u32"), "unexpected actual: {actual}");
        }
    }
    assert_eq!(bb.get(&Key::<u32>::new("value")).unwrap(), Some(1));
}

#[test]
fn get_type_mismatch_returns_error() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<u32>::new("value"), 1).unwrap();

    let err = bb.get(&Key::<String>::new("value")).unwrap_err();
    assert!(matches!(err, BlackboardError::TypeMismatch { .. }));

    let wrapped: Error = err.into();
    assert!(matches!(wrapped, Error::Blackboard(_)));
}

#[test]
fn remove_checks_type_and_deletes() {
    let mut bb = Blackboard::new();
    let value = Key::<u32>::new("value");
    bb.set(&value, 42).unwrap();

    assert!(bb.remove(&Key::<f64>::new("value")).is_err());
    assert_eq!(bb.get(&value).unwrap(), Some(42));

    assert_eq!(bb.remove(&value).unwrap(), Some(42));
    assert_eq!(bb.get(&value).unwrap(), None);
    assert!(bb.is_empty());
    assert_eq!(bb.remove(&value).unwrap(), None);
}

#[test]
fn snapshot_is_sorted_and_values_are_readable() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<u32>::new("zeta"), 1).unwrap();
    bb.set(&Key::<String>::new("alpha"), "a".to_string())
        .unwrap();
    bb.set(&Key::<f64>::new("mid"), 2.5).unwrap();

    let snap = bb.snapshot();
    let keys: Vec<&str> = snap.entries.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, vec!["alpha", "mid", "zeta"]);
    assert_eq!(snap.get("mid").unwrap().downcast_ref::<f64>(), Some(&2.5));
    assert!(snap.get("alpha").unwrap().is::<String>());
    assert!(snap.get("alpha").unwrap().downcast_ref::<u32>().is_none());
    assert!(snap.get("missing").is_none());
}

#[test]
fn key_equality_and_hash_are_by_name() {
    let a = Key::<u32>::new("count");
    let b = Key::<u32>::new(String::from("count"));
    assert_eq!(a, b);
    assert_eq!(a.name(), "count");

    let mut set = HashSet::new();
    set.insert(a);
    assert!(set.contains(&b));
}

#[test]
fn blackboard_entries_can_be_read_through_view() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<bool>::new("flag"), true).unwrap();
    let view = bb.get_view("flag").expect("entry view");
    assert_eq!(view.downcast_ref::<bool>(), Some(&true));
    assert!(view.type_name().contains("bool"));
    assert!(bb.get_view("nope").is_none());
}
