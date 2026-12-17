use playact2::{Blackboard, BlackboardError, Key};

#[derive(Debug, Clone, PartialEq)]
struct Point {
    x: i32,
    y: i32,
}

#[test]
fn sequence_id_changes_on_each_successful_set_and_not_on_type_mismatch() {
    let mut bb = Blackboard::new();
    assert_eq!(bb.sequence_id("missing"), None);

    bb.set(&Key::<i32>::new("a"), 1).unwrap();
    let first = bb.sequence_id("a").unwrap();
    assert!(first > 0);

    bb.set(&Key::<i32>::new("a"), 1).unwrap();
    let second = bb.sequence_id("a").unwrap();
    assert!(second > first);

    assert!(bb.set(&Key::<String>::new("a"), "oops".into()).is_err());
    assert_eq!(bb.sequence_id("a"), Some(second));
    assert_eq!(bb.get(&Key::<i32>::new("a")).unwrap(), Some(1));
}

#[test]
fn copy_entry_preserves_custom_type_and_value() {
    let mut bb = Blackboard::new();
    let point = Point { x: 2, y: 7 };
    bb.set(&Key::<Point>::new("src"), point.clone()).unwrap();

    assert_eq!(bb.copy_entry("src", "dst").unwrap(), true);
    assert_eq!(bb.get(&Key::<Point>::new("dst")).unwrap(), Some(point));
    assert!(bb.sequence_id("dst").unwrap() > 0);

    let before = bb.sequence_id("dst").unwrap();
    assert_eq!(bb.copy_entry("src", "dst").unwrap(), true);
    assert!(bb.sequence_id("dst").unwrap() > before);
}

#[test]
fn copy_entry_reports_missing_source_and_type_mismatch_without_overwriting() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<Point>::new("point"), Point { x: 1, y: 2 })
        .unwrap();
    bb.set(&Key::<i32>::new("count"), 5).unwrap();

    assert_eq!(bb.copy_entry("missing", "target").unwrap(), false);
    assert!(!bb.contains("target"));

    let err = bb.copy_entry("count", "point").unwrap_err();
    let BlackboardError::TypeMismatch { key, .. } = err;
    assert_eq!(key, "point");
    assert_eq!(
        bb.get(&Key::<Point>::new("point")).unwrap(),
        Some(Point { x: 1, y: 2 })
    );
    assert_eq!(bb.get(&Key::<i32>::new("count")).unwrap(), Some(5));
}

#[test]
fn copy_entry_to_itself_refreshes_sequence_id() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<String>::new("text"), "hello".into()).unwrap();
    let before = bb.sequence_id("text").unwrap();

    assert_eq!(bb.copy_entry("text", "text").unwrap(), true);
    assert!(bb.sequence_id("text").unwrap() > before);
    assert_eq!(
        bb.get(&Key::<String>::new("text")).unwrap(),
        Some("hello".into())
    );
}

#[test]
fn unset_removes_any_typed_entry_and_reports_presence() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<Point>::new("point"), Point { x: 3, y: 4 })
        .unwrap();
    bb.set(&Key::<String>::new("text"), "value".into()).unwrap();

    assert!(bb.unset("point"));
    assert!(!bb.contains("point"));
    assert_eq!(bb.sequence_id("point"), None);
    assert_eq!(bb.get(&Key::<Point>::new("point")).unwrap(), None);

    assert!(!bb.unset("point"));
    assert!(bb.unset("text"));
    assert!(bb.is_empty());
}
