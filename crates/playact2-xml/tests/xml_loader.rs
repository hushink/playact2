use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use playact2::*;
use playact2_xml::XmlLoader;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "playact2_xml_test_{}_{}_{}",
        std::process::id(),
        tag,
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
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

fn port_map<'a>(node: &'a NodeDef, port: &str) -> Option<&'a str> {
    node.ports
        .iter()
        .find(|p| p.port == port)
        .map(|p| p.value.as_str())
}

#[test]
fn parses_simple_btcpp4_tree_into_definition() {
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
    assert_eq!(def.id, "Main");
    assert_eq!(
        def.root.kind,
        NodeDefKind::Node {
            registration_name: "Sequence".into()
        }
    );
    assert_eq!(def.root.instance_name.as_deref(), Some("root"));
    assert_eq!(def.root.children.len(), 2);

    let move_node = &def.root.children[0];
    assert_eq!(
        move_node.kind,
        NodeDefKind::Node {
            registration_name: "MoveTo".into()
        }
    );
    assert_eq!(move_node.instance_name.as_deref(), Some("move"));
    assert_eq!(port_map(move_node, "target"), Some("{goal}"));
    assert_eq!(port_map(move_node, "speed"), Some("1.5"));
    assert_eq!(move_node.ports.len(), 2);

    let always = &def.root.children[1];
    assert_eq!(
        always.kind,
        NodeDefKind::Node {
            registration_name: "AlwaysSuccess".into()
        }
    );
    assert_eq!(always.instance_name, None);
    assert!(always.ports.is_empty());
    assert!(always.children.is_empty());
}

#[test]
fn single_behavior_tree_defaults_to_main() {
    let xml = r#"
<root PLAYACT_format="1">
  <BehaviorTree ID="Only">
    <AlwaysSuccess />
  </BehaviorTree>
</root>
"#;
    let def = XmlLoader::new().load(xml).unwrap();
    assert_eq!(def.id, "Only");
}

#[test]
fn xml_tree_instantiates_and_runs_with_factory_and_custom_node() {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <MoveTo name="move" target="{goal}" result="{done}" />
      <AlwaysSuccess />
    </Sequence>
  </BehaviorTree>
</root>
"#;
    let factory = factory_with_move_to();
    let def = XmlLoader::new().load(xml).unwrap();
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert!(tree.node_id("root/move").is_some());
    assert!(tree.node_id("root/AlwaysSuccess").is_some());

    tree.blackboard_mut()
        .set(&Key::<u32>::new("goal"), 10)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<u32>::new("done")).unwrap(),
        Some(11)
    );
}

#[test]
fn subtree_expansion_remaps_ports_and_keeps_boundary() {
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
    assert_eq!(def.root.children.len(), 1);
    let sub = &def.root.children[0];
    assert_eq!(
        sub.kind,
        NodeDefKind::Node {
            registration_name: "SubTree".into()
        }
    );
    assert_eq!(sub.instance_name.as_deref(), Some("move_sub"));
    assert_eq!(
        sub.ports,
        vec![PortValueDef {
            port: "ID".into(),
            value: "Move".into()
        }]
    );
    assert_eq!(sub.children.len(), 1);
    let inner = &sub.children[0];
    assert_eq!(port_map(inner, "target"), Some("{goal}"));
    assert_eq!(port_map(inner, "result"), Some("{done}"));

    let factory = factory_with_move_to();
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert!(tree.node_id("root/move_sub/move").is_some());
    tree.blackboard_mut()
        .set(&Key::<u32>::new("goal"), 7)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<u32>::new("done")).unwrap(),
        Some(8)
    );
}

#[test]
fn subtree_literal_remap_and_nested_subtree_remap() {
    let xml_literal = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <SubTree ID="Move" param="42" />
  </BehaviorTree>
  <BehaviorTree ID="Move">
    <MoveTo target="{param}" result="{done}" />
  </BehaviorTree>
</root>
"#;
    let def = XmlLoader::new().load(xml_literal).unwrap();
    let sub = &def.root;
    let inner = &sub.children[0];
    assert_eq!(port_map(inner, "target"), Some("42"));

    let xml_nested = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <SubTree ID="A" param="{q}" />
  </BehaviorTree>
  <BehaviorTree ID="A">
    <SubTree ID="B" r="{param}" />
  </BehaviorTree>
  <BehaviorTree ID="B">
    <MoveTo target="{r}" result="{done}" />
  </BehaviorTree>
</root>
"#;
    let def = XmlLoader::new().load(xml_nested).unwrap();
    let sub_a = &def.root;
    let sub_b = &sub_a.children[0];
    let inner = &sub_b.children[0];
    assert_eq!(
        sub_b.kind,
        NodeDefKind::Node {
            registration_name: "SubTree".into()
        }
    );
    assert_eq!(port_map(inner, "target"), Some("{q}"));
}

#[test]
fn include_resolution_relative_to_including_file_and_cycle_safe() {
    let dir = temp_dir("include");
    let sub = dir.join("sub");
    let grand = sub.join("grand");
    fs::create_dir_all(&grand).unwrap();

    fs::write(
        grand.join("grand.xml"),
        r#"
<root PLAYACT_format="1" main_tree_to_execute="Child">
  <BehaviorTree ID="Child">
    <AlwaysSuccess />
  </BehaviorTree>
</root>
"#,
    )
    .unwrap();
    fs::write(
        sub.join("child.xml"),
        r#"
<root PLAYACT_format="1" main_tree_to_execute="Middle">
  <include path="grand/grand.xml" />
  <BehaviorTree ID="Middle">
    <AlwaysSuccess />
  </BehaviorTree>
</root>
"#,
    )
    .unwrap();
    let root_xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <include path="sub/child.xml" />
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <SubTree ID="Child" />
      <AlwaysSuccess />
    </Sequence>
  </BehaviorTree>
</root>
"#;
    fs::write(dir.join("root.xml"), root_xml).unwrap();

    let loader = XmlLoader::new();
    let def = loader.load_file(dir.join("root.xml")).unwrap();
    assert_eq!(def.id, "Main");

    let factory = factory_with_move_to();
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    // with_base_dir resolves includes in text
    let def2 = XmlLoader::with_base_dir(&dir).load(root_xml).unwrap();
    assert_eq!(def2, def);

    // A self-include cycle does not recurse infinitely
    let self_path = dir.join("self.xml");
    fs::write(
        &self_path,
        r#"
<root PLAYACT_format="1" main_tree_to_execute="Self">
  <include path="self.xml" />
  <BehaviorTree ID="Self">
    <AlwaysSuccess />
  </BehaviorTree>
</root>
"#,
    )
    .unwrap();
    let def_self = loader.load_file(&self_path).unwrap();
    assert_eq!(def_self.id, "Self");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn subtree_errors_are_reported() {
    let unknown = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <SubTree ID="Missing" />
  </BehaviorTree>
</root>
"#;
    let err = XmlLoader::new().load(unknown).unwrap_err();
    assert!(err.to_string().contains("Missing"), "{err}");

    let recursive = r#"
<root PLAYACT_format="1" main_tree_to_execute="A">
  <BehaviorTree ID="A">
    <SubTree ID="B" />
  </BehaviorTree>
  <BehaviorTree ID="B">
    <SubTree ID="A" />
  </BehaviorTree>
</root>
"#;
    let err = XmlLoader::new().load(recursive).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("recursive") || msg.contains("cycle"), "{msg}");
}

#[test]
fn invalid_documents_are_rejected() {
    let loader = XmlLoader::new();

    let err = loader.load("<root").unwrap_err();
    assert!(err.to_string().contains("XML"), "{err}");

    let err = loader
        .load(r#"<root main_tree_to_execute="M"><BehaviorTree ID="M"><AlwaysSuccess/></BehaviorTree></root>"#)
        .unwrap_err();
    assert!(err.to_string().contains("PLAYACT_format"), "{err}");

    let err = loader
        .load(r#"<root PLAYACT_format="3" main_tree_to_execute="M"><BehaviorTree ID="M"><AlwaysSuccess/></BehaviorTree></root>"#)
        .unwrap_err();
    assert!(err.to_string().contains("PLAYACT_format"), "{err}");

    let err = loader
        .load(r#"<root PLAYACT_format="1" main_tree_to_execute="M"><Foo/></root>"#)
        .unwrap_err();
    assert!(err.to_string().contains("Foo"), "{err}");

    let err = loader
        .load(r#"<root PLAYACT_format="1" main_tree_to_execute="M"><BehaviorTree><AlwaysSuccess/></BehaviorTree></root>"#)
        .unwrap_err();
    assert!(err.to_string().contains("ID"), "{err}");

    let err = loader
        .load(r#"<root PLAYACT_format="1" main_tree_to_execute="M"><BehaviorTree ID="M"></BehaviorTree></root>"#)
        .unwrap_err();
    assert!(err.to_string().contains("root"), "{err}");

    let err = loader
        .load(r#"<root PLAYACT_format="1"><BehaviorTree ID="A"><AlwaysSuccess/></BehaviorTree><BehaviorTree ID="B"><AlwaysSuccess/></BehaviorTree></root>"#)
        .unwrap_err();
    assert!(err.to_string().contains("main_tree_to_execute"), "{err}");

    let err = loader
        .load(r#"<root PLAYACT_format="1" main_tree_to_execute="Missing"><BehaviorTree ID="M"><AlwaysSuccess/></BehaviorTree></root>"#)
        .unwrap_err();
    assert!(err.to_string().contains("Missing"), "{err}");

    let err = loader
        .load(r#"<root PLAYACT_format="1" main_tree_to_execute="M"><BehaviorTree ID="M"><Sequence><AlwaysSuccess _failureIf="x"/></Sequence></BehaviorTree></root>"#)
        .unwrap_err();
    assert!(err.to_string().contains("not supported"), "{err}");

    let err = loader
        .load(r#"<root PLAYACT_format="1" main_tree_to_execute="M"><BehaviorTree ID="M"><Sequence><AlwaysSuccess/><AlwaysFailure/></Sequence><AlwaysSuccess/></BehaviorTree></root>"#)
        .unwrap_err();
    assert!(err.to_string().contains("exactly one"), "{err}");
}

#[test]
fn include_without_base_dir_is_an_error() {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <include path="child.xml" />
  <BehaviorTree ID="Main">
    <AlwaysSuccess />
  </BehaviorTree>
</root>
"#;
    let err = XmlLoader::new().load(xml).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("include") && msg.contains("base"), "{msg}");
}
