mod common;

use common::{RecordingObserver, ScriptNode};
use playact2::{
    Blackboard, BlackboardChangeKind, Factory, FromPortValues, Key, NodeKind, NodeState,
    ObserverEvent, PortValueDef, SetBlackboard, SkipUnlessUpdated, Status, TreeBuilder,
    UnsetBlackboard, WaitValueUpdate, WasEntryUpdated, node, seq,
};

fn port(name: &str, value: &str) -> PortValueDef {
    PortValueDef {
        port: name.into(),
        value: value.into(),
    }
}

fn ports(pairs: &[(&str, &str)]) -> Vec<PortValueDef> {
    pairs
        .iter()
        .map(|(name, value)| port(name, value))
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
struct Point {
    x: i32,
    y: i32,
}

#[test]
fn blackboard_nodes_are_registered_with_manifests() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();

    let expected = [
        ("SetBlackboard", NodeKind::Action, "value", "output_key"),
        ("UnsetBlackboard", NodeKind::Action, "key", ""),
        ("WasEntryUpdated", NodeKind::Action, "entry", ""),
        ("SkipUnlessUpdated", NodeKind::Decorator, "entry", ""),
        ("WaitValueUpdate", NodeKind::Decorator, "entry", ""),
    ];
    for (name, kind, first_port, second_port) in expected {
        assert!(factory.contains(name), "missing builtin {name}");
        let manifest = factory.manifest(name).unwrap();
        assert_eq!(manifest.kind, kind, "{name}");
        assert!(manifest.port(first_port).is_some(), "{name} {first_port}");
        if !second_port.is_empty() {
            assert!(manifest.port(second_port).is_some(), "{name} {second_port}");
        }
    }

    assert!(
        factory
            .build_with_ports(
                "SetBlackboard",
                &[port("value", "42"), port("output_key", "value")],
            )
            .is_ok()
    );
    assert!(
        factory
            .build_with_ports("SetBlackboard", &[port("value", "42")])
            .is_err()
    );
    assert!(
        factory
            .build_with_ports("UnsetBlackboard", &[port("key", "tmp")])
            .is_ok()
    );
    assert!(
        factory
            .build_with_ports("WasEntryUpdated", &[port("entry", "A")])
            .is_ok()
    );
    assert!(
        factory
            .build_with_ports("SkipUnlessUpdated", &[port("entry", "A")])
            .is_ok()
    );
    assert!(
        factory
            .build_with_ports("WaitValueUpdate", &[port("entry", "A")])
            .is_ok()
    );
}

#[test]
fn set_blackboard_copies_pointer_value_with_custom_type() {
    let mut bb = Blackboard::new();
    let point = Point { x: 2, y: 7 };
    bb.set(&Key::<Point>::new("first_point"), point.clone())
        .unwrap();

    let node_instance = SetBlackboard::from_port_values(&ports(&[
        ("value", "{first_point}"),
        ("output_key", "other_point"),
    ]))
    .unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(node_instance))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<Point>::new("other_point"))
            .unwrap(),
        Some(point)
    );
}

#[test]
fn set_blackboard_pointer_errors_on_missing_source_and_type_mismatch() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("count"), 5).unwrap();
    bb.set(&Key::<String>::new("dest"), "keep".into()).unwrap();

    let missing =
        SetBlackboard::from_port_values(&ports(&[("value", "{nope}"), ("output_key", "dest")]))
            .unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb.clone())
        .build(node(missing))
        .unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("nope"), "{err}");
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("dest")).unwrap(),
        Some("keep".into())
    );

    let mismatch =
        SetBlackboard::from_port_values(&ports(&[("value", "{count}"), ("output_key", "dest")]))
            .unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(mismatch))
        .unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("dest"), "{err}");
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("dest")).unwrap(),
        Some("keep".into())
    );
}

#[test]
fn set_blackboard_literal_creates_string_when_target_missing() {
    let entry =
        SetBlackboard::from_port_values(&ports(&[("value", "hello"), ("output_key", "msg")]))
            .unwrap();
    let mut tree = TreeBuilder::new().build(node(entry)).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("msg")).unwrap(),
        Some("hello".into())
    );
}

#[test]
fn set_blackboard_literal_converts_to_existing_target_types() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("count"), 1).unwrap();
    bb.set(&Key::<f64>::new("ratio"), 0.0).unwrap();
    bb.set(&Key::<bool>::new("flag"), false).unwrap();
    bb.set(&Key::<String>::new("label"), "old".into()).unwrap();

    let root = seq()
        .child(node(
            SetBlackboard::from_port_values(&ports(&[("value", "42"), ("output_key", "count")]))
                .unwrap(),
        ))
        .child(node(
            SetBlackboard::from_port_values(&ports(&[("value", "2.5"), ("output_key", "ratio")]))
                .unwrap(),
        ))
        .child(node(
            SetBlackboard::from_port_values(&ports(&[("value", "true"), ("output_key", "flag")]))
                .unwrap(),
        ))
        .child(node(
            SetBlackboard::from_port_values(&ports(&[
                ("value", "updated"),
                ("output_key", "label"),
            ]))
            .unwrap(),
        ));
    let mut tree = TreeBuilder::new().with_blackboard(bb).build(root).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("count")).unwrap(),
        Some(42)
    );
    assert_eq!(
        tree.blackboard().get(&Key::<f64>::new("ratio")).unwrap(),
        Some(2.5)
    );
    assert_eq!(
        tree.blackboard().get(&Key::<bool>::new("flag")).unwrap(),
        Some(true)
    );
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("label")).unwrap(),
        Some("updated".into())
    );
}

#[test]
fn set_blackboard_literal_errors_on_unparsable_or_unsupported_target_types() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("count"), 1).unwrap();
    bb.set(&Key::<Point>::new("point"), Point { x: 1, y: 2 })
        .unwrap();

    let bad_int =
        SetBlackboard::from_port_values(&ports(&[("value", "abc"), ("output_key", "count")]))
            .unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb.clone())
        .build(node(bad_int))
        .unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("abc"), "{err}");
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("count")).unwrap(),
        Some(1)
    );

    let custom =
        SetBlackboard::from_port_values(&ports(&[("value", "1;2"), ("output_key", "point")]))
            .unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(custom))
        .unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("point"), "{err}");
    assert_eq!(
        tree.blackboard().get(&Key::<Point>::new("point")).unwrap(),
        Some(Point { x: 1, y: 2 })
    );
}

#[test]
fn set_blackboard_resolves_output_key_from_pointer_and_notifies_observer() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<String>::new("target_var"), "computed".into())
        .unwrap();
    let (observer, events) = RecordingObserver::new();

    let entry =
        SetBlackboard::from_port_values(&ports(&[("value", "7"), ("output_key", "{target_var}")]))
            .unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .with_observer(Box::new(observer))
        .build(node(entry))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<String>::new("computed"))
            .unwrap(),
        Some("7".into())
    );

    let events = events.borrow();
    assert!(events.iter().any(|event| matches!(
        event,
        ObserverEvent::BlackboardChanged(change)
            if change.key == "computed" && matches!(change.kind, BlackboardChangeKind::Written(_))
    )));
}

#[test]
fn unset_blackboard_removes_literal_and_pointer_keys_and_notifies() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("tmp"), 5).unwrap();
    bb.set(&Key::<String>::new("key_var"), "target".into())
        .unwrap();
    bb.set(&Key::<i32>::new("target"), 9).unwrap();
    let (observer, events) = RecordingObserver::new();

    let root = seq()
        .child(node(
            UnsetBlackboard::from_port_values(&ports(&[("key", "tmp")])).unwrap(),
        ))
        .child(node(
            UnsetBlackboard::from_port_values(&ports(&[("key", "{key_var}")])).unwrap(),
        ))
        .child(node(
            UnsetBlackboard::from_port_values(&ports(&[("key", "never_there")])).unwrap(),
        ));
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .with_observer(Box::new(observer))
        .build(root)
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(!tree.blackboard().contains("tmp"));
    assert!(!tree.blackboard().contains("target"));
    assert_eq!(
        tree.blackboard()
            .get(&Key::<String>::new("key_var"))
            .unwrap(),
        Some("target".into())
    );

    let events = events.borrow();
    let removed_keys: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            ObserverEvent::BlackboardChanged(change)
                if matches!(change.kind, BlackboardChangeKind::Removed) =>
            {
                Some(change.key.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(removed_keys, ["tmp", "target"]);
}

#[test]
fn was_entry_updated_detects_first_update_and_later_changes() {
    let bb = Blackboard::new();
    let node_instance = WasEntryUpdated::from_port_values(&ports(&[("entry", "A")])).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(node_instance))
        .unwrap();

    // Entry missing -> Failure.
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    tree.blackboard_mut().set(&Key::<i32>::new("A"), 1).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    tree.blackboard_mut().set(&Key::<i32>::new("A"), 1).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    assert!(tree.blackboard_mut().unset("A"));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    tree.blackboard_mut().set(&Key::<i32>::new("A"), 1).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    // Pointer form entry="{A}" refers to entry A.
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("A"), 1).unwrap();
    let pointer_node = WasEntryUpdated::from_port_values(&ports(&[("entry", "{A}")])).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(pointer_node))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn skip_unless_updated_skips_when_not_updated_and_ticks_child_when_updated() {
    let bb = Blackboard::new();
    let decorator = SkipUnlessUpdated::from_port_values(&ports(&[("entry", "A")])).unwrap();
    let (child, child_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(decorator).child(node(child)))
        .unwrap();

    // Entry missing -> Skipped; the child is not ticked.
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(child_handle.ticks(), 0);

    tree.blackboard_mut().set(&Key::<i32>::new("A"), 1).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child_handle.ticks(), 1);

    // Not updated again -> Skipped.
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(child_handle.ticks(), 1);

    tree.blackboard_mut().set(&Key::<i32>::new("A"), 2).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child_handle.ticks(), 2);
}

#[test]
fn skip_unless_updated_continues_running_child_without_rechecking_entry() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("A"), 1).unwrap();
    let decorator = SkipUnlessUpdated::from_port_values(&ports(&[("entry", "A")])).unwrap();
    let (child, child_handle) =
        ScriptNode::leaf(&[Status::Running, Status::Success, Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(decorator).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child_handle.ticks(), 1);

    // Updating the entry while the child is running does not interrupt continuation; the update is consumed at the next re-check.
    tree.blackboard_mut().set(&Key::<i32>::new("A"), 2).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child_handle.ticks(), 2);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child_handle.ticks(), 3);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(child_handle.ticks(), 3);
}

#[test]
fn skip_unless_updated_halt_resets_continuation_state() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("A"), 1).unwrap();
    let decorator = SkipUnlessUpdated::from_port_values(&ports(&[("entry", "A")])).unwrap();
    let (child, child_handle) =
        ScriptNode::leaf(&[Status::Running, Status::Success, Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(decorator).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child_handle.ticks(), 1);
    tree.halt().unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(child_handle.ticks(), 1);
}

#[test]
fn wait_value_update_waits_until_entry_changes_then_ticks_child() {
    let bb = Blackboard::new();
    let decorator = WaitValueUpdate::from_port_values(&ports(&[("entry", "A")])).unwrap();
    let (child, child_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(decorator).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child_handle.ticks(), 0);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child_handle.ticks(), 0);

    tree.blackboard_mut().set(&Key::<i32>::new("A"), 1).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child_handle.ticks(), 1);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child_handle.ticks(), 1);

    tree.blackboard_mut().set(&Key::<i32>::new("A"), 2).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child_handle.ticks(), 2);
}

#[test]
fn wait_value_update_continues_running_child_to_completion() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("A"), 1).unwrap();
    let decorator = WaitValueUpdate::from_port_values(&ports(&[("entry", "A")])).unwrap();
    let (child, child_handle) = ScriptNode::leaf(&[Status::Running, Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(decorator).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child_handle.ticks(), 2);
}
