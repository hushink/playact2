use playact2::*;
use playact2_config::{
    export_blackboard_json_compat, export_tree_json_compat, import_blackboard_json_compat,
    import_tree_json_compat,
};
use serde_json::json;

#[test]
fn compat_export_uses_plain_upstream_json_values() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("int"), 42).unwrap();
    bb.set(&Key::<String>::new("name"), "task".to_string())
        .unwrap();
    bb.set(&Key::<f64>::new("real"), 2.5).unwrap();
    bb.set(&Key::<bool>::new("flag"), true).unwrap();
    bb.set(&Key::<i64>::new("big"), 5_000_000_000).unwrap();
    bb.set(&Key::<Vec<i32>>::new("items"), vec![1, 2, 3])
        .unwrap();
    bb.set(&Key::<Vec<String>>::new("words"), vec!["a".to_string()])
        .unwrap();
    bb.set(&Key::<Vec<f64>>::new("series"), vec![1.5]).unwrap();
    bb.set(&Key::<Vec<bool>>::new("flags"), vec![true, false])
        .unwrap();
    bb.set(&Key::<()>::new("nothing"), ()).unwrap();

    let json = export_blackboard_json_compat(&bb).unwrap();
    assert_eq!(
        json,
        json!({
            "int": 42,
            "name": "task",
            "real": 2.5,
            "flag": true,
            "big": 5_000_000_000i64,
            "items": [1, 2, 3],
            "words": ["a"],
            "series": [1.5],
            "flags": [true, false],
            "nothing": null,
        })
    );
    assert!(!json.to_string().contains("__type"));
}

#[test]
fn compat_import_decodes_upstream_shapes_into_fresh_blackboard() {
    let json = json!({
        "small": 100,
        "big_pos": 2147483648u64,
        "big_neg": -5_000_000_000i64,
        "real": 3.14,
        "flag": true,
        "name": "task",
        "ints": [1, 2.0, -3],
        "reals": [1.5, 2],
        "bools": [true, false],
        "texts": ["a", "b"],
        "nothing": null,
    });
    let mut bb = Blackboard::new();
    import_blackboard_json_compat(&json, &mut bb).unwrap();

    assert_eq!(bb.get(&Key::<i32>::new("small")).unwrap(), Some(100));
    assert_eq!(
        bb.get(&Key::<i64>::new("big_pos")).unwrap(),
        Some(2_147_483_648)
    );
    assert_eq!(
        bb.get(&Key::<i64>::new("big_neg")).unwrap(),
        Some(-5_000_000_000)
    );
    assert_eq!(bb.get(&Key::<f64>::new("real")).unwrap(), Some(3.14));
    assert_eq!(bb.get(&Key::<bool>::new("flag")).unwrap(), Some(true));
    assert_eq!(
        bb.get(&Key::<String>::new("name")).unwrap(),
        Some("task".to_string())
    );
    assert_eq!(
        bb.get(&Key::<Vec<i32>>::new("ints")).unwrap(),
        Some(vec![1, 2, -3])
    );
    assert_eq!(
        bb.get(&Key::<Vec<f64>>::new("reals")).unwrap(),
        Some(vec![1.5, 2.0])
    );
    assert_eq!(
        bb.get(&Key::<Vec<bool>>::new("bools")).unwrap(),
        Some(vec![true, false])
    );
    assert_eq!(
        bb.get(&Key::<Vec<String>>::new("texts")).unwrap(),
        Some(vec!["a".to_string(), "b".to_string()])
    );
    assert_eq!(bb.get(&Key::<()>::new("nothing")).unwrap(), Some(()));
}

#[test]
fn compat_import_coerces_into_existing_typed_entries() {
    let mut source = Blackboard::new();
    source.set(&Key::<u32>::new("count"), 42).unwrap();
    source.set(&Key::<i64>::new("signed"), -7).unwrap();
    source.set(&Key::<f32>::new("ratio"), 1.5).unwrap();
    source
        .set(&Key::<Vec<u32>>::new("items"), vec![1, 2])
        .unwrap();
    source
        .set(&Key::<String>::new("name"), "task".to_string())
        .unwrap();
    source.set(&Key::<bool>::new("flag"), true).unwrap();
    source.set(&Key::<()>::new("unit"), ()).unwrap();
    let json = export_blackboard_json_compat(&source).unwrap();

    let mut restored = Blackboard::new();
    restored.set(&Key::<u32>::new("count"), 0).unwrap();
    restored.set(&Key::<i64>::new("signed"), 0).unwrap();
    restored.set(&Key::<f32>::new("ratio"), 0.0).unwrap();
    restored
        .set(&Key::<Vec<u32>>::new("items"), Vec::new())
        .unwrap();
    restored
        .set(&Key::<String>::new("name"), String::new())
        .unwrap();
    restored.set(&Key::<bool>::new("flag"), false).unwrap();
    restored.set(&Key::<()>::new("unit"), ()).unwrap();

    import_blackboard_json_compat(&json, &mut restored).unwrap();
    assert_eq!(restored.get(&Key::<u32>::new("count")).unwrap(), Some(42));
    assert_eq!(restored.get(&Key::<i64>::new("signed")).unwrap(), Some(-7));
    assert_eq!(restored.get(&Key::<f32>::new("ratio")).unwrap(), Some(1.5));
    assert_eq!(
        restored.get(&Key::<Vec<u32>>::new("items")).unwrap(),
        Some(vec![1, 2])
    );
    assert_eq!(
        restored.get(&Key::<String>::new("name")).unwrap(),
        Some("task".to_string())
    );
    assert_eq!(restored.get(&Key::<bool>::new("flag")).unwrap(), Some(true));
    assert_eq!(restored.get(&Key::<()>::new("unit")).unwrap(), Some(()));
}

#[test]
fn compat_import_is_atomic_and_rejects_invalid_shapes() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<u32>::new("count"), 1).unwrap();
    let bad = json!({
        "fresh": 7,
        "count": "oops"
    });
    assert!(import_blackboard_json_compat(&bad, &mut bb).is_err());
    assert_eq!(bb.get(&Key::<u32>::new("count")).unwrap(), Some(1));
    assert!(bb.get(&Key::<i32>::new("fresh")).unwrap().is_none());

    for bad in [
        json!({"v": []}),
        json!({"v": [1, 2.5]}),
        json!({"v": [1, 5_000_000_000u64]}),
        json!({"v": [{"__type": "Point", "x": 1}]}),
        json!({"point": {"__type": "Point", "x": 1}}),
        json!({"point": {"x": 1}}),
        json!([]),
    ] {
        let mut bb = Blackboard::new();
        assert!(
            import_blackboard_json_compat(&bad, &mut bb).is_err(),
            "should reject: {bad}"
        );
        assert!(bb.is_empty());
    }
}

#[test]
fn compat_export_reports_unsupported_types() {
    #[derive(Clone)]
    struct Custom;
    let mut bb = Blackboard::new();
    bb.set(&Key::<Custom>::new("custom"), Custom).unwrap();
    let err = export_blackboard_json_compat(&bb).unwrap_err();
    assert!(err.to_string().contains("custom"), "{err}");
}

#[test]
fn compat_tree_json_is_keyed_by_tree_id() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let def = TreeDefinition::new("MainTree", NodeDef::new("AlwaysSuccess"));
    let mut tree = factory.instantiate_tree(&def).unwrap();
    tree.blackboard_mut()
        .set(&Key::<i32>::new("count"), 7)
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<String>::new("name"), "x".to_string())
        .unwrap();

    let json = export_tree_json_compat(&tree).unwrap();
    assert_eq!(json, json!({"MainTree": {"count": 7, "name": "x"}}));

    let mut restored = factory.instantiate_tree(&def).unwrap();
    import_tree_json_compat(&json, &mut restored).unwrap();
    assert_eq!(
        restored
            .blackboard()
            .get(&Key::<i32>::new("count"))
            .unwrap(),
        Some(7)
    );
    assert_eq!(
        restored
            .blackboard()
            .get(&Key::<String>::new("name"))
            .unwrap(),
        Some("x".to_string())
    );

    assert!(import_tree_json_compat(&json!({"Other": {}}), &mut restored).is_err());
    assert!(import_tree_json_compat(&json!({"MainTree": {}, "Extra": {}}), &mut restored).is_err());
    assert!(import_tree_json_compat(&json!("nope"), &mut restored).is_err());
}
