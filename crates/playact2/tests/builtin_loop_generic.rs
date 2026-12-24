use std::sync::{Arc, Mutex};

use playact2::*;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Label(String);

impl PortValue for Label {
    fn from_port_str(text: &str) -> Result<Self, String> {
        if text.is_empty() {
            return Err("empty label".to_string());
        }
        Ok(Self(text.to_string()))
    }

    fn to_port_str(&self) -> Result<String, String> {
        Ok(self.0.clone())
    }
}

#[test]
fn generic_loop_node_manifest_has_expected_name_and_ports() {
    let manifest = LoopNode::<Label>::MANIFEST;
    assert_eq!(manifest.name, "LoopNode");
    assert_eq!(manifest.kind, NodeKind::Decorator);
    let names: Vec<&str> = manifest.ports.iter().map(|port| port.name).collect();
    assert_eq!(names, vec!["queue", "if_empty", "value"]);
    assert_eq!(
        manifest.port("queue").unwrap().direction,
        PortDirection::InOut
    );
    assert_eq!(
        manifest.port("if_empty").unwrap().direction,
        PortDirection::Input
    );
    assert_eq!(
        manifest.port("if_empty").unwrap().default_value,
        Some("SUCCESS")
    );
    assert_eq!(
        manifest.port("value").unwrap().direction,
        PortDirection::Output
    );
}

#[test]
fn generic_loop_node_iterates_custom_port_value_queue() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
        .register_ports_as::<LoopNode<Label>>("LoopLabel")
        .unwrap();

    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorder = Arc::clone(&seen);
    factory
        .register_simple_action("RecordLabel", move |ctx| {
            let value = ctx
                .blackboard()
                .get(&Key::<Label>::new("item"))?
                .ok_or_else(|| NodeError::new("missing item"))?;
            recorder.lock().unwrap().push(value);
            Ok(Status::Success)
        })
        .unwrap();

    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("LoopLabel")
            .with_port("queue", "red;green;blue")
            .with_port("value", "{item}")
            .with_child(NodeDef::new("RecordLabel")),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            Label("red".into()),
            Label("green".into()),
            Label("blue".into())
        ]
    );
    assert_eq!(
        tree.blackboard().get(&Key::<Label>::new("item")).unwrap(),
        Some(Label("blue".into()))
    );
}

#[test]
fn generic_loop_node_supports_default_registered_name_and_if_empty() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.register_ports::<LoopNode<Label>>().unwrap();

    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("LoopNode")
            .with_port("queue", "")
            .with_port("value", "{item}")
            .with_port("if_empty", "FAILURE")
            .with_child(NodeDef::new("AlwaysSuccess")),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}
