use std::any::TypeId;

use playact2::*;

static PORTS: &[PortManifest] = &[
    PortManifest::new::<u32>("count", PortDirection::Input).description("how many"),
    PortManifest::convertible::<f64>("speed", PortDirection::Output)
        .required(false)
        .default_value("1.5"),
    PortManifest::new::<String>("label", PortDirection::InOut),
];

struct MockAction {
    kind: NodeKind,
}

impl Default for MockAction {
    fn default() -> Self {
        Self {
            kind: NodeKind::Action,
        }
    }
}

impl Node for MockAction {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        self.kind
    }
}

impl NodeManifest for MockAction {
    const MANIFEST: NodeManifestInfo =
        NodeManifestInfo::new("MockAction", NodeKind::Action, PORTS).description("mock action");
}

struct ReplacementCondition;

impl Default for ReplacementCondition {
    fn default() -> Self {
        Self
    }
}

impl Node for ReplacementCondition {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Failure)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

impl NodeManifest for ReplacementCondition {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "MockAction",
        NodeKind::Condition,
        &[PortManifest::new::<bool>("ready", PortDirection::Input)],
    );
}

#[test]
fn port_manifest_metadata_is_preserved() {
    let count = &PORTS[0];
    assert_eq!(count.name, "count");
    assert_eq!(count.direction, PortDirection::Input);
    assert_eq!(count.type_id, TypeId::of::<u32>());
    assert!(count.type_name().contains("u32"));
    assert!(count.required);
    assert_eq!(count.default_value, None);
    assert_eq!(count.description, "how many");
    assert!(count.parse.is_none());
    assert!(count.format.is_none());

    let speed = &PORTS[1];
    assert_eq!(speed.direction, PortDirection::Output);
    assert!(!speed.required);
    assert_eq!(speed.default_value, Some("1.5"));
    assert!(speed.parse.is_some());
    assert!(speed.format.is_some());

    let label = &PORTS[2];
    assert_eq!(label.direction, PortDirection::InOut);
    assert!(label.parse.is_none());
}

#[test]
fn convertible_port_manifest_parses_and_formats() {
    let speed = PORTS[1];
    let parse = speed.parse.expect("parse fn");
    let format = speed.format.expect("format fn");

    let parsed = parse("2.5").unwrap();
    assert_eq!(parsed.downcast_ref::<f64>(), Some(&2.5));
    assert_eq!(format(&2.5f64).unwrap(), "2.5");

    assert!(parse("not-a-number").is_err());
    assert!(format(&7u32).is_err());
}

#[test]
fn node_manifest_lookup_by_port_name() {
    assert!(MockAction::MANIFEST.port("count").is_some());
    assert!(MockAction::MANIFEST.port("speed").is_some());
    assert!(MockAction::MANIFEST.port("missing").is_none());
    assert_eq!(MockAction::MANIFEST.description, "mock action");
    assert_eq!(MockAction::MANIFEST.kind, NodeKind::Action);
}

#[test]
fn factory_register_and_build_typed_node() {
    let mut factory = Factory::new();
    factory.register::<MockAction>().unwrap();
    assert!(factory.contains("MockAction"));
    let manifest = factory.manifest("MockAction").expect("manifest");
    assert_eq!(manifest.kind, NodeKind::Action);
    assert_eq!(manifest.ports.len(), 3);

    let node = factory.build("MockAction").unwrap();
    assert_eq!(node.kind(), NodeKind::Action);
}

#[test]
fn factory_duplicate_registration_errors_by_default() {
    let mut factory = Factory::new();
    factory.register::<MockAction>().unwrap();
    let err = factory.register::<MockAction>().unwrap_err();
    assert_eq!(
        err,
        RegistryError::DuplicateName {
            name: "MockAction".into()
        }
    );
}

#[test]
fn factory_explicit_replace_overrides_manifest_and_builder() {
    let mut factory = Factory::new();
    factory.register::<MockAction>().unwrap();
    factory
        .register_with::<ReplacementCondition>(RegisterOptions {
            allow_replace: true,
        })
        .unwrap();

    let manifest = factory.manifest("MockAction").unwrap();
    assert_eq!(manifest.kind, NodeKind::Condition);
    assert!(manifest.port("ready").is_some());
    assert_eq!(
        factory.build("MockAction").unwrap().kind(),
        NodeKind::Condition
    );
}

static BUILT_PORTS: &[PortManifest] = &[PortManifest::new::<u32>("count", PortDirection::Input)];

fn build_err(factory: &Factory, name: &str) -> Error {
    match factory.build(name) {
        Ok(_) => panic!("expected build to fail for {name}"),
        Err(err) => err,
    }
}

#[test]
fn factory_register_builder_and_replace() {
    let mut factory = Factory::new();
    let manifest = NodeManifestInfo::new("Built", NodeKind::Action, BUILT_PORTS);
    factory
        .register_builder(manifest, || {
            Ok(Box::new(MockAction {
                kind: NodeKind::Action,
            }) as Box<dyn Node>)
        })
        .unwrap();
    assert_eq!(factory.build("Built").unwrap().kind(), NodeKind::Action);

    // Duplicate names fail by default
    let err = factory
        .register_builder(manifest, || Ok(Box::new(ReplacementCondition)))
        .unwrap_err();
    assert_eq!(
        err,
        RegistryError::DuplicateName {
            name: "Built".into()
        }
    );

    // Explicit replacement
    factory
        .register_builder_with(
            manifest,
            || Ok(Box::new(ReplacementCondition)),
            RegisterOptions {
                allow_replace: true,
            },
        )
        .unwrap();
    assert_eq!(factory.build("Built").unwrap().kind(), NodeKind::Condition);
}

#[test]
fn factory_unknown_node_returns_error() {
    let factory = Factory::new();
    let err = build_err(&factory, "Nope");
    assert!(matches!(
        err,
        Error::Registry(RegistryError::UnknownNode { name }) if name == "Nope"
    ));
    assert!(factory.manifest("Nope").is_none());
    assert!(!factory.contains("Nope"));
}

#[test]
fn register_builder_can_propagate_build_errors() {
    let mut factory = Factory::new();
    let manifest = NodeManifestInfo::new("Broken", NodeKind::Action, &[]);
    factory
        .register_builder(manifest, || {
            Err(Error::from(BuildError::new("cannot build")))
        })
        .unwrap();
    let err = build_err(&factory, "Broken");
    assert!(matches!(err, Error::Build(_)));
    assert_eq!(err.to_string(), "cannot build");
}
