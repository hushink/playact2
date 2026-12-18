use playact2::*;

fn chain_definitions(depth: usize) -> Vec<TreeDefinition> {
    let mut defs = Vec::with_capacity(depth);
    defs.push(TreeDefinition::new("T0", NodeDef::new("AlwaysSuccess")));
    for index in 1..depth {
        defs.push(TreeDefinition::new(
            format!("T{index}"),
            NodeDef::subtree_ref(format!("T{}", index - 1)),
        ));
    }
    defs
}

#[test]
fn runtime_subtree_chain_counts_each_subtree_as_two_levels() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    for def in chain_definitions(100) {
        factory.register_tree_definition(def).unwrap();
    }
    let main = TreeDefinition::new("Main", NodeDef::subtree_ref("T99"));
    factory
        .instantiate_tree(&main)
        .expect("100-deep runtime subtree chain should build");

    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    for def in chain_definitions(140) {
        factory.register_tree_definition(def).unwrap();
    }
    let main = TreeDefinition::new("Main", NodeDef::subtree_ref("T139"));
    let err = factory.instantiate_tree(&main).unwrap_err().to_string();
    assert!(err.contains("depth"), "{err}");
}
