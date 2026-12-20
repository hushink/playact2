use playact2::*;
use playact2_xml::{verify_xml, write_tree_schematron, write_tree_xsd};

#[derive(BTNode)]
#[node(name = "MoveTo", kind = "action")]
struct MoveTo {
    #[port(input, default = "1.5")]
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

fn factory() -> Factory {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.register_ports::<MoveTo>().unwrap();
    factory
}

fn tree_xml(body: &str) -> String {
    format!(
        r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">{body}</BehaviorTree>
</root>"#
    )
}

#[test]
fn verify_xml_accepts_valid_tree_and_explicit_syntax() {
    let xml = tree_xml(
        r#"
    <Sequence name="root">
      <MoveTo name="move" speed="{speed}" result="{done}" _failureIf="x == 1" _description="desc" />
      <Action ID="AlwaysSuccess" name="ok" />
      <SubTree ID="Sub" foo="{bar}" />
    </Sequence>"#,
    );
    verify_xml(&xml, &factory()).unwrap();
}

#[test]
fn verify_xml_enforces_playact_format_version() {
    let factory = factory();
    let missing = r#"<root><BehaviorTree ID="Main"><AlwaysSuccess /></BehaviorTree></root>"#;
    let err = verify_xml(missing, &factory).unwrap_err();
    assert!(err.to_string().contains("PLAYACT_format"), "{err}");

    let wrong = r#"<root PLAYACT_format="3"><BehaviorTree ID="Main"><AlwaysSuccess /></BehaviorTree></root>"#;
    let err = verify_xml(wrong, &factory).unwrap_err();
    assert!(err.to_string().contains("PLAYACT_format"), "{err}");
    assert!(err.to_string().contains("line 1"), "{err}");
}

#[test]
fn write_tree_xsd_covers_model_descriptions_and_metadata_fields() {
    let xsd = write_tree_xsd(&factory(), false).unwrap();
    assert!(
        xsd.contains(r#"<xs:attribute name="description" type="xs:string" use="optional"/>"#),
        "{xsd}"
    );
    assert!(
        xsd.contains(
            r#"<xs:element name="MetadataFields" type="metadataFieldsType" minOccurs="0" maxOccurs="1"/>"#
        ),
        "{xsd}"
    );
    assert!(
        xsd.contains(r#"<xs:complexType name="metadataFieldsType">"#),
        "{xsd}"
    );
    assert!(
        xsd.contains(r#"<xs:complexType name="metadataType">"#),
        "{xsd}"
    );
}

#[test]
fn verify_xml_rejects_unknown_nodes_and_bad_structure() {
    let factory = factory();
    let unknown = tree_xml(r#"<Nope />"#);
    let err = verify_xml(&unknown, &factory).unwrap_err();
    assert!(err.to_string().contains("Nope"), "{err}");

    let cases = [
        tree_xml(r#"<AlwaysSuccess><AlwaysFailure /></AlwaysSuccess>"#),
        tree_xml(r#"<Inverter />"#),
        tree_xml(r#"<Inverter><AlwaysSuccess /><AlwaysFailure /></Inverter>"#),
        tree_xml(r#"<Sequence />"#),
        tree_xml(r#"<TryCatch><AlwaysSuccess /></TryCatch>"#),
        tree_xml(r#"<Finally><AlwaysSuccess /></Finally>"#),
        tree_xml(r#"<SubTree ID="Sub"><AlwaysSuccess /></SubTree>"#),
        tree_xml(
            r#"<ReactiveSequence><AsyncSequence><AlwaysSuccess /></AsyncSequence><AsyncFallback><AlwaysSuccess /></AsyncFallback></ReactiveSequence>"#,
        ),
    ];
    for xml in cases {
        assert!(verify_xml(&xml, &factory).is_err(), "should reject: {xml}");
    }

    let one_async = tree_xml(
        r#"<ReactiveSequence><AsyncSequence><AlwaysSuccess /></AsyncSequence><AlwaysSuccess /></ReactiveSequence>"#,
    );
    verify_xml(&one_async, &factory).unwrap();

    let explicit_async = tree_xml(
        r#"<ReactiveSequence><Control ID="AsyncSequence"><AlwaysSuccess /></Control><Control ID="AsyncFallback"><AlwaysSuccess /></Control></ReactiveSequence>"#,
    );
    assert!(verify_xml(&explicit_async, &factory).is_err());
}

#[test]
fn verify_xml_validates_ports_names_models_and_depth() {
    let factory = factory();
    let unknown_port = tree_xml(r#"<MoveTo speed="1" bogus="2" />"#);
    let err = verify_xml(&unknown_port, &factory).unwrap_err();
    assert!(err.to_string().contains("bogus"), "{err}");

    assert!(verify_xml(&tree_xml(r#"<AlwaysSuccess bogus="1" />"#), &factory).is_err());
    assert!(verify_xml(&tree_xml(r#"<Action ID="Bad.Node" />"#), &factory).is_err());
    assert!(
        verify_xml(
            &tree_xml("<AlwaysSuccess name=\"bad\u{7}name\" />"),
            &factory
        )
        .is_err()
    );
    assert!(
        verify_xml(
            r#"<root PLAYACT_format="1"><BehaviorTree ID="Root"><AlwaysSuccess /></BehaviorTree></root>"#,
            &factory
        )
        .is_err()
    );

    let two_models = r#"<root PLAYACT_format="1">
  <BehaviorTree ID="Main"><AlwaysSuccess /></BehaviorTree>
  <TreeNodesModel><Action ID="A" /></TreeNodesModel>
  <TreeNodesModel><Action ID="B" /></TreeNodesModel>
</root>"#;
    assert!(verify_xml(two_models, &factory).is_err());

    let bad_model = r#"<root PLAYACT_format="1">
  <BehaviorTree ID="Main"><AlwaysSuccess /></BehaviorTree>
  <TreeNodesModel><Action ID="Bad.Model" /></TreeNodesModel>
</root>"#;
    assert!(verify_xml(bad_model, &factory).is_err());

    let mut deep = String::from(
        r#"<root PLAYACT_format="1" main_tree_to_execute="Main"><BehaviorTree ID="Main">"#,
    );
    for _ in 0..300 {
        deep.push_str("<Sequence>");
    }
    deep.push_str("<AlwaysSuccess />");
    for _ in 0..300 {
        deep.push_str("</Sequence>");
    }
    deep.push_str("</BehaviorTree></root>");
    let err = verify_xml(&deep, &factory).unwrap_err();
    assert!(err.to_string().contains("depth"), "{err}");
}

#[test]
fn write_tree_xsd_contains_node_types_and_ports() {
    let xsd = write_tree_xsd(&factory(), false).unwrap();
    roxmltree::Document::parse(&xsd).unwrap();
    assert!(xsd.contains(r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema""#));
    assert!(
        xsd.contains(r#"<xs:complexType name="MoveToType">"#),
        "{xsd}"
    );
    assert!(
        xsd.contains(
            r#"<xs:attribute name="speed" type="decimalOrBlackboardType" default="1.5"/>"#
        ),
        "{xsd}"
    );
    assert!(
        xsd.contains(r#"<xs:attribute name="result" type="blackboardType" use="required"/>"#),
        "{xsd}"
    );
    assert!(xsd.contains(r#"<xs:element name="MoveTo" type="MoveToType"/>"#));
    assert!(
        xsd.contains(r#"<xs:complexType name="SubTreeType">"#),
        "{xsd}"
    );
    assert!(xsd.contains(r#"<xs:attribute name="ID" type="xs:string" use="required"/>"#));
    assert!(xsd.contains(r#"<xs:anyAttribute processContents="skip"/>"#));
    assert!(xsd.contains(r#"<xs:group name="oneNodeGroup">"#));
}

#[test]
fn write_tree_xsd_generic_mode_uses_any_and_builtin_elements() {
    let xsd = write_tree_xsd(&factory(), true).unwrap();
    roxmltree::Document::parse(&xsd).unwrap();
    assert!(xsd.contains(r#"processContents="lax""#));
    assert!(xsd.contains(r#"<xs:element name="AlwaysSuccess" type="AlwaysSuccessType"/>"#));
    assert!(
        !xsd.contains("MoveToType"),
        "custom nodes are excluded in generic mode"
    );
    let schematron = write_tree_schematron(&factory());
    roxmltree::Document::parse(&schematron).unwrap();
    assert!(schematron.contains("|AlwaysSuccess|"), "{schematron}");
    assert!(!schematron.contains("MoveTo"));
    assert!(!schematron.contains("##BUILTIN_PIPE##"));
    assert!(schematron.contains("explicitNodeStructure"));
    assert!(schematron.contains("subtreeResolution"));
    assert!(schematron.contains("rootStructure"));
}
