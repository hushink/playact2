use std::sync::{Arc, Mutex};

use playact2::*;

#[derive(Clone, Default)]
struct MetadataRecorder {
    seen: Arc<Mutex<Vec<TreeMetadataSnapshot>>>,
}

impl Observer for MetadataRecorder {
    fn on_event(&mut self, _event: &ObserverEvent) {}

    fn on_tree_structure(&mut self, metadata: &TreeMetadataSnapshot) {
        self.seen.lock().unwrap().push(metadata.clone());
    }
}

#[test]
fn tree_builder_emits_structure_metadata_to_observers() {
    let recorder = MetadataRecorder::default();
    let handle = recorder.clone();
    let tree = TreeBuilder::new()
        .named("Main")
        .with_observer(Box::new(recorder))
        .build(
            seq()
                .named("root")
                .child(sleep(50).named("wait"))
                .child(action_fn("do", |_| Ok(Status::Success))),
        )
        .unwrap();

    let seen = handle.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let metadata = &seen[0];
    assert_eq!(metadata.tree_id.as_deref(), Some("Main"));
    assert_eq!(metadata.root, tree.root_id());
    assert_eq!(metadata, &tree.tree_metadata_snapshot());

    let snapshot = tree.tree_snapshot();
    assert_eq!(metadata.nodes.len(), snapshot.nodes.len());
    let root = &metadata.nodes[0];
    assert_eq!(root.id, metadata.root);
    assert_eq!(root.name, "root");
    assert_eq!(root.full_path, "root");
    assert_eq!(root.kind, NodeKind::Control);
    assert_eq!(root.registration_name.as_deref(), Some("Sequence"));
    assert_eq!(root.children.len(), 2);

    let wait = metadata
        .nodes
        .iter()
        .find(|node| node.name == "wait")
        .unwrap();
    assert_eq!(wait.kind, NodeKind::Action);
    assert_eq!(wait.registration_name.as_deref(), Some("Sleep"));
    assert_eq!(
        wait.ports,
        vec![PortValueDef {
            port: "msec".into(),
            value: "50".into()
        }]
    );
    assert_eq!(wait.children, Vec::<NodeId>::new());

    let action = metadata
        .nodes
        .iter()
        .find(|node| node.name == "do")
        .unwrap();
    assert_eq!(action.kind, NodeKind::Action);
    assert_eq!(action.registration_name, None);
}

#[test]
fn factory_instantiation_publishes_tree_id_and_ports_in_metadata() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence")
            .with_instance_name("root")
            .with_child(
                NodeDef::new("Sleep")
                    .with_instance_name("wait")
                    .with_port("msec", "50"),
            ),
    );

    let recorder = MetadataRecorder::default();
    let handle = recorder.clone();
    let _tree = factory
        .instantiate_tree_with(&def, |builder| builder.with_observer(Box::new(recorder)))
        .unwrap();

    let seen = handle.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let metadata = &seen[0];
    assert_eq!(metadata.tree_id.as_deref(), Some("Main"));
    let wait = metadata
        .nodes
        .iter()
        .find(|node| node.name == "wait")
        .unwrap();
    assert_eq!(wait.registration_name.as_deref(), Some("Sleep"));
    assert_eq!(
        wait.ports,
        vec![PortValueDef {
            port: "msec".into(),
            value: "50".into()
        }]
    );
}

#[test]
fn runtime_add_and_broadcast_publish_structure_metadata() {
    let mut tree = TreeBuilder::new()
        .named("Main")
        .build(seq().named("root").child(always_success().named("ok")))
        .unwrap();
    let recorder = MetadataRecorder::default();
    let handle = recorder.clone();

    tree.add_observer(Box::new(recorder));
    assert_eq!(handle.seen.lock().unwrap().len(), 1);
    tree.broadcast_tree_snapshot();
    let seen = handle.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].nodes.len(), 2);
    assert_eq!(seen[1].tree_id.as_deref(), Some("Main"));
    assert_eq!(
        seen[1].nodes[0].registration_name.as_deref(),
        Some("Sequence")
    );
}
