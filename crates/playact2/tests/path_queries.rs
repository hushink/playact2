use playact2::*;

fn sample_tree() -> Tree {
    TreeBuilder::new()
        .build(
            seq()
                .named("root")
                .child(seq().named("left").child(always_failure().named("leaf")))
                .child(always_success().named("right")),
        )
        .unwrap()
}

#[test]
fn wildcard_match_handles_stars_questions_and_unicode() {
    assert!(wildcard_match("*", "root/left/leaf"));
    assert!(wildcard_match("root/*", "root/left/leaf"));
    assert!(!wildcard_match("root/right*", "root/left/leaf"));
    assert!(wildcard_match("root/?eft", "root/left"));
    assert!(!wildcard_match("root/?eft", "root/eft"));
    assert!(wildcard_match("*/leaf", "root/left/leaf"));
    assert!(wildcard_match("**/leaf", "root/left/leaf"));
    assert!(wildcard_match("", ""));
    assert!(!wildcard_match("", "x"));
    assert!(wildcard_match("?", "中"));
    assert!(wildcard_match("检查*", "检查门状态"));
}

#[test]
fn wildcard_match_is_iterative_on_long_inputs() {
    let pattern = format!("{}b", "*a".repeat(2000));
    let text = "a".repeat(2000);
    assert!(!wildcard_match(&pattern, &text));
    assert!(wildcard_match(
        &format!("{}b", "*a".repeat(2000)),
        &format!("{}b", "a".repeat(2000))
    ));
}

#[test]
fn tree_nodes_by_path_matches_full_paths_in_slot_order() {
    let tree = sample_tree();
    let root = tree.root_id();
    let left = tree.node_id("root/left").unwrap();
    let leaf = tree.node_id("root/left/leaf").unwrap();
    let right = tree.node_id("root/right").unwrap();

    let mut all: Vec<NodeId> = tree.nodes_by_path("*");
    all.sort_by_key(|id| id.raw());
    let mut expected = vec![root, left, leaf, right];
    expected.sort_by_key(|id| id.raw());
    assert_eq!(all, expected);

    assert_eq!(tree.nodes_by_path("*/leaf"), vec![leaf]);
    assert_eq!(tree.nodes_by_path("root/?eft"), vec![left]);
    assert_eq!(tree.nodes_by_path("root/right"), vec![right]);
    assert!(tree.nodes_by_path("root/missing*").is_empty());

    let leaf_paths: Vec<&str> = tree
        .nodes_by_path("*/leaf")
        .into_iter()
        .map(|id| tree.full_path(id))
        .collect();
    assert_eq!(leaf_paths, vec!["root/left/leaf"]);
}

#[test]
fn tree_nodes_by_path_works_after_substitutions_and_definitions() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence")
            .with_instance_name("root")
            .with_child(NodeDef::new("AlwaysSuccess").with_instance_name("move_a"))
            .with_child(NodeDef::new("AlwaysFailure").with_instance_name("move_b")),
    );
    let tree = factory.instantiate_tree(&def).unwrap();
    let a = tree.node_id("root/move_a").unwrap();
    let b = tree.node_id("root/move_b").unwrap();
    assert_eq!(tree.nodes_by_path("*/move_*"), vec![a, b]);
}
