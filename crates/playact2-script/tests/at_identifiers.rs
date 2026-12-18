use playact2::{Blackboard, Key, NodeState, TreeBuilder, node};
use playact2_script::{Script, ScriptConditionNode, ScriptNode};

#[test]
fn at_prefixed_identifiers_resolve_to_plain_blackboard_keys() {
    assert!(Script::parse("@answer = 40 + 2; @answer").is_ok());
    assert!(Script::parse("@bad").is_ok());
    assert!(Script::parse("@ + 1").is_err());
}

#[test]
fn at_prefixed_assignments_read_and_write_blackboard_entries() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("value"), 3).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            playact2::seq()
                .child(node(
                    ScriptNode::new("let value_sqr = @value * @value").unwrap(),
                ))
                .child(node(ScriptNode::new("@value = @value + 1").unwrap())),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<i64>::new("value_sqr"))
            .unwrap(),
        Some(9)
    );
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("value")).unwrap(),
        Some(4)
    );
}

#[test]
fn at_prefix_is_ignored_inside_strings_and_comments() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("value"), 2).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(
            ScriptNode::new(
                r#"// @value comment
let text = "@value"; let doubled = @value * 2; /* @value */"#,
            )
            .unwrap(),
        ))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("text")).unwrap(),
        Some("@value".to_string())
    );
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("doubled")).unwrap(),
        Some(4)
    );
}

#[test]
fn at_prefix_works_in_script_conditions() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("count"), 5).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(ScriptConditionNode::new("@count > 3").unwrap()))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}
