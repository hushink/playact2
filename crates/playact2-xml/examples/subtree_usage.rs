//! SubTree usage example: XML multi-tree document + `<SubTree>` port remapping +
//! `TreeDocument::register_subtrees` + subtree boundaries in the tree snapshot.
//!
//! Run: `cargo run -p playact2-xml --example subtree_usage`

use std::sync::{Arc, Mutex};

use playact2::{Factory, Key, NodeKind, NodeState};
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
  <BehaviorTree ID="Main">
    <Sequence>
      <SetBlackboard value="北门" output_key="mission_target"/>
      <SubTree ID="Recon" target="{mission_target}" report="{recon_report}"/>
      <SubTree ID="Assault" target="{mission_target}" report="{assault_report}"/>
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
    // Register subtree definitions from the document (for runtime SubTreeRef or instantiation by ID).
    document.register_subtrees(&mut factory)?;
    assert!(factory.tree_definition("Recon").is_some());
    assert!(factory.tree_definition("Assault").is_some());

    let output_log = Arc::new(Mutex::new(Vec::<String>::new()));
    let scout_log = Arc::clone(&output_log);
    factory.register_simple_action_with_ports(
        playact2::NodeManifestInfo::new("Scout", NodeKind::Action, SCOUT_PORTS),
        move |ctx, ports| {
            let target: String = ports.get(ctx, "target")?;
            let report = format!("侦察完成：{target}");
            ports.set(ctx, "report", report.clone())?;
            scout_log.lock().unwrap().push(format!("Scout -> {report}"));
            Ok(playact2::Status::Success)
        },
    )?;
    let strike_log = Arc::clone(&output_log);
    factory.register_simple_action_with_ports(
        playact2::NodeManifestInfo::new("Strike", NodeKind::Action, STRIKE_PORTS),
        move |ctx, ports| {
            let target: String = ports.get(ctx, "target")?;
            let report = format!("突击完成：{target}");
            ports.set(ctx, "report", report.clone())?;
            strike_log
                .lock()
                .unwrap()
                .push(format!("Strike -> {report}"));
            Ok(playact2::Status::Success)
        },
    )?;

    let mut tree = factory.instantiate_tree(&document.main)?;
    let state = tree.tick_once()?;
    println!("tick result: {state:?}");
    assert_eq!(state, NodeState::Success);

    println!("trace: {:?}", output_log.lock().unwrap());
    println!(
        "recon_report = {:?}",
        tree.blackboard().get(&Key::<String>::new("recon_report"))?
    );
    println!(
        "assault_report = {:?}",
        tree.blackboard()
            .get(&Key::<String>::new("assault_report"))?
    );

    // After expansion, subtrees still keep a SubTree wrapper node boundary (e.g. Sequence/Recon, Sequence/Assault),
    // so paths/monitoring/statistics can observe each subtree.
    println!("tree nodes:");
    for node in tree.tree_snapshot().nodes {
        println!("  {} ({:?}) -> {:?}", node.full_path, node.kind, node.state);
    }
    Ok(())
}
