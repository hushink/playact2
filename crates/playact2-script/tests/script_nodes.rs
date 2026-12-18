use playact2::{
    Blackboard, Error, Factory, FromPortValues, Key, NodeKind, NodeManifest, NodeState,
    PortValueDef, TreeBuilder, node,
};
use playact2_script::{ScriptConditionNode, ScriptNode};

#[test]
fn script_node_executes_and_mutates_blackboard() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("count"), 4).unwrap();

    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(ScriptNode::new("let x = 3; x += count").unwrap()))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("x")).unwrap(),
        Some(7)
    );
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("count")).unwrap(),
        Some(4)
    );
}

#[test]
fn script_node_reports_eval_errors_as_node_errors() {
    let mut tree = TreeBuilder::new()
        .build(node(ScriptNode::new("missing + 1").unwrap()))
        .unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(matches!(err, Error::Node(_)), "got {err:?}");
    assert!(err.to_string().contains("script error"));
}

#[test]
fn script_condition_returns_success_or_failure_from_truthiness() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("count"), 5).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(ScriptConditionNode::new("count > 3").unwrap()))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    tree.blackboard_mut()
        .set(&Key::<i64>::new("count"), 1)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

#[test]
fn script_condition_reports_eval_errors_as_node_errors() {
    let mut tree = TreeBuilder::new()
        .build(node(ScriptConditionNode::new("missing == 0").unwrap()))
        .unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(matches!(err, Error::Node(_)), "got {err:?}");
}

#[test]
fn script_nodes_expose_manifests_and_build_from_code_port() {
    assert_eq!(ScriptNode::MANIFEST.name, "Script");
    assert_eq!(ScriptNode::MANIFEST.kind, NodeKind::Action);
    let port = ScriptNode::MANIFEST.port("code").expect("code port");
    assert!(port.required);

    assert_eq!(ScriptConditionNode::MANIFEST.name, "ScriptCondition");
    assert_eq!(ScriptConditionNode::MANIFEST.kind, NodeKind::Condition);
    assert!(ScriptConditionNode::MANIFEST.port("code").is_some());

    let _ = ScriptNode::from_port_values(&[PortValueDef {
        port: "code".into(),
        value: "let x = 1".into(),
    }])
    .unwrap();
    let empty = ScriptNode::from_port_values(&[]);
    assert!(empty.is_err());

    let mut factory = Factory::new();
    factory.register_ports::<ScriptNode>().unwrap();
    factory.register_ports::<ScriptConditionNode>().unwrap();
    assert!(factory.contains("Script"));
    assert!(factory.contains("ScriptCondition"));
    assert!(factory.manifest("Script").unwrap().port("code").is_some());

    let built = factory
        .build_with_ports(
            "Script",
            &[PortValueDef {
                port: "code".into(),
                value: "let answer = 42".into(),
            }],
        )
        .unwrap();
    assert_eq!(built.kind(), NodeKind::Action);
    assert!(
        factory
            .build_with_ports(
                "Script",
                &[PortValueDef {
                    port: "code".into(),
                    value: "let x =".into(),
                }],
            )
            .is_err()
    );
    assert!(
        factory
            .build_with_ports(
                "ScriptCondition",
                &[PortValueDef {
                    port: "code".into(),
                    value: "true".into(),
                }],
            )
            .is_ok()
    );
}
