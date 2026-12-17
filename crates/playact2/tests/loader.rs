use playact2::*;

struct MockLoader;

impl TreeLoader for MockLoader {
    type Source = str;

    fn load(&self, source: &str) -> Result<TreeDefinition, LoaderError> {
        if source == "ok" {
            let child = NodeDef::new("MoveTo")
                .with_instance_name("move")
                .with_port("target", "goal");
            let root = NodeDef::new("Sequence").with_child(child);
            Ok(TreeDefinition::new("MainTree", root))
        } else {
            Err(LoaderError::new("unknown source"))
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Meters(f64);

impl PortValue for Meters {
    fn from_port_str(text: &str) -> Result<Self, String> {
        text.trim_end_matches('m')
            .parse::<f64>()
            .map(Meters)
            .map_err(|err| err.to_string())
    }

    fn to_port_str(&self) -> Result<String, String> {
        Ok(format!("{}m", self.0))
    }
}

#[test]
fn loader_produces_format_agnostic_tree_definition() {
    let loader = MockLoader;
    let def = loader.load("ok").unwrap();
    assert_eq!(def.id, "MainTree");
    assert_eq!(
        def.root.kind,
        NodeDefKind::Node {
            registration_name: "Sequence".into()
        }
    );
    assert_eq!(def.root.children.len(), 1);

    let child = &def.root.children[0];
    assert_eq!(child.instance_name.as_deref(), Some("move"));
    assert_eq!(
        child.ports,
        vec![PortValueDef {
            port: "target".into(),
            value: "goal".into()
        }]
    );
}

#[test]
fn loader_errors_convert_to_unified_error() {
    let loader = MockLoader;
    let err = loader.load("bad").unwrap_err();
    assert_eq!(err.to_string(), "unknown source");
    let unified: Error = err.into();
    assert!(matches!(unified, Error::Loader(_)));
}

#[test]
fn subtree_reference_is_representable() {
    let subtree = NodeDef::subtree_ref("SubTree");
    assert_eq!(
        subtree.kind,
        NodeDefKind::SubTreeRef {
            tree_id: "SubTree".into()
        }
    );
}

#[test]
fn custom_port_value_round_trips() {
    assert_eq!(Meters::from_port_str("2.5m").unwrap(), Meters(2.5));
    assert_eq!(Meters(2.5).to_port_str().unwrap(), "2.5m");
    assert!(Meters::from_port_str("bad").is_err());
}

static METERS_PORTS: &[PortManifest] = &[PortManifest::convertible::<Meters>(
    "distance",
    PortDirection::Input,
)];

#[test]
fn tree_definition_ports_can_use_manifest_converter() {
    let manifest = NodeManifestInfo::new("MoveTo", NodeKind::Action, METERS_PORTS);
    let port = manifest.port("distance").unwrap();
    let parse = port.parse.expect("parse fn");
    let format = port.format.expect("format fn");
    let parsed = parse("3m").unwrap();
    assert_eq!(parsed.downcast_ref::<Meters>(), Some(&Meters(3.0)));
    assert_eq!(format(&Meters(3.0)).unwrap(), "3m");
}
