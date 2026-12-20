use playact2::*;
use playact2_xml::{XmlLoader, verify_xml, write_tree_xsd};

fn factory() -> Factory {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
}

#[test]
fn verify_xml_reports_line_of_nested_errors() {
    let xml = "<root PLAYACT_format=\"1\">\n\
  <BehaviorTree ID=\"Main\">\n\
    <Sequence>\n\
      <Inverter>\n\
        <UnknownNode />\n\
      </Inverter>\n\
    </Sequence>\n\
  </BehaviorTree>\n\
</root>";
    let err = verify_xml(xml, &factory()).unwrap_err().to_string();
    assert!(err.contains("line 5"), "{err}");
    assert!(err.contains("UnknownNode"), "{err}");

    let bad_structure = "<root PLAYACT_format=\"1\">\n\
  <BehaviorTree ID=\"Main\">\n\
    <Sequence>\n\
      <ReactiveSequence>\n\
        <AsyncSequence>\n\
          <AlwaysSuccess />\n\
        </AsyncSequence>\n\
        <AsyncFallback>\n\
          <AlwaysSuccess />\n\
        </AsyncFallback>\n\
      </ReactiveSequence>\n\
    </Sequence>\n\
  </BehaviorTree>\n\
</root>";
    let err = verify_xml(bad_structure, &factory())
        .unwrap_err()
        .to_string();
    assert!(err.contains("line 4"), "{err}");
}

#[test]
fn xsd_matches_upstream_include_and_behavior_tree_shape() {
    let xsd = write_tree_xsd(&factory(), false).unwrap();
    assert!(
        xsd.contains(r#"<xs:attribute name="ros_pkg" type="xs:string" use="optional"/>"#),
        "{xsd}"
    );
    let behavior_tree = xsd
        .split("<xs:element name=\"BehaviorTree\">")
        .nth(1)
        .and_then(|rest| rest.split("</xs:element>").next())
        .expect("BehaviorTree XSD definition");
    assert!(
        behavior_tree.contains(r#"<xs:group ref="oneNodeGroup"/>"#),
        "{behavior_tree}"
    );
    assert!(
        behavior_tree.contains(r#"<xs:attribute name="ID" type="xs:string" use="required"/>"#),
        "{behavior_tree}"
    );
    assert!(!behavior_tree.contains("minOccurs"), "{behavior_tree}");
}

fn subtree_chain_xml(depth: usize) -> String {
    let mut xml = String::from(r#"<root PLAYACT_format="1" main_tree_to_execute="Main">"#);
    xml.push_str(r#"<BehaviorTree ID="T0"><AlwaysSuccess /></BehaviorTree>"#);
    for index in 1..depth {
        xml.push_str(&format!(
            r#"<BehaviorTree ID="T{index}"><SubTree ID="T{}" /></BehaviorTree>"#,
            index - 1
        ));
    }
    xml.push_str(&format!(
        r#"<BehaviorTree ID="Main"><SubTree ID="T{}" /></BehaviorTree></root>"#,
        depth - 1
    ));
    xml
}

#[test]
fn subtree_chain_depth_counts_each_subtree_as_two_levels() {
    // 100 chained subtrees = 200 nesting levels (+1 root) stays under the 256 limit.
    XmlLoader::new()
        .load(&subtree_chain_xml(100))
        .expect("100-deep subtree chain should load");

    // 140 chained subtrees = 280 levels exceeds 256; upstream counts a SubTree as two levels.
    let err = XmlLoader::new()
        .load(&subtree_chain_xml(140))
        .unwrap_err()
        .to_string();
    assert!(err.contains("depth") || err.contains("nesting"), "{err}");
}
