//! XML loading/instantiation/writing example: multi-tree documents, `<SubTree>` registration, default-namespace output.
//!
//! Run: `cargo run -p playact2-xml --example load_tree`

use playact2::{Factory, Key, NodeState};
use playact2_xml::{XmlLoader, XmlWriter};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence>
      <SubTree ID="Init"/>
      <AlwaysSuccess/>
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="Init">
    <SetBlackboard value="42" output_key="answer"/>
  </BehaviorTree>
</root>"#;

    let document = XmlLoader::new().load_document(xml)?;
    println!(
        "main tree: {}, subtrees: {}",
        document.main.id,
        document.subtrees.len()
    );

    let mut factory = Factory::new();
    factory.register_builtins()?;
    document.register_subtrees(&mut factory)?;

    let mut tree = factory.instantiate_tree(&document.main)?;
    let state = tree.tick_once()?;
    println!("tick result: {state:?}");
    println!(
        "answer = {:?}",
        tree.blackboard().get(&Key::<String>::new("answer"))?
    );
    assert_eq!(state, NodeState::Success);

    let written = XmlWriter::new()
        .with_default_namespace("urn:playact2:example")
        .write(&document.main)?;
    println!("--- written XML ---\n{written}");
    Ok(())
}
