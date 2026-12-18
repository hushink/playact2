use std::sync::{Arc, Mutex};

use playact2::*;
use playact2_config::{
    BlackboardJsonCodec, export_blackboard_json, export_tree_json, import_blackboard_json,
    import_tree_json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Point {
    x: i32,
    y: i32,
}

#[test]
fn builtin_blackboard_values_roundtrip_through_json() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<u32>::new("count"), 42).unwrap();
    bb.set(&Key::<i64>::new("signed"), -7).unwrap();
    bb.set(&Key::<f64>::new("ratio"), 2.5).unwrap();
    bb.set(&Key::<bool>::new("flag"), true).unwrap();
    bb.set(&Key::<String>::new("name"), "task".to_string())
        .unwrap();
    bb.set(&Key::<Vec<i32>>::new("items"), vec![1, 2, 3])
        .unwrap();

    let json = export_blackboard_json(&bb).unwrap();
    assert_eq!(json["count"], json!({"__type": "u32", "value": 42}));
    assert_eq!(json["name"], json!({"__type": "String", "value": "task"}));

    let mut restored = Blackboard::new();
    import_blackboard_json(&json, &mut restored).unwrap();
    assert_eq!(restored.get(&Key::<u32>::new("count")).unwrap(), Some(42));
    assert_eq!(restored.get(&Key::<i64>::new("signed")).unwrap(), Some(-7));
    assert_eq!(restored.get(&Key::<f64>::new("ratio")).unwrap(), Some(2.5));
    assert_eq!(restored.get(&Key::<bool>::new("flag")).unwrap(), Some(true));
    assert_eq!(
        restored.get(&Key::<String>::new("name")).unwrap(),
        Some("task".to_string())
    );
    assert_eq!(
        restored.get(&Key::<Vec<i32>>::new("items")).unwrap(),
        Some(vec![1, 2, 3])
    );
}

#[test]
fn custom_types_can_be_registered_with_vectors() {
    let codec = BlackboardJsonCodec::new().with_type::<Point>("Point");
    let mut bb = Blackboard::new();
    bb.set(&Key::<Point>::new("goal"), Point { x: 1, y: 2 })
        .unwrap();
    bb.set(&Key::<Vec<Point>>::new("path"), vec![Point { x: 3, y: 4 }])
        .unwrap();

    let json = codec.to_json(&bb).unwrap();
    assert_eq!(
        json["goal"],
        json!({"__type": "Point", "value": {"x": 1, "y": 2}})
    );
    assert_eq!(json["path"]["__type"], json!("Vec<Point>"));

    let mut restored = Blackboard::new();
    codec.from_json(&json, &mut restored).unwrap();
    assert_eq!(
        restored.get(&Key::<Point>::new("goal")).unwrap(),
        Some(Point { x: 1, y: 2 })
    );
    assert_eq!(
        restored.get(&Key::<Vec<Point>>::new("path")).unwrap(),
        Some(vec![Point { x: 3, y: 4 }])
    );
}

#[test]
fn export_reports_unsupported_types_and_import_is_atomic_on_mismatch() {
    #[derive(Clone)]
    struct Unregistered;
    let mut bb = Blackboard::new();
    bb.set(&Key::<Unregistered>::new("x"), Unregistered)
        .unwrap();
    let err = export_blackboard_json(&bb).unwrap_err();
    assert!(err.to_string().contains("x"), "{err}");

    let mut restored = Blackboard::new();
    restored.set(&Key::<u32>::new("count"), 1).unwrap();
    let json = json!({
        "fresh": {"__type": "u32", "value": 5},
        "count": {"__type": "String", "value": "oops"}
    });
    assert!(import_blackboard_json(&json, &mut restored).is_err());
    assert_eq!(restored.get(&Key::<u32>::new("fresh")).unwrap(), None);
    assert_eq!(restored.get(&Key::<u32>::new("count")).unwrap(), Some(1));
}

#[test]
fn import_rejects_bad_shapes_and_updates_sequence_and_subscribers() {
    let mut bb = Blackboard::new();
    let seen = Arc::new(Mutex::new(Vec::<Option<u32>>::new()));
    let seen_cb = Arc::clone(&seen);
    let _sub = bb.subscribe_key(&Key::<u32>::new("count"), move |value| {
        seen_cb.lock().unwrap().push(value.copied());
    });

    for bad in [
        json!([]),
        json!({"count": 42}),
        json!({"count": {"value": 42}}),
        json!({"count": {"__type": "u32"}}),
        json!({"count": {"__type": "Nope", "value": 1}}),
        json!({"count": {"__type": "u32", "value": "not a number"}}),
    ] {
        assert!(import_blackboard_json(&bad, &mut bb).is_err(), "{bad}");
    }
    assert!(bb.is_empty());

    let before = bb.sequence_id("count");
    let json = json!({"count": {"__type": "u32", "value": 9}});
    import_blackboard_json(&json, &mut bb).unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![Some(9)]);
    let stamped = bb.get_stamped(&Key::<u32>::new("count")).unwrap().unwrap();
    assert_eq!(stamped.value, 9);
    assert!(stamped.sequence_id >= before.unwrap_or(0));
}

#[test]
fn tree_json_roundtrips_blackboard_and_checks_tree_name() {
    let mut tree = TreeBuilder::new()
        .build(always_success().named("MainTree"))
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<u32>::new("count"), 7)
        .unwrap();
    let json = export_tree_json(&tree).unwrap();
    assert_eq!(
        json,
        json!({"MainTree": {"count": {"__type": "u32", "value": 7}}})
    );

    let mut restored = TreeBuilder::new()
        .build(always_success().named("MainTree"))
        .unwrap();
    import_tree_json(&json, &mut restored).unwrap();
    assert_eq!(
        restored
            .blackboard()
            .get(&Key::<u32>::new("count"))
            .unwrap(),
        Some(7)
    );

    let mut other = TreeBuilder::new()
        .build(always_success().named("OtherTree"))
        .unwrap();
    assert!(import_tree_json(&json, &mut other).is_err());
    assert!(import_tree_json(&json!({"MainTree": {}, "Extra": {}}), &mut restored).is_err());
    assert!(import_tree_json(&json!("nope"), &mut restored).is_err());
}
