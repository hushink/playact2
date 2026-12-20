//! Nested subtree usage example: three-level `<SubTree>` nesting (`Main` -> `Mission` ->
//! `Recon`/`Assault`), `TreeNodesModel` default-port remapping, composed remapping across levels,
//! and subtree wrapper paths in the expanded tree snapshot.
//!
//! Run: `cargo run -p playact2-xml --example nested_subtree_usage`

use std::sync::{Arc, Mutex};

use playact2::{Factory, Key, NodeKind, NodeState, Status};
use playact2_xml::XmlLoader;

const SCOUT_PORTS: &[playact2::PortManifest] = &[
    playact2::PortManifest::convertible::<String>("target", playact2::PortDirection::Input),
    playact2::PortManifest::convertible::<String>("report", playact2::PortDirection::Output),
];
const STRIKE_PORTS: &[playact2::PortManifest] = &[
    playact2::PortManifest::convertible::<String>("target", playact2::PortDirection::Input),
    playact2::PortManifest::convertible::<String>("report", playact2::PortDirection::Output),
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <TreeNodesModel>
    <SubTree ID="Mission">
      <input_port name="target" default="{mission_target}"/>
      <output_port name="report" default="{mission_report}"/>
    </SubTree>
  </TreeNodesModel>

  <BehaviorTree ID="Main">
    <Sequence>
      <SetBlackboard value="North Gate" output_key="mission_target"/>
      <SubTree ID="Mission"/>
    </Sequence>
  </BehaviorTree>

  <BehaviorTree ID="Mission">
    <Sequence>
      <SubTree ID="Recon" target="{target}" report="{recon_report}"/>
      <SubTree ID="Assault" target="{target}" report="{report}"/>
    </Sequence>
  </BehaviorTree>

  <BehaviorTree ID="Recon">
    <Scout target="{target}" report="{report}"/>
  </BehaviorTree>

  <BehaviorTree ID="Assault">
    <Sequence>
      <Scout target="{target}" report="{scout_report}"/>
      <Strike target="{target}" report="{report}"/>
    </Sequence>
  </BehaviorTree>
</root>
"#;

    let document = XmlLoader::new().load_document(xml)?;
    println!("main tree: {}", document.main.id);
    let subtree_ids: Vec<&str> = document
        .subtrees
        .iter()
        .map(|def| def.id.as_str())
        .collect();
    println!("document subtrees: {subtree_ids:?}");

    let mut factory = Factory::new();
    factory.register_builtins()?;
    document.register_subtrees(&mut factory)?;

    let trace = Arc::new(Mutex::new(Vec::<String>::new()));
    let scout_trace = Arc::clone(&trace);
    factory.register_simple_action_with_ports(
        playact2::NodeManifestInfo::new("Scout", NodeKind::Action, SCOUT_PORTS),
        move |ctx, ports| {
            let path = ctx.full_path().to_string();
            let target: String = ports.get(ctx, "target")?;
            let report = format!("Recon complete: {target}");
            ports.set(ctx, "report", report.clone())?;
            scout_trace
                .lock()
                .unwrap()
                .push(format!("Scout({path}) -> {report}"));
            Ok(Status::Success)
        },
    )?;
    let strike_trace = Arc::clone(&trace);
    factory.register_simple_action_with_ports(
        playact2::NodeManifestInfo::new("Strike", NodeKind::Action, STRIKE_PORTS),
        move |ctx, ports| {
            let path = ctx.full_path().to_string();
            let target: String = ports.get(ctx, "target")?;
            let report = format!("Assault complete: {target}");
            ports.set(ctx, "report", report.clone())?;
            strike_trace
                .lock()
                .unwrap()
                .push(format!("Strike({path}) -> {report}"));
            Ok(Status::Success)
        },
    )?;

    let mut tree = factory.instantiate_tree(&document.main)?;
    let state = tree.tick_once()?;
    println!("tick result: {state:?}");
    assert_eq!(state, NodeState::Success);

    let recorded = trace.lock().unwrap().clone();
    println!("trace: {recorded:?}");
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

    // Nested wrappers remain in full paths so monitoring/tracing can tell which subtree ran.
    assert!(
        tree.node_id("Sequence/Mission/Sequence/Recon/Scout")
            .is_some()
    );
    assert!(
        tree.node_id("Sequence/Mission/Sequence/Assault/Sequence/Strike")
            .is_some()
    );
    println!("tree nodes:");
    for node in tree.tree_snapshot().nodes {
        println!("  {} ({:?}) -> {:?}", node.full_path, node.kind, node.state);
    }
    Ok(())
}
