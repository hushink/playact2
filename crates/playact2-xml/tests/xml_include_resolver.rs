use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use playact2::*;
use playact2_xml::{IncludeResolver, ResolvedInclude, XmlLoader};

#[derive(Clone)]
struct MemoryResolver {
    docs: Arc<HashMap<(Option<PathBuf>, String), ResolvedInclude>>,
    calls: Arc<Mutex<Vec<(String, Option<PathBuf>)>>>,
}

impl MemoryResolver {
    fn new(
        docs: Vec<((Option<&str>, &str), ResolvedInclude)>,
    ) -> (Self, Arc<Mutex<Vec<(String, Option<PathBuf>)>>>) {
        let docs = docs
            .into_iter()
            .map(|((base, path), doc)| ((base.map(PathBuf::from), path.to_string()), doc))
            .collect();
        let calls = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                docs: Arc::new(docs),
                calls: Arc::clone(&calls),
            },
            calls,
        )
    }
}

impl IncludeResolver for MemoryResolver {
    fn resolve(&self, path: &str, base_dir: Option<&Path>) -> Result<ResolvedInclude, LoaderError> {
        self.calls
            .lock()
            .unwrap()
            .push((path.to_string(), base_dir.map(Path::to_path_buf)));
        self.docs
            .get(&(base_dir.map(Path::to_path_buf), path.to_string()))
            .cloned()
            .ok_or_else(|| {
                LoaderError::new(format!(
                    "memory resolver could not find '{path}' under {base_dir:?}"
                ))
            })
    }
}

struct RejectResolver;

impl IncludeResolver for RejectResolver {
    fn resolve(
        &self,
        path: &str,
        _base_dir: Option<&Path>,
    ) -> Result<ResolvedInclude, LoaderError> {
        Err(LoaderError::new(format!("remote unavailable: {path}")))
    }
}

fn grand_doc() -> ResolvedInclude {
    ResolvedInclude {
        canonical_id: "remote://grand".into(),
        xml: r#"
<root PLAYACT_format="1">
  <include path="remote/child.xml" />
  <BehaviorTree ID="Grand">
    <AlwaysSuccess />
  </BehaviorTree>
</root>
"#
        .into(),
        base_dir: None,
    }
}

#[test]
fn custom_resolver_resolves_nested_includes_and_tracks_canonical_ids() {
    let child = ResolvedInclude {
        canonical_id: "remote://child".into(),
        xml: r#"
<root PLAYACT_format="1">
  <include path="grand.xml" />
  <BehaviorTree ID="Child">
    <Sequence>
      <AlwaysSuccess />
      <SubTree ID="Grand" />
    </Sequence>
  </BehaviorTree>
</root>
"#
        .into(),
        base_dir: Some(PathBuf::from("remote")),
    };
    let (resolver, calls) = MemoryResolver::new(vec![
        ((None, "remote/child.xml"), child),
        ((Some("remote"), "grand.xml"), grand_doc()),
    ]);
    let loader = XmlLoader::new().with_include_resolver(resolver);

    let main = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <include path="remote/child.xml" />
  <BehaviorTree ID="Main">
    <SubTree ID="Child" />
  </BehaviorTree>
</root>
"#;
    let def = loader.clone().load(main).unwrap();
    assert_eq!(def.id, "Main");

    let recorded = calls.lock().unwrap().clone();
    assert_eq!(
        recorded,
        vec![
            ("remote/child.xml".to_string(), None),
            ("grand.xml".to_string(), Some(PathBuf::from("remote"))),
            ("remote/child.xml".to_string(), None),
        ]
    );

    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn custom_resolver_errors_are_propagated() {
    let loader = XmlLoader::new().with_include_resolver(RejectResolver);
    let main = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <include path="missing.xml" />
  <BehaviorTree ID="Main">
    <AlwaysSuccess />
  </BehaviorTree>
</root>
"#;
    let err = loader.load(main).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("remote unavailable") && msg.contains("missing.xml"),
        "{msg}"
    );
}

#[test]
fn custom_resolver_is_used_by_load_models() {
    let remote_models = ResolvedInclude {
        canonical_id: "remote://models".into(),
        xml: r#"
<root PLAYACT_format="1">
  <TreeNodesModel>
    <Action ID="RemoteAction" />
  </TreeNodesModel>
</root>
"#
        .into(),
        base_dir: None,
    };
    let (resolver, _calls) = MemoryResolver::new(vec![((None, "models.xml"), remote_models)]);
    let loader = XmlLoader::new().with_include_resolver(resolver);
    let xml = r#"
<root PLAYACT_format="1">
  <include path="models.xml" />
  <TreeNodesModel>
    <Condition ID="LocalCondition" />
  </TreeNodesModel>
</root>
"#;
    let models = loader.load_models(xml).unwrap();
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, vec!["RemoteAction", "LocalCondition"]);
}
