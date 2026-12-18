mod common;

use common::StubContext;
use playact2::*;

#[derive(Debug, Clone, PartialEq)]
struct Meters(f64);

impl PortValue for Meters {
    fn from_port_str(text: &str) -> Result<Self, String> {
        text.parse::<f64>()
            .map(Meters)
            .map_err(|err| err.to_string())
    }

    fn to_port_str(&self) -> Result<String, String> {
        Ok(self.0.to_string())
    }
}

#[derive(BTNode)]
#[node(name = "MoveMeters", kind = "action")]
struct MoveMeters {
    #[port(input, convertible)]
    distance: Input<Meters>,
}

impl Node for MoveMeters {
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
#[node(name = "RequireInt", kind = "condition")]
struct RequireInt {
    #[port(input)]
    value: Input<u32>,
}

impl Node for RequireInt {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        match self.value.get(ctx)? {
            42 => Ok(Status::Success),
            _ => Ok(Status::Failure),
        }
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

#[test]
fn input_reads_string_blackboard_entries_as_builtin_ports() {
    let mut ctx = StubContext::new();
    ctx.blackboard
        .set(&Key::<String>::new("count"), "42".to_string())
        .unwrap();
    ctx.blackboard
        .set(&Key::<String>::new("ratio"), "2.5".to_string())
        .unwrap();
    ctx.blackboard
        .set(&Key::<String>::new("flag"), "TRUE".to_string())
        .unwrap();
    ctx.blackboard
        .set(&Key::<String>::new("signed"), "-7".to_string())
        .unwrap();

    let count = Input::<u32>::new(Key::new("count"));
    assert_eq!(count.get(&ctx).unwrap(), 42);
    assert_eq!(count.get_optional(&ctx).unwrap(), Some(42));
    assert_eq!(Input::<f64>::new(Key::new("ratio")).get(&ctx).unwrap(), 2.5);
    assert!(Input::<bool>::new(Key::new("flag")).get(&ctx).unwrap());
    assert_eq!(Input::<i64>::new(Key::new("signed")).get(&ctx).unwrap(), -7);
}

#[test]
fn input_reports_parse_failure_for_unparsable_string_entries() {
    let mut ctx = StubContext::new();
    ctx.blackboard
        .set(&Key::<String>::new("count"), "not-a-number".to_string())
        .unwrap();
    let err = Input::<u32>::new(Key::new("count")).get(&ctx).unwrap_err();
    match err {
        Error::Port(PortError::ParseFailed { port, .. }) => assert_eq!(port, "count"),
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn input_does_not_convert_between_strongly_typed_values() {
    let mut ctx = StubContext::new();
    ctx.blackboard.set(&Key::<u32>::new("count"), 1).unwrap();
    assert!(matches!(
        Input::<f64>::new(Key::new("count")).get(&ctx),
        Err(Error::Blackboard(BlackboardError::TypeMismatch { .. }))
    ));
}

#[test]
fn custom_port_value_conversion_via_parser() {
    let mut ctx = StubContext::new();
    ctx.blackboard
        .set(&Key::<String>::new("distance"), "3.5".to_string())
        .unwrap();

    let with_parser = Input::<Meters>::new(Key::new("distance")).with_parser(Meters::from_port_str);
    assert_eq!(with_parser.get(&ctx).unwrap(), Meters(3.5));

    let without_parser = Input::<Meters>::new(Key::new("distance"));
    assert!(matches!(
        without_parser.get(&ctx),
        Err(Error::Blackboard(BlackboardError::TypeMismatch { .. }))
    ));
}

#[test]
fn macro_convertible_port_converts_string_entries() {
    let mut ctx = StubContext::new();
    ctx.blackboard
        .set(&Key::<String>::new("distance"), "4.25".to_string())
        .unwrap();
    let node = MoveMeters::default();
    assert_eq!(node.distance.get(&ctx).unwrap(), Meters(4.25));
}

#[test]
fn set_blackboard_string_is_readable_by_typed_input_in_a_tree() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.register_ports::<RequireInt>().unwrap();

    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence")
            .with_child(
                NodeDef::new("SetBlackboard")
                    .with_port("output_key", "value")
                    .with_port("value", "42"),
            )
            .with_child(NodeDef::new("RequireInt").with_port("value", "{value}")),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("value")).unwrap(),
        Some("42".to_string())
    );
}
