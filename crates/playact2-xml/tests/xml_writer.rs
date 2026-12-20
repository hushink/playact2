use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use playact2::*;
use playact2_xml::{XmlLoader, XmlWriter, write_xml};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "playact2_xml_writer_test_{}_{}_{}",
        std::process::id(),
        tag,
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn port_map<'a>(node: &'a NodeDef, port: &str) -> Option<&'a str> {
    node.ports
        .iter()
        .find(|p| p.port == port)
        .map(|p| p.value.as_str())
}

#[derive(BTNode)]
#[node(name = "MoveTo", kind = "action")]
struct MoveTo {
    #[port(input)]
    target: Input<u32>,
    #[port(output)]
    result: Output<u32>,
}

impl Node for MoveTo {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let target = self.target.get(ctx)?;
        self.result.set(ctx, target + 1)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

fn factory_with_move_to() -> Factory {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.register_ports::<MoveTo>().unwrap();
    factory
}

#[test]
fn write_xml_round_trips_simple_tree() {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <MoveTo name="move" target="{goal}" speed="1.5" />
      <AlwaysSuccess />
    </Sequence>
  </BehaviorTree>
</root>
"#;
    let def = XmlLoader::new().load(xml).unwrap();
    let written = XmlWriter::new().write(&def).unwrap();
    assert_eq!(write_xml(&def).unwrap(), written);
    assert!(written.contains("PLAYACT_format=\"1\""));
    assert!(written.contains("main_tree_to_execute=\"Main\""));
    assert!(written.contains("<BehaviorTree ID=\"Main\">"));

    let def2 = XmlLoader::new().load(&written).unwrap();
    assert_eq!(def2, def);
}

#[test]
fn write_xml_extracts_subtrees_and_round_trips() {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <SubTree ID="Move" name="move_sub" target="{goal}" />
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="Move">
    <MoveTo name="move" target="{target}" result="{done}" />
  </BehaviorTree>
</root>
"#;
    let def = XmlLoader::new().load(xml).unwrap();
    let written = XmlWriter::new().write(&def).unwrap();
    assert!(
        written.contains("<SubTree ID=\"Move\" name=\"move_sub\" />"),
        "{written}"
    );
    assert!(written.contains("<BehaviorTree ID=\"Move\">"), "{written}");

    let def2 = XmlLoader::new().load(&written).unwrap();
    assert_eq!(def2, def);
}

#[test]
fn write_xml_dedupes_identical_subtrees_and_renames_conflicts() {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <SubTree ID="Talk" name="a" param="{alpha}" />
      <SubTree ID="Talk" name="b" param="{beta}" />
      <SubTree ID="Same" name="s1" />
      <SubTree ID="Same" name="s2" />
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="Talk">
    <MoveTo target="{param}" result="{out}" />
  </BehaviorTree>
  <BehaviorTree ID="Same">
    <AlwaysSuccess />
  </BehaviorTree>
</root>
"#;
    let def = XmlLoader::new().load(xml).unwrap();
    let written = XmlWriter::new().write(&def).unwrap();

    assert!(written.contains("<BehaviorTree ID=\"Talk\">"), "{written}");
    assert!(
        written.contains("<BehaviorTree ID=\"Talk_1\">"),
        "{written}"
    );
    assert_eq!(written.matches("<BehaviorTree ID=\"Same\">").count(), 1);

    let reloaded = XmlLoader::new().load(&written).unwrap();
    assert_eq!(reloaded.root.children.len(), 4);
    assert_eq!(
        port_map(&reloaded.root.children[0].children[0], "target"),
        Some("{alpha}")
    );
    assert_eq!(
        port_map(&reloaded.root.children[1].children[0], "target"),
        Some("{beta}")
    );

    let factory = factory_with_move_to();
    let mut tree = factory.instantiate_tree(&reloaded).unwrap();
    tree.blackboard_mut()
        .set(&Key::<u32>::new("alpha"), 1)
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<u32>::new("beta"), 5)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<u32>::new("out")).unwrap(),
        Some(6)
    );
}

#[test]
fn write_xml_round_trips_nested_subtrees() {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <SubTree ID="A" name="a" />
  </BehaviorTree>
  <BehaviorTree ID="A">
    <SubTree ID="B" name="b" />
  </BehaviorTree>
  <BehaviorTree ID="B">
    <AlwaysSuccess />
  </BehaviorTree>
</root>
"#;
    let def = XmlLoader::new().load(xml).unwrap();
    let written = XmlWriter::new().write(&def).unwrap();
    assert!(written.contains("<BehaviorTree ID=\"A\">"), "{written}");
    assert!(written.contains("<BehaviorTree ID=\"B\">"), "{written}");
    let def2 = XmlLoader::new().load(&written).unwrap();
    assert_eq!(def2, def);
}

#[test]
fn write_xml_escapes_attribute_values() {
    let def = TreeDefinition::new(
        "M&\"1",
        NodeDef::new("AlwaysSuccess")
            .with_instance_name("a&\"b")
            .with_port("x", "<&>\"'"),
    );
    let written = XmlWriter::new().write(&def).unwrap();
    let parsed = XmlLoader::new().load(&written).unwrap();
    assert_eq!(parsed, def);
}

#[test]
fn write_xml_rejects_invalid_nodes_or_subtree_wrappers() {
    let missing_id = TreeDefinition::new(
        "M",
        NodeDef {
            kind: NodeDefKind::Node {
                registration_name: "SubTree".into(),
            },
            instance_name: None,
            ports: vec![],
            children: vec![NodeDef::new("AlwaysSuccess")],
        },
    );
    let err = XmlWriter::new().write(&missing_id).unwrap_err();
    assert!(err.to_string().contains("ID"), "{err}");

    let no_child = TreeDefinition::new(
        "M",
        NodeDef {
            kind: NodeDefKind::Node {
                registration_name: "SubTree".into(),
            },
            instance_name: None,
            ports: vec![PortValueDef {
                port: "ID".into(),
                value: "X".into(),
            }],
            children: vec![],
        },
    );
    let err = XmlWriter::new().write(&no_child).unwrap_err();
    assert!(err.to_string().contains("child"), "{err}");

    let unresolved = TreeDefinition::new("M", NodeDef::subtree_ref("X"));
    let err = XmlWriter::new().write(&unresolved).unwrap_err();
    assert!(err.to_string().contains("unresolved"), "{err}");

    let bad_tag = TreeDefinition::new("M", NodeDef::new("Bad Tag"));
    let err = XmlWriter::new().write(&bad_tag).unwrap_err();
    assert!(err.to_string().contains("name"), "{err}");
}

#[test]
fn write_file_writes_xml_that_loads_back() {
    let dir = temp_dir("file");
    let path = dir.join("tree.xml");
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("AlwaysSuccess").with_instance_name("ok"),
    );
    XmlWriter::new().write_file(&def, &path).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("<root "), "{text}");
    let loaded = XmlLoader::new().load_file(&path).unwrap();
    assert_eq!(loaded, def);
    let _ = fs::remove_dir_all(&dir);
}
