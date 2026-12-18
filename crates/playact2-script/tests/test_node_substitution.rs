use std::sync::Arc;
use std::time::Duration;

use playact2::*;
use playact2_script::*;

fn base_factory() -> Factory {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
}

#[test]
fn json_rules_substitute_test_nodes_and_node_types() {
    let mut factory = base_factory();
    let json = r#"{
      "TestNodeConfigs": {
        "SuccessMock": {
          "return_status": "SUCCESS",
          "post_script": "let observed = 42"
        },
        "FailureMock": {
          "return_status": "FAILURE",
          "failure_script": "let branch = \"failure\""
        },
        "ScriptMock": {
          "return_status_script": "if flag != 0 { FAILURE } else { SUCCESS }",
          "failure_script": "let branch = \"failure\""
        },
        "AsyncMock": {
          "return_status": "SUCCESS",
          "async_delay": 5
        }
      },
      "SubstitutionRules": {
        "mock_ok": "SuccessMock",
        "mock_fail": "FailureMock",
        "mock_script": "ScriptMock",
        "mock_async": "AsyncMock",
        "replaced_type": "AlwaysSuccess"
      }
    }"#;
    factory.load_test_node_substitutions(json).unwrap();

    let fallback = TreeDefinition::new(
        "Main",
        NodeDef::new("Fallback")
            .with_child(NodeDef::new("AlwaysSuccess").with_instance_name("mock_fail"))
            .with_child(NodeDef::new("AlwaysFailure").with_instance_name("mock_ok")),
    );
    let mut tree = factory.instantiate_tree(&fallback).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("observed")).unwrap(),
        Some(42)
    );
    assert_eq!(
        tree.blackboard()
            .get(&Key::<String>::new("branch"))
            .unwrap()
            .as_deref(),
        Some("failure")
    );

    let scripted = TreeDefinition::new(
        "Scripted",
        NodeDef::new("AlwaysSuccess").with_instance_name("mock_script"),
    );
    let mut tree = factory.instantiate_tree(&scripted).unwrap();
    tree.blackboard_mut()
        .set(&Key::<bool>::new("flag"), true)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<String>::new("branch"))
            .unwrap()
            .as_deref(),
        Some("failure")
    );

    let async_tree = TreeDefinition::new(
        "Async",
        NodeDef::new("AlwaysSuccess").with_instance_name("mock_async"),
    );
    let mut tree = factory.instantiate_tree(&async_tree).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let replaced = TreeDefinition::new(
        "Replaced",
        NodeDef::new("AlwaysFailure").with_instance_name("replaced_type"),
    );
    let mut tree = factory.instantiate_tree(&replaced).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn json_without_test_node_configs_supports_string_substitution() {
    let mut factory = base_factory();
    factory
        .load_test_node_substitutions(r#"{"SubstitutionRules":{"AlwaysFailure":"AlwaysSuccess"}}"#)
        .unwrap();
    let def = TreeDefinition::new("Main", NodeDef::new("AlwaysFailure"));
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn json_validation_rejects_invalid_documents() {
    let cases: Vec<(String, &str)> = vec![
        ("{}".into(), "SubstitutionRules"),
        (
            r#"{"TestNodeConfigs":{"Broken":{"post_script":"let x = 1"}},"SubstitutionRules":{"a":"Broken"}}"#.into(),
            "return_status",
        ),
        (
            r#"{"TestNodeConfigs":{"Bad":{"return_status":"WAIT"}},"SubstitutionRules":{"a":"Bad"}}"#.into(),
            "return_status",
        ),
        (
            r#"{"TestNodeConfigs":{"Delayed":{"return_status":"SUCCESS","async_delay":2.5}},"SubstitutionRules":{"a":"Delayed"}}"#.into(),
            "async_delay",
        ),
        (
            r#"{"TestNodeConfigs":{"Delayed":{"return_status":"SUCCESS","async_delay":1e300}},"SubstitutionRules":{"a":"Delayed"}}"#.into(),
            "async_delay",
        ),
        (
            r#"{"TestNodeConfigs":{"Delayed":{"return_status":"SUCCESS","async_delay":5000000000}},"SubstitutionRules":{"a":"Delayed"}}"#.into(),
            "async_delay",
        ),
        (
            r#"{"TestNodeConfigs":{"BadScript":{"return_status":"SUCCESS","post_script":"let x ="}},"SubstitutionRules":{"a":"BadScript"}}"#.into(),
            "BadScript",
        ),
        (
            r#"{"SubstitutionRules":{"a":123}}"#.into(),
            "target",
        ),
    ];
    for (json, needle) in cases {
        let mut factory = base_factory();
        let err = factory
            .load_test_node_substitutions(&json)
            .expect_err(&format!("expected error for {json}"))
            .to_string();
        assert!(err.contains(needle), "{err:?} missing {needle:?}");
    }

    let nested = format!(
        "{{\"TestNodeConfigs\":{}{},\"SubstitutionRules\":{{}}}}",
        "[".repeat(300),
        "]".repeat(300)
    );
    let mut factory = base_factory();
    assert!(factory.load_test_node_substitutions(&nested).is_err());
}

#[test]
fn subtree_substitution_uses_shared_enums_and_blackboard_status_names() {
    let mut factory = base_factory();
    let mut enums = ScriptEnums::new();
    enums.insert("EXPECTED_VALUE", 42);
    let enums = Arc::new(enums);
    let json = r#"{
      "TestNodeConfigs": {
        "EnumMock": {
          "return_status": "SUCCESS",
          "post_script": "let observed = EXPECTED_VALUE"
        },
        "StatusMock": {
          "return_status": "SUCCESS",
          "post_script": "let observed2 = SUCCESS"
        }
      },
      "SubstitutionRules": {
        "call": "EnumMock",
        "status_node": "StatusMock"
      }
    }"#;
    factory
        .load_test_node_substitutions_with_enums(json, Arc::clone(&enums))
        .unwrap();
    factory
        .register_tree_definition(TreeDefinition::new("Sub", NodeDef::new("AlwaysSuccess")))
        .unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::subtree_ref("Sub").with_instance_name("call"),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.node_count(), 1);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("observed")).unwrap(),
        Some(42)
    );

    let status_tree = TreeDefinition::new(
        "Status",
        NodeDef::new("AlwaysSuccess").with_instance_name("status_node"),
    );
    let mut tree = factory.instantiate_tree(&status_tree).unwrap();
    tree.blackboard_mut()
        .set(&Key::<i64>::new("SUCCESS"), 99)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<i64>::new("observed2"))
            .unwrap(),
        Some(99)
    );
}
