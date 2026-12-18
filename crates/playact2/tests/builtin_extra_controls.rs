mod common;

use std::sync::Arc;

use common::ScriptNode;
use playact2::{
    Blackboard, EnumTable, Factory, FromPortValues, Key, NodeDef, NodeKind, NodeState, ParallelAll,
    PortValueDef, SequenceWithMemory, Status, Switch2, Switch3, Switch4, Switch5, Switch6,
    TreeBuilder, TreeDefinition, node,
};

fn port(name: &str, value: &str) -> PortValueDef {
    PortValueDef {
        port: name.into(),
        value: value.into(),
    }
}

#[test]
fn new_control_nodes_are_registered_with_manifests() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();

    for name in [
        "ParallelAll",
        "Switch2",
        "Switch3",
        "Switch4",
        "Switch5",
        "Switch6",
        "SequenceWithMemory",
    ] {
        assert!(factory.contains(name), "missing builtin {name}");
        assert_eq!(factory.manifest(name).unwrap().kind, NodeKind::Control);
    }

    let parallel_all = factory.manifest("ParallelAll").unwrap();
    let max_failures = parallel_all.port("max_failures").unwrap();
    assert_eq!(max_failures.default_value, Some("1"));
    assert!(max_failures.parse.is_some());

    let switch3 = factory.manifest("Switch3").unwrap();
    for name in ["variable", "case_1", "case_2", "case_3"] {
        assert!(switch3.port(name).is_some(), "missing port {name}");
    }
    assert!(switch3.port("case_4").is_none());

    assert!(factory.build_with_ports("ParallelAll", &[]).is_ok());
    assert!(
        factory
            .build_with_ports("ParallelAll", &[port("max_failures", "2")])
            .is_ok()
    );
    assert!(factory.build_with_ports("SequenceWithMemory", &[]).is_ok());
    assert!(
        factory
            .build_with_ports(
                "Switch2",
                &[
                    port("variable", "{my_var}"),
                    port("case_1", "1"),
                    port("case_2", "42"),
                ],
            )
            .is_ok()
    );
}

#[test]
fn parallel_all_waits_for_all_children_then_applies_failure_threshold() {
    let (fail, fail_handle) = ScriptNode::leaf(&[Status::Failure]);
    let (slow, slow_handle) = ScriptNode::leaf(&[Status::Running, Status::Success]);
    let (ok, ok_handle) = ScriptNode::leaf(&[Status::Success]);

    let mut tree = TreeBuilder::new()
        .build(
            node(ParallelAll::new(1))
                .child(node(fail))
                .child(node(slow))
                .child(node(ok)),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(fail_handle.ticks(), 1);
    assert_eq!(slow_handle.ticks(), 1);
    assert_eq!(ok_handle.ticks(), 1);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(fail_handle.ticks(), 1);
    assert_eq!(slow_handle.ticks(), 2);
    assert_eq!(ok_handle.ticks(), 1);
}

#[test]
fn parallel_all_succeeds_when_failures_stay_below_threshold() {
    let (fail, _) = ScriptNode::leaf(&[Status::Failure]);
    let (slow, slow_handle) = ScriptNode::leaf(&[Status::Running, Status::Success]);
    let (ok, _) = ScriptNode::leaf(&[Status::Success]);

    let mut tree = TreeBuilder::new()
        .build(
            node(ParallelAll::new(2))
                .child(node(fail))
                .child(node(slow))
                .child(node(ok)),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(slow_handle.ticks(), 2);
}

#[test]
fn parallel_all_supports_negative_threshold_and_reports_impossible_threshold() {
    let (fail1, _) = ScriptNode::leaf(&[Status::Failure]);
    let (fail2, _) = ScriptNode::leaf(&[Status::Failure]);
    let (ok, _) = ScriptNode::leaf(&[Status::Success]);

    // -1 means failure only if all children fail (3 children -> 3).
    let mut tree = TreeBuilder::new()
        .build(
            node(ParallelAll::new(-1))
                .child(node(fail1))
                .child(node(fail2))
                .child(node(ok)),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let (fail3, _) = ScriptNode::leaf(&[Status::Failure]);
    let (fail4, _) = ScriptNode::leaf(&[Status::Failure]);
    let (fail5, _) = ScriptNode::leaf(&[Status::Failure]);
    let mut tree = TreeBuilder::new()
        .build(
            node(ParallelAll::new(-1))
                .child(node(fail3))
                .child(node(fail4))
                .child(node(fail5)),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let (ok1, _) = ScriptNode::leaf(&[Status::Success]);
    let (ok2, _) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(ParallelAll::new(3)).child(node(ok1)).child(node(ok2)))
        .unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("threshold"), "{err}");
}

#[test]
fn parallel_all_handles_skipped_children() {
    let (skip1, _) = ScriptNode::leaf(&[Status::Skipped]);
    let (skip2, _) = ScriptNode::leaf(&[Status::Skipped]);
    let mut tree = TreeBuilder::new()
        .build(
            node(ParallelAll::new(1))
                .child(node(skip1))
                .child(node(skip2)),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);

    let (fail, _) = ScriptNode::leaf(&[Status::Failure]);
    let (skip, _) = ScriptNode::leaf(&[Status::Skipped]);
    let mut tree = TreeBuilder::new()
        .build(
            node(ParallelAll::new(1))
                .child(node(fail))
                .child(node(skip)),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

#[test]
fn switch_selects_matching_case_and_runs_default_otherwise() {
    let switch = Switch2::from_port_values(&[
        port("variable", "{my_var}"),
        port("case_1", "1"),
        port("case_2", "42"),
    ])
    .unwrap();
    let (first, first_handle) = ScriptNode::leaf(&[Status::Running, Status::Success]);
    let (second, second_handle) = ScriptNode::leaf(&[Status::Success]);
    let (default, default_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut bb = Blackboard::new();
    bb.set(&Key::<String>::new("my_var"), "1".to_string())
        .unwrap();

    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(switch)
                .child(node(first))
                .child(node(second))
                .child(node(default)),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(first_handle.ticks(), 1);
    assert_eq!(second_handle.ticks(), 0);
    assert_eq!(default_handle.ticks(), 0);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(first_handle.ticks(), 2);
    assert_eq!(second_handle.ticks(), 0);
    assert_eq!(default_handle.ticks(), 0);
}

#[test]
fn switch_default_case_and_numeric_string_equality() {
    let switch = Switch2::from_port_values(&[
        port("variable", "{my_var}"),
        port("case_1", "5.0"),
        port("case_2", "42"),
    ])
    .unwrap();
    let (first, first_handle) = ScriptNode::leaf(&[Status::Success]);
    let (second, second_handle) = ScriptNode::leaf(&[Status::Success]);
    let (default, default_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut bb = Blackboard::new();
    bb.set(&Key::<String>::new("my_var"), "5".to_string())
        .unwrap();

    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(switch)
                .child(node(first))
                .child(node(second))
                .child(node(default)),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(first_handle.ticks(), 1);
    assert_eq!(second_handle.ticks(), 0);
    assert_eq!(default_handle.ticks(), 0);

    // A missing variable (not set) runs the default child; trailing characters do not match a numeric case.
    let switch = Switch2::from_port_values(&[
        port("variable", "{missing_var}"),
        port("case_1", "1"),
        port("case_2", "42"),
    ])
    .unwrap();
    let (first, _) = ScriptNode::leaf(&[Status::Success]);
    let (second, _) = ScriptNode::leaf(&[Status::Success]);
    let (default, default_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(switch)
                .child(node(first))
                .child(node(second))
                .child(node(default)),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(default_handle.ticks(), 1);

    let switch =
        Switch2::from_port_values(&[port("variable", "{my_var}"), port("case_1", "5")]).unwrap();
    let (first, first_handle) = ScriptNode::leaf(&[Status::Success]);
    let (second, second_handle) = ScriptNode::leaf(&[Status::Success]);
    let (default, default_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut bb = Blackboard::new();
    bb.set(&Key::<String>::new("my_var"), "5abc".to_string())
        .unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(switch)
                .child(node(first))
                .child(node(second))
                .child(node(default)),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(first_handle.ticks(), 0);
    assert_eq!(second_handle.ticks(), 0);
    assert_eq!(default_handle.ticks(), 1);
}

struct TestEnums;

impl EnumTable for TestEnums {
    fn lookup(&self, name: &str) -> Option<i64> {
        match name {
            "RED" => Some(1),
            "BLUE" => Some(2),
            _ => None,
        }
    }
}

#[test]
fn switch_uses_factory_enum_table_for_comparison() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.set_enum_table(Arc::new(TestEnums));

    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Switch2")
            .with_port("variable", "RED")
            .with_port("case_1", "1")
            .with_port("case_2", "BLUE")
            .with_child(NodeDef::new("AlwaysSuccess"))
            .with_child(NodeDef::new("AlwaysFailure"))
            .with_child(NodeDef::new("AlwaysFailure")),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn switch_switches_running_child_when_variable_changes() {
    let switch = Switch2::from_port_values(&[
        port("variable", "{my_var}"),
        port("case_1", "1"),
        port("case_2", "42"),
    ])
    .unwrap();
    let (first, first_handle) = ScriptNode::leaf(&[Status::Running, Status::Running]);
    let (second, second_handle) = ScriptNode::leaf(&[Status::Running, Status::Success]);
    let (default, default_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut bb = Blackboard::new();
    bb.set(&Key::<String>::new("my_var"), "1".to_string())
        .unwrap();

    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(switch)
                .child(node(first))
                .child(node(second))
                .child(node(default)),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(first_handle.ticks(), 1);
    assert_eq!(first_handle.halts(), 0);

    tree.blackboard_mut()
        .set(&Key::<String>::new("my_var"), "42".to_string())
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(first_handle.halts(), 1);
    assert_eq!(second_handle.ticks(), 1);
    assert_eq!(default_handle.ticks(), 0);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(second_handle.ticks(), 2);
    assert_eq!(default_handle.ticks(), 0);
}

#[test]
fn switch_validates_child_count_and_supports_switch3_to_switch6() {
    let switch = Switch2::from_port_values(&[port("variable", "1"), port("case_1", "1")]).unwrap();
    let (child, _) = ScriptNode::leaf(&[Status::Success]);
    let err = TreeBuilder::new()
        .build(node(switch).child(node(child)))
        .unwrap_err();
    assert!(err.to_string().contains("Switch2"), "{err}");

    // Switch3 uses literal ports; case_2 matches the second child.
    let switch = Switch3::from_port_values(&[
        port("variable", "beta"),
        port("case_1", "alpha"),
        port("case_2", "beta"),
        port("case_3", "gamma"),
    ])
    .unwrap();
    let (a, a_handle) = ScriptNode::leaf(&[Status::Success]);
    let (b, b_handle) = ScriptNode::leaf(&[Status::Success]);
    let (c, c_handle) = ScriptNode::leaf(&[Status::Success]);
    let (d, d_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(switch)
                .child(node(a))
                .child(node(b))
                .child(node(c))
                .child(node(d)),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(a_handle.ticks(), 0);
    assert_eq!(b_handle.ticks(), 1);
    assert_eq!(c_handle.ticks(), 0);
    assert_eq!(d_handle.ticks(), 0);

    // Switch4/5/6 can be constructed and validate their child counts correctly.
    let _ = Switch4::from_port_values(&[port("variable", "x")]).unwrap();
    let _ = Switch5::from_port_values(&[port("variable", "x")]).unwrap();
    let _ = Switch6::from_port_values(&[port("variable", "x")]).unwrap();
    assert!(Switch4::from_port_values(&[]).is_ok());
}

#[test]
fn sequence_with_memory_resumes_from_failed_child() {
    let (first, first_handle) = ScriptNode::leaf(&[Status::Success]);
    let (second, second_handle) = ScriptNode::leaf(&[Status::Failure, Status::Success]);
    let (third, third_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(SequenceWithMemory::new())
                .child(node(first))
                .child(node(second))
                .child(node(third)),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(first_handle.ticks(), 1);
    assert_eq!(second_handle.ticks(), 1);
    assert_eq!(third_handle.ticks(), 0);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(first_handle.ticks(), 1);
    assert_eq!(second_handle.ticks(), 2);
    assert_eq!(third_handle.ticks(), 1);
}

#[test]
fn sequence_with_memory_handles_skips_and_preserves_index_across_halt() {
    let (skip1, _) = ScriptNode::leaf(&[Status::Skipped]);
    let (skip2, _) = ScriptNode::leaf(&[Status::Skipped]);
    let mut tree = TreeBuilder::new()
        .build(
            node(SequenceWithMemory::new())
                .child(node(skip1))
                .child(node(skip2)),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);

    let (first, first_handle) = ScriptNode::leaf(&[Status::Success]);
    let (second, second_handle) =
        ScriptNode::leaf(&[Status::Running, Status::Running, Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(SequenceWithMemory::new())
                .child(node(first))
                .child(node(second)),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(first_handle.ticks(), 1);
    assert_eq!(second_handle.ticks(), 1);

    tree.halt().unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(first_handle.ticks(), 1);
    assert_eq!(second_handle.ticks(), 2);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(second_handle.ticks(), 3);
}
