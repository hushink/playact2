use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use playact2_xml::{IncludeResolver, ResolvedInclude, XmlLoader, XmlWriter, write_xml};
use playact2::{LoaderError, NodeDef, TreeDefinition, TreeLoader};

fn temp_dir(tag: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "playact2-xml-audit-{tag}-{}-{unique}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn include_cannot_escape_base_directory() {
    let dir = temp_dir("escape");
    let base = dir.join("base");
    fs::create_dir_all(&base).unwrap();
    fs::write(
        dir.join("secret.xml"),
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Secret"><AlwaysSuccess/></BehaviorTree></root>"#,
    )
    .unwrap();
    let root_xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <include path="../secret.xml"/>
  <BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree>
</root>"#;
    let result = XmlLoader::with_base_dir(&base).load(root_xml);
    let err = result.expect_err("include escaping the base directory must be rejected");
    let msg = err.to_string();
    assert!(
        msg.contains("escape") || msg.contains("base directory"),
        "unexpected error: {msg}"
    );
    let _ = fs::remove_dir_all(&dir);
}

struct DeepIncludeResolver {
    depth: usize,
}

impl IncludeResolver for DeepIncludeResolver {
    fn resolve(
        &self,
        path: &str,
        _base_dir: Option<&std::path::Path>,
    ) -> Result<ResolvedInclude, LoaderError> {
        let index: usize = path.trim_start_matches('n').parse().unwrap_or(0);
        if index >= self.depth {
            return Ok(ResolvedInclude {
                canonical_id: path.to_string(),
                xml: r#"<root PLAYACT_format="1"><BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree></root>"#.to_string(),
                base_dir: None,
            });
        }
        Ok(ResolvedInclude {
            canonical_id: path.to_string(),
            xml: format!(
                r#"<root PLAYACT_format="1"><include path="n{}"/></root>"#,
                index + 1
            ),
            base_dir: None,
        })
    }
}

#[test]
fn include_nesting_is_bounded() {
    let loader = XmlLoader::new().with_include_resolver(DeepIncludeResolver { depth: 80 });
    let root_xml = r#"<root PLAYACT_format="1"><include path="n0"/></root>"#;
    let err = loader
        .load(root_xml)
        .expect_err("excessive include nesting must be rejected");
    let msg = err.to_string();
    assert!(
        msg.contains("depth") || msg.contains("nesting"),
        "unexpected error: {msg}"
    );
}

fn subtree_chain(depth: usize) -> String {
    let mut xml = String::from(r#"<root PLAYACT_format="1" main_tree_to_execute="Main">"#);
    xml.push_str(r#"<BehaviorTree ID="T0"><AlwaysSuccess/></BehaviorTree>"#);
    for index in 1..depth {
        xml.push_str(&format!(
            r#"<BehaviorTree ID="T{index}"><SubTree ID="T{}"/></BehaviorTree>"#,
            index - 1
        ));
    }
    xml.push_str(&format!(
        r#"<BehaviorTree ID="Main"><SubTree ID="T{}"/></BehaviorTree></root>"#,
        depth - 1
    ));
    xml
}

#[test]
fn subtree_expansion_depth_is_bounded() {
    let xml = subtree_chain(300);
    let err = XmlLoader::new()
        .load(&xml)
        .expect_err("excessive subtree nesting depth must be rejected");
    let msg = err.to_string();
    assert!(
        msg.contains("depth") || msg.contains("nesting"),
        "unexpected error: {msg}"
    );
}

#[test]
fn subtree_expansion_size_is_bounded() {
    let mut xml = String::from(r#"<root PLAYACT_format="1" main_tree_to_execute="Main">"#);
    xml.push_str(r#"<BehaviorTree ID="T0"><AlwaysSuccess/></BehaviorTree>"#);
    for index in 1..=16 {
        xml.push_str(&format!(
            r#"<BehaviorTree ID="T{index}"><Sequence><SubTree ID="T{}"/><SubTree ID="T{}"/></Sequence></BehaviorTree>"#,
            index - 1,
            index - 1
        ));
    }
    xml.push_str(r#"<BehaviorTree ID="Main"><SubTree ID="T16"/></BehaviorTree></root>"#);
    let err = XmlLoader::new()
        .load(&xml)
        .expect_err("exponential subtree expansion must be bounded");
    let msg = err.to_string();
    assert!(
        msg.contains("expansion") || msg.contains("too many") || msg.contains("limit"),
        "unexpected error: {msg}"
    );
}

#[test]
fn xml_writer_preserves_attribute_whitespace_and_rejects_invalid_chars() {
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("SetBlackboard").with_port("value", "a\nb\tc\rd"),
    );
    let xml = write_xml(&def).unwrap();
    let loaded = XmlLoader::new().load(&xml).unwrap();
    assert_eq!(loaded.root.ports[0].value, "a\nb\tc\rd");

    let invalid = TreeDefinition::new(
        "Main",
        NodeDef::new("SetBlackboard").with_port("value", "bad\0char"),
    );
    let err = XmlWriter::new().write(&invalid).unwrap_err();
    assert!(
        err.to_string().contains("character") || err.to_string().contains("invalid"),
        "unexpected error: {err}"
    );
}

#[test]
fn xml_writer_rejects_reserved_ports_and_invalid_ids() {
    let reserved = TreeDefinition::new(
        "Main",
        NodeDef::new("AlwaysSuccess").with_port("name", "lost"),
    );
    assert!(XmlWriter::new().write(&reserved).is_err());

    let empty_id = TreeDefinition::new("", NodeDef::new("AlwaysSuccess"));
    assert!(XmlWriter::new().write(&empty_id).is_err());
}

#[test]
fn xml_loader_ignores_xml_namespace_attributes_and_rejects_duplicate_local_attrs() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main"><AlwaysSuccess xml:space="preserve"/></BehaviorTree>
</root>"#;
    let def = XmlLoader::new().load(xml).unwrap();
    assert!(def.root.ports.is_empty(), "{:?}", def.root.ports);

    let dup = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <AlwaysSuccess xmlns:a="urn:a" xmlns:b="urn:b" a:x="1" b:x="2"/>
  </BehaviorTree>
</root>"#;
    assert!(
        XmlLoader::new().load(dup).is_err(),
        "duplicate local attribute names must be rejected"
    );
}

#[test]
fn anonymous_tree_ids_avoid_explicit_collisions() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="BehaviorTree_0">
  <BehaviorTree ID="BehaviorTree_0"><AlwaysSuccess/></BehaviorTree>
  <BehaviorTree><AlwaysFailure/></BehaviorTree>
</root>"#;
    let document = XmlLoader::new()
        .with_anonymous_trees()
        .load_document(xml)
        .unwrap();
    assert_eq!(document.main.id, "BehaviorTree_0");
    assert_eq!(document.subtrees.len(), 1);
    assert_ne!(document.subtrees[0].id, "BehaviorTree_0");
}

#[test]
fn load_document_does_not_clone_global_models_into_every_subtree() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main"><SubTree ID="Sub"/></BehaviorTree>
  <BehaviorTree ID="Sub"><AlwaysSuccess/></BehaviorTree>
  <TreeNodesModel>
    <Action ID="Unrelated"/>
    <SubTree ID="Sub"><input_port name="p"/></SubTree>
  </TreeNodesModel>
</root>"#;
    let document = XmlLoader::new().load_document(xml).unwrap();
    assert_eq!(document.main.models.len(), 2);
    let sub = document.subtrees.iter().find(|d| d.id == "Sub").unwrap();
    assert!(
        sub.models.iter().all(|model| model.id == "Sub"),
        "subtree should only carry its own model, got {:?}",
        sub.models.iter().map(|m| &m.id).collect::<Vec<_>>()
    );
}

#[test]
fn deep_xml_elements_are_rejected() {
    let depth = 300;
    let mut xml = String::from(
        r#"<root PLAYACT_format="1" main_tree_to_execute="Main"><BehaviorTree ID="Main">"#,
    );
    for _ in 0..depth {
        xml.push_str("<Sequence>");
    }
    xml.push_str("<AlwaysSuccess/>");
    for _ in 0..depth {
        xml.push_str("</Sequence>");
    }
    xml.push_str("</BehaviorTree></root>");
    let err = XmlLoader::new()
        .load(&xml)
        .expect_err("excessive XML nesting must be rejected");
    assert!(
        err.to_string().contains("depth"),
        "unexpected error: {err}"
    );
}

