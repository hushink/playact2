//! Nested subtree usage example in pure Rust code: three-level `SubTreeRef` trees
//! (`Main` -> `Mission` -> `Recon`/`Assault`), runtime port remapping with layer-by-layer
//! composition, and `SubTree` model default ports.
//!
//! Run: `cargo run -p playact2 --example nested_subtree`

use playact2::*;

#[derive(BTNode)]
#[node(name = "Scout", kind = "action")]
struct Scout {
    #[port(input)]
    target: Input<String>,
    #[port(output)]
    report: Output<String>,
}

impl Node for Scout {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let target = self.target.get(ctx)?;
        self.report.set(ctx, format!("Recon complete: {target}"))?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[derive(BTNode)]
#[node(name = "Strike", kind = "action")]
struct Strike {
    #[port(input)]
    target: Input<String>,
    #[port(output)]
    report: Output<String>,
}

impl Node for Strike {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let target = self.target.get(ctx)?;
        self.report
            .set(ctx, format!("Assault complete: {target}"))?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut factory = Factory::new();
    factory.register_builtins()?;
    factory.register_ports::<Scout>()?;
    factory.register_ports::<Strike>()?;

    // Runtime SubTreeRef port remapping is opt-in.
    factory.set_runtime_subtree_remapping(true);

    // Leaf subtrees: `{target}` / `{report}` are placeholders replaced by the caller's remap.
    factory.register_tree_definition(TreeDefinition::new(
        "Recon",
        NodeDef::new("Scout")
            .with_instance_name("scout")
            .with_port("target", "{target}")
            .with_port("report", "{report}"),
    ))?;
    factory.register_tree_definition(TreeDefinition::new(
        "Assault",
        NodeDef::new("Sequence")
            .with_child(
                NodeDef::new("Scout")
                    .with_instance_name("scout")
                    .with_port("target", "{target}")
                    .with_port("report", "{scout_report}"),
            )
            .with_child(
                NodeDef::new("Strike")
                    .with_instance_name("strike")
                    .with_port("target", "{target}")
                    .with_port("report", "{report}"),
            ),
    ))?;

    // Middle subtree references Recon/Assault and declares model default ports.
    factory.register_tree_definition(
        TreeDefinition::new(
            "Mission",
            NodeDef::new("Sequence")
                .with_child(
                    NodeDef::subtree_ref("Recon")
                        .with_instance_name("recon")
                        .with_port("target", "{target}")
                        .with_port("report", "{recon_report}"),
                )
                .with_child(
                    NodeDef::subtree_ref("Assault")
                        .with_instance_name("assault")
                        .with_port("target", "{target}")
                        .with_port("report", "{report}"),
                ),
        )
        .with_model(
            NodeModel::new(NodeModelKind::SubTree, "Mission")
                .with_port(
                    PortModel::new(PortModelDirection::Input, "target")
                        .with_default("{mission_target}"),
                )
                .with_port(
                    PortModel::new(PortModelDirection::Output, "report")
                        .with_default("{mission_report}"),
                ),
        ),
    )?;
    println!(
        "registered subtree definitions: {:?}",
        factory.tree_definition_ids()
    );

    // Main omits Mission ports, so the model defaults remap them to mission_target/mission_report.
    let main = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence")
            .with_child(
                NodeDef::new("SetBlackboard")
                    .with_instance_name("set_target")
                    .with_port("value", "North Gate")
                    .with_port("output_key", "mission_target"),
            )
            .with_child(NodeDef::subtree_ref("Mission").with_instance_name("mission")),
    );
    let mut tree = factory.instantiate_tree(&main)?;
    let state = tree.tick_once()?;
    println!("tick result: {state:?}");
    assert_eq!(state, NodeState::Success);

    for key in [
        "mission_target",
        "recon_report",
        "scout_report",
        "mission_report",
    ] {
        println!(
            "{key} = {:?}",
            tree.blackboard().get(&Key::<String>::new(key))?
        );
    }
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("recon_report"))?,
        Some("Recon complete: North Gate".to_string())
    );
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("scout_report"))?,
        Some("Recon complete: North Gate".to_string())
    );
    assert_eq!(
        tree.blackboard()
            .get(&Key::<String>::new("mission_report"))?,
        Some("Assault complete: North Gate".to_string())
    );

    // Nested wrappers stay in full paths so monitoring/tracing can identify the subtree.
    assert!(
        tree.node_id("Sequence/mission/Sequence/recon/scout")
            .is_some()
    );
    assert!(
        tree.node_id("Sequence/mission/Sequence/assault/Sequence/strike")
            .is_some()
    );
    println!("tree nodes:");
    for node in tree.tree_snapshot().nodes {
        println!("  {} ({:?}) -> {:?}", node.full_path, node.kind, node.state);
    }
    Ok(())
}
