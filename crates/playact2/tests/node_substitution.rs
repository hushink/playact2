use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use playact2::*;

fn new_factory() -> Factory {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
}

fn substituting_success(
    count: Arc<AtomicUsize>,
) -> impl Fn(&NodeDef, &str) -> Result<Box<dyn Node>, Error> + Send + Sync + 'static {
    move |_def, _path| {
        count.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(AlwaysSuccess::new()) as Box<dyn Node>)
    }
}

#[test]
fn substitutes_by_instance_name_registration_name_and_wildcard_path() {
    let mut factory = new_factory();
    let count = Arc::new(AtomicUsize::new(0));
    factory.add_node_substitution("leaf", substituting_success(Arc::clone(&count)));
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence")
            .with_child(NodeDef::new("AlwaysFailure").with_instance_name("leaf")),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(tree.node_id("Sequence/leaf").is_some());

    let mut factory = new_factory();
    factory.add_node_substitution(
        "AlwaysFailure",
        substituting_success(Arc::new(AtomicUsize::new(0))),
    );
    let def = TreeDefinition::new("Main", NodeDef::new("AlwaysFailure"));
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut factory = new_factory();
    let count = Arc::new(AtomicUsize::new(0));
    factory.add_node_substitution("Sequence/a*", substituting_success(Arc::clone(&count)));
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence")
            .with_child(NodeDef::new("AlwaysFailure").with_instance_name("alpha"))
            .with_child(NodeDef::new("AlwaysSuccess").with_instance_name("beta")),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn node_type_substitution_filters_target_ports() {
    let mut factory = new_factory();
    factory.add_node_type_substitution("leaf", "AlwaysSuccess");
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("AlwaysFailure")
            .with_instance_name("leaf")
            .with_port("extra", "ignored"),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut factory = new_factory();
    factory.add_node_type_substitution("leaf", "MissingNode");
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("AlwaysFailure").with_instance_name("leaf"),
    );
    let err = match factory.instantiate_tree(&def) {
        Ok(_) => panic!("expected missing substituted node error"),
        Err(err) => err.to_string(),
    };
    assert!(err.contains("MissingNode"), "{err}");
}

struct FakeDecorator;

impl Node for FakeDecorator {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

#[test]
fn incompatible_substitution_kind_is_rejected() {
    let mut factory = new_factory();
    factory.add_node_substitution("leaf", |_def, _path| {
        Ok(Box::new(FakeDecorator) as Box<dyn Node>)
    });
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("AlwaysSuccess").with_instance_name("leaf"),
    );
    let err = match factory.instantiate_tree(&def) {
        Ok(_) => panic!("expected incompatible substitution error"),
        Err(err) => err.to_string(),
    };
    assert!(err.contains("not allowed"), "{err}");
    assert!(err.contains("Decorator"), "{err}");
}

#[test]
fn subtree_ref_substitution_replaces_wrapper_with_leaf() {
    let mut factory = new_factory();
    factory
        .register_tree_definition(TreeDefinition::new(
            "Sub",
            NodeDef::new("Sequence").with_child(NodeDef::new("AlwaysSuccess")),
        ))
        .unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    factory.add_node_substitution("call", substituting_success(Arc::clone(&count)));
    let def = TreeDefinition::new(
        "Main",
        NodeDef::subtree_ref("Sub").with_instance_name("call"),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_eq!(tree.node_count(), 1);
    assert!(tree.node_id("call").is_some());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    factory.clear_node_substitutions();
    let original = factory.instantiate_tree(&def).unwrap();
    assert_eq!(
        original.node_count(),
        3,
        "clear restores normal subtree expansion"
    );
}
