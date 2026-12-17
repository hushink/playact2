use std::any::TypeId;

use playact2::*;

#[derive(Debug, Clone, PartialEq)]
struct Distance(f64);

impl PortValue for Distance {
    fn from_port_str(text: &str) -> Result<Self, String> {
        text.trim_end_matches('m')
            .parse::<f64>()
            .map(Distance)
            .map_err(|err| err.to_string())
    }

    fn to_port_str(&self) -> Result<String, String> {
        Ok(format!("{}m", self.0))
    }
}

#[derive(BTNode)]
#[node(name = "MoveTo", kind = "action", description = "moves a robot")]
struct MoveTo {
    #[port(input, description = "target id")]
    target: Input<u32>,
    #[port(output, required = false, description = "reached")]
    reached: Output<bool>,
    #[port(inout, default = "5")]
    counter: InOut<i32>,
    #[port(input, convertible, description = "distance")]
    distance: Input<Distance>,
    label: String,
}

impl Node for MoveTo {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let target = self.target.get(ctx)?;
        let mut counter = self.counter.get(ctx)?;
        let distance = self.distance.get(ctx)?;
        counter += target as i32;
        self.counter.set(ctx, counter)?;
        self.reached.set(ctx, distance.0 > 0.0)?;
        self.label.push('!');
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
#[node(kind = "condition")]
struct Ready {}

impl Node for Ready {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

#[test]
fn derive_generates_manifest_with_ports() {
    let manifest = MoveTo::MANIFEST;
    assert_eq!(manifest.name, "MoveTo");
    assert_eq!(manifest.kind, NodeKind::Action);
    assert_eq!(manifest.description, "moves a robot");
    assert_eq!(manifest.ports.len(), 4);
    assert!(manifest.port("label").is_none());

    let target = manifest.port("target").expect("target port");
    assert_eq!(target.direction, PortDirection::Input);
    assert_eq!(target.type_id, TypeId::of::<u32>());
    assert!(target.type_name().contains("u32"));
    assert!(target.required);
    assert_eq!(target.description, "target id");
    assert!(target.parse.is_some());
    assert!(target.format.is_some());

    let reached = manifest.port("reached").expect("reached port");
    assert_eq!(reached.direction, PortDirection::Output);
    assert!(!reached.required);
    assert_eq!(reached.description, "reached");
    assert!(reached.parse.is_some());

    let counter = manifest.port("counter").expect("counter port");
    assert_eq!(counter.direction, PortDirection::InOut);
    assert_eq!(counter.default_value, Some("5"));
    assert!(counter.required);
    assert!(counter.parse.is_some());

    let distance = manifest.port("distance").expect("distance port");
    assert_eq!(distance.direction, PortDirection::Input);
    assert_eq!(distance.type_id, TypeId::of::<Distance>());
    assert!(distance.parse.is_some());
    assert!(distance.format.is_some());
}

#[test]
fn derive_generates_default_with_logical_keys_and_metadata() {
    let node = MoveTo::default();
    assert!(node.label.is_empty());
    let manifest = MoveTo::MANIFEST;
    let parse = manifest.port("counter").unwrap().parse.unwrap();
    assert_eq!(parse("5").unwrap().downcast_ref::<i32>(), Some(&5i32));
}

#[test]
fn derived_node_runs_in_tree_with_defaults() {
    let mut tree = TreeBuilder::new()
        .build(node(MoveTo::default()).named("move"))
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<u32>::new("target"), 3)
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<Distance>::new("distance"), Distance(2.5))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("counter")).unwrap(),
        Some(8)
    );
    assert_eq!(
        tree.blackboard().get(&Key::<bool>::new("reached")).unwrap(),
        Some(true)
    );
}

#[test]
fn derived_node_registers_in_factory() {
    let mut factory = Factory::new();
    factory.register::<MoveTo>().unwrap();
    let manifest = factory.manifest("MoveTo").expect("registered manifest");
    assert_eq!(manifest.name, "MoveTo");
    assert_eq!(manifest.kind, NodeKind::Action);
    assert_eq!(manifest.ports.len(), 4);
    assert_eq!(factory.build("MoveTo").unwrap().kind(), NodeKind::Action);
}

#[test]
fn default_name_is_struct_ident_and_description_is_optional() {
    assert_eq!(Ready::MANIFEST.name, "Ready");
    assert_eq!(Ready::MANIFEST.kind, NodeKind::Condition);
    assert!(Ready::MANIFEST.ports.is_empty());
    assert_eq!(Ready::MANIFEST.description, "");
    let factory_manifest = Ready::MANIFEST;
    assert_eq!(factory_manifest.name, "Ready");
}
