use playact2::NodeDefKind;
use playact2_xml::XmlLoader;

#[test]
fn load_document_returns_main_and_other_behavior_trees() {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence>
      <SubTree ID="Sub"/>
      <AlwaysSuccess/>
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="Sub">
    <AlwaysSuccess/>
  </BehaviorTree>
  <BehaviorTree ID="Other">
    <AlwaysFailure/>
  </BehaviorTree>
</root>
"#;
    let document = XmlLoader::new().load_document(xml).unwrap();
    assert_eq!(document.main.id, "Main");
    let sub_ids: Vec<&str> = document.subtrees.iter().map(|d| d.id.as_str()).collect();
    assert!(sub_ids.contains(&"Sub"), "{sub_ids:?}");
    assert!(sub_ids.contains(&"Other"), "{sub_ids:?}");
    assert!(!sub_ids.contains(&"Main"));
    let other = document
        .subtrees
        .iter()
        .find(|def| def.id == "Other")
        .unwrap();
    assert!(matches!(
        other.root.kind,
        NodeDefKind::Node { ref registration_name } if registration_name == "AlwaysFailure"
    ));

    let mut factory = playact2::Factory::new();
    factory.register_builtins().unwrap();
    document.register_subtrees(&mut factory).unwrap();
    assert!(factory.tree_definition("Sub").is_some());
    assert!(factory.tree_definition("Other").is_some());
}

#[test]
fn load_document_file_resolves_relative_includes() {
    let dir = std::env::temp_dir().join(format!(
        "playact2-xml-doc-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let sub_path = dir.join("sub.xml");
    let main_path = dir.join("main.xml");
    std::fs::write(
        &sub_path,
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Sub"><AlwaysSuccess/></BehaviorTree></root>"#,
    )
    .unwrap();
    std::fs::write(
        &main_path,
        r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <include path="sub.xml"/>
  <BehaviorTree ID="Main"><AlwaysFailure/></BehaviorTree>
  <BehaviorTree ID="Other"><SubTree ID="Sub"/></BehaviorTree>
</root>"#,
    )
    .unwrap();

    let document = XmlLoader::new().load_document_file(&main_path).unwrap();
    assert_eq!(document.main.id, "Main");
    let ids: Vec<&str> = document.subtrees.iter().map(|d| d.id.as_str()).collect();
    assert!(ids.contains(&"Sub"), "{ids:?}");
    assert!(ids.contains(&"Other"), "{ids:?}");
    assert_eq!(document.subtrees.len(), 2);

    let _ = std::fs::remove_dir_all(dir);
}
