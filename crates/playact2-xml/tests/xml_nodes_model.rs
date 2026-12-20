use playact2::*;
use playact2_xml::{XmlLoader, XmlWriter, write_nodes_model_xml};

#[derive(BTNode)]
#[node(name = "MoveTo", kind = "action", description = "moves a robot")]
struct MoveTo {
    #[port(input, default = "1.5", description = "speed")]
    speed: Input<f64>,
    #[port(output)]
    result: Output<u32>,
}

impl Node for MoveTo {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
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
#[node(name = "IsReady", kind = "condition", description = "checks readiness")]
struct IsReady {
    #[port(input, default = "true", description = "flag")]
    flag: Input<bool>,
}

impl Node for IsReady {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if self.flag.get(ctx)? {
            Ok(Status::Success)
        } else {
            Ok(Status::Failure)
        }
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

const ESCAPED_PORTS: &[PortManifest] =
    &[
        PortManifest::convertible::<String>("text", PortDirection::Input)
            .default_value("a&b")
            .description("d<&>"),
    ];

fn escaped_manifest() -> NodeManifestInfo {
    NodeManifestInfo::new("Escaped", NodeKind::Action, ESCAPED_PORTS).description("A & <B> \"q\"")
}

fn register_test_nodes(factory: &mut Factory) {
    factory.register_ports::<MoveTo>().unwrap();
    factory.register_ports::<IsReady>().unwrap();
    factory
        .register_builder(escaped_manifest(), || {
            Ok(Box::new(AlwaysSuccess::new()) as Box<dyn Node>)
        })
        .unwrap();
}

#[test]
fn factory_node_models_reflect_manifests_and_kinds() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    register_test_nodes(&mut factory);

    let models = factory.node_models();
    assert!(models.windows(2).all(|pair| pair[0].id <= pair[1].id));

    let move_to = models.iter().find(|m| m.id == "MoveTo").unwrap();
    assert_eq!(
        move_to,
        &NodeModel::new(NodeModelKind::Action, "MoveTo")
            .with_description("moves a robot")
            .with_port(
                PortModel::new(PortModelDirection::Input, "speed")
                    .with_type(std::any::type_name::<f64>())
                    .with_default("1.5")
                    .with_description("speed")
            )
            .with_port(
                PortModel::new(PortModelDirection::Output, "result")
                    .with_type(std::any::type_name::<u32>())
            )
    );

    let ready = models.iter().find(|m| m.id == "IsReady").unwrap();
    assert_eq!(
        ready,
        &NodeModel::new(NodeModelKind::Condition, "IsReady")
            .with_description("checks readiness")
            .with_port(
                PortModel::new(PortModelDirection::Input, "flag")
                    .with_type(std::any::type_name::<bool>())
                    .with_default("true")
                    .with_description("flag")
            )
    );

    assert_eq!(
        models.iter().find(|m| m.id == "Sequence").unwrap().kind,
        NodeModelKind::Control
    );
    assert_eq!(
        models.iter().find(|m| m.id == "Inverter").unwrap().kind,
        NodeModelKind::Decorator
    );
    assert!(
        models
            .iter()
            .any(|m| m.id == "AlwaysSuccess" && m.kind == NodeModelKind::Action)
    );
}

#[test]
fn write_nodes_model_xml_roundtrips_through_load_models() {
    let mut factory = Factory::new();
    register_test_nodes(&mut factory);
    let models = factory.node_models();

    let xml = write_nodes_model_xml(&factory).unwrap();
    assert!(xml.contains("<root PLAYACT_format=\"1\">"), "{xml}");
    assert!(xml.contains("<TreeNodesModel>"), "{xml}");
    assert!(xml.contains("<Action ID=\"MoveTo\">"), "{xml}");
    assert!(xml.contains("<Condition ID=\"IsReady\">"), "{xml}");
    assert!(xml.contains("A &amp; &lt;B&gt; &quot;q&quot;"), "{xml}");
    assert!(xml.contains("default=\"a&amp;b\""), "{xml}");
    assert!(
        xml.contains(r#"<input_port name="text" type="alloc::string::String" default="a&amp;b">d&lt;&amp;&gt;</input_port>"#),
        "{xml}"
    );
    assert_eq!(XmlWriter::new().write_node_models(&models).unwrap(), xml);
    assert_eq!(write_nodes_model_xml(&factory).unwrap(), xml);

    let loaded = XmlLoader::new().load_models(&xml).unwrap();
    assert_eq!(loaded, models);
}

#[test]
fn load_models_accepts_full_documents_and_rejects_invalid_root() {
    let full = r#"<root PLAYACT_format="1">
  <BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree>
  <TreeNodesModel>
    <Action ID="Custom"><input_port name="x" default="1" /></Action>
  </TreeNodesModel>
</root>"#;
    let models = XmlLoader::new().load_models(full).unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "Custom");

    assert!(XmlLoader::new().load_models("<nope/>").is_err());
    assert!(
        XmlLoader::new()
            .load_models(r#"<root PLAYACT_format="3"><TreeNodesModel/></root>"#)
            .is_err()
    );
    assert!(
        XmlLoader::new()
            .load_models(
                r#"<root PLAYACT_format="1"><TreeNodesModel><Action ID="A"/></TreeNodesModel><TreeNodesModel><Action ID="B"/></TreeNodesModel></root>"#
            )
            .is_err()
    );
    assert!(
        XmlLoader::new()
            .load_models(r#"<root PLAYACT_format="1"><Unknown/></root>"#)
            .is_err()
    );
}
