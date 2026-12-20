mod common;

use common::StubContext;
use playact2::*;

#[derive(Debug, Clone, PartialEq)]
struct Pose {
    x: f64,
}

#[derive(BTNode)]
#[node(name = "DefaultPorts", kind = "action")]
struct DefaultPorts {
    #[port(input, default = "{point}")]
    point_b: Input<u32>,
    #[port(input, default = "{=}")]
    point_d: Input<u32>,
    #[port(input, default = "{goal}")]
    pose: Input<Pose>,
    #[port(inout, default = "{shared}")]
    shared: InOut<i32>,
    #[port(output, required = false)]
    out: Output<u32>,
}

impl Node for DefaultPorts {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let point_b = self.point_b.get(ctx)?;
        let point_d = self.point_d.get(ctx)?;
        let pose = self.pose.get(ctx)?;
        let mut shared = self.shared.get(ctx)?;
        shared += 1;
        self.shared.set(ctx, shared)?;
        self.out.set(ctx, point_b + point_d + pose.x as u32)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

const MANUAL_PORTS: &[PortManifest] =
    &[PortManifest::convertible::<u32>("value", PortDirection::Input).default_value("{math}")];

const MANUAL_MANIFEST: NodeManifestInfo =
    NodeManifestInfo::new("Manual", NodeKind::Action, MANUAL_PORTS);

#[test]
fn manifest_exposes_pointer_defaults_and_accepts_omitted_ports() {
    let manifest = DefaultPorts::MANIFEST;
    assert_eq!(
        manifest.port("point_b").unwrap().default_value,
        Some("{point}")
    );
    assert_eq!(manifest.port("point_d").unwrap().default_value, Some("{=}"));
    assert_eq!(manifest.port("pose").unwrap().default_value, Some("{goal}"));
    assert!(manifest.port("pose").unwrap().parse.is_none());

    let node =
        DefaultPorts::from_port_values(&[]).expect("pointer defaults satisfy required ports");
    assert_eq!(node.point_b.key().name(), "point");
    assert_eq!(node.point_d.key().name(), "point_d");
    assert_eq!(node.pose.key().name(), "goal");
    assert_eq!(node.shared.key().name(), "shared");
    assert!(node.point_b.default_value().is_none());
}

#[test]
fn pointer_defaults_read_blackboard_keys_at_runtime() {
    let mut node = DefaultPorts::from_port_values(&[]).unwrap();
    let mut ctx = StubContext::new();
    ctx.blackboard.set(&Key::<u32>::new("point_b"), 99).unwrap();
    ctx.blackboard.set(&Key::<u32>::new("point"), 7).unwrap();
    ctx.blackboard.set(&Key::<u32>::new("point_d"), 8).unwrap();
    ctx.blackboard
        .set(&Key::<Pose>::new("goal"), Pose { x: 2.0 })
        .unwrap();
    ctx.blackboard.set(&Key::<i32>::new("shared"), 10).unwrap();

    assert_eq!(node.tick(&mut ctx).unwrap(), Status::Success);
    assert_eq!(
        ctx.blackboard.get(&Key::<u32>::new("out")).unwrap(),
        Some(17)
    );
    assert_eq!(
        ctx.blackboard.get(&Key::<i32>::new("shared")).unwrap(),
        Some(11)
    );
}

#[test]
fn pointer_default_missing_key_reports_missing_value() {
    let mut node = DefaultPorts::from_port_values(&[]).unwrap();
    let mut ctx = StubContext::new();
    ctx.blackboard.set(&Key::<u32>::new("point_b"), 99).unwrap();
    ctx.blackboard.set(&Key::<u32>::new("point_d"), 8).unwrap();
    ctx.blackboard
        .set(&Key::<Pose>::new("goal"), Pose { x: 2.0 })
        .unwrap();
    ctx.blackboard.set(&Key::<i32>::new("shared"), 10).unwrap();

    let err = node.tick(&mut ctx).unwrap_err();
    assert!(err.to_string().contains("point"), "{err}");
}

#[test]
fn explicit_ports_override_pointer_defaults() {
    let mut node = DefaultPorts::from_port_values(&[
        port("point_b", "5"),
        port("point_d", "{alt_d}"),
        port("pose", "{other_goal}"),
        port("shared", "{shared}"),
        port("out", "{result}"),
    ])
    .unwrap();
    let mut ctx = StubContext::new();
    ctx.blackboard.set(&Key::<u32>::new("point"), 7).unwrap();
    ctx.blackboard.set(&Key::<u32>::new("alt_d"), 8).unwrap();
    ctx.blackboard
        .set(&Key::<Pose>::new("other_goal"), Pose { x: 2.0 })
        .unwrap();
    ctx.blackboard.set(&Key::<i32>::new("shared"), 10).unwrap();

    assert_eq!(node.tick(&mut ctx).unwrap(), Status::Success);
    assert_eq!(
        ctx.blackboard.get(&Key::<u32>::new("result")).unwrap(),
        Some(15)
    );
}

#[test]
fn configure_input_applies_manifest_pointer_default_when_omitted() {
    let mut input = Input::<u32>::new(Key::new("value"));
    configure_input(&mut input, MANUAL_MANIFEST, &[], "value").unwrap();
    let mut ctx = StubContext::new();
    ctx.blackboard.set(&Key::<u32>::new("value"), 99).unwrap();
    ctx.blackboard.set(&Key::<u32>::new("math"), 42).unwrap();
    assert_eq!(input.get(&ctx).unwrap(), 42);

    let mut missing = Input::<u32>::new(Key::new("value"));
    configure_input(&mut missing, MANUAL_MANIFEST, &[], "value").unwrap();
    let err = missing.get(&StubContext::new()).unwrap_err();
    assert!(
        matches!(err, Error::Port(PortError::MissingValue { ref port }) if port == "math"),
        "unexpected error: {err:?}"
    );
}

#[test]
fn configure_input_explicit_literal_overrides_manifest_pointer_default() {
    let mut input = Input::<u32>::new(Key::new("value"));
    configure_input(&mut input, MANUAL_MANIFEST, &[port("value", "9")], "value").unwrap();
    let mut ctx = StubContext::new();
    ctx.blackboard.set(&Key::<u32>::new("math"), 42).unwrap();
    assert_eq!(input.get(&ctx).unwrap(), 9);
}

#[derive(BTNode)]
#[node(name = "RootDefaultPorts", kind = "action")]
struct RootDefaultPorts {
    #[port(input, default = "{@global_point}")]
    point: Input<u32>,
}

impl Node for RootDefaultPorts {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.point.get(ctx)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn pointer_default_with_root_prefix_uses_canonical_key() {
    let node = RootDefaultPorts::from_port_values(&[]).unwrap();
    assert_eq!(node.point.key().name(), "global_point");
}

fn port(name: &str, value: &str) -> PortValueDef {
    PortValueDef {
        port: name.to_string(),
        value: value.to_string(),
    }
}
