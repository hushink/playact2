use std::marker::PhantomData;

use playact2::*;

#[derive(BTNode)]
#[node(name = "GenericNode", kind = "action")]
struct GenericNode<T> {
    #[port(input)]
    value: Input<u32>,
    #[port(output)]
    out: Output<u32>,
    marker: PhantomData<T>,
}

impl<T: Send + 'static> Node for GenericNode<T> {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let value = self.value.get(ctx).map_err(|err| NodeError::new(err.to_string()))?;
        self.out
            .set(ctx, value + 1)
            .map_err(|err| NodeError::new(err.to_string()))?;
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
fn derive_supports_generic_structs() {
    let mut factory = Factory::new();
    factory.register_ports::<GenericNode<u8>>().unwrap();
    let built = factory
        .build_with_ports(
            "GenericNode",
            &[
                PortValueDef {
                    port: "value".into(),
                    value: "5".into(),
                },
                PortValueDef {
                    port: "out".into(),
                    value: "{result}".into(),
                },
            ],
        )
        .unwrap();
    let mut tree2 = TreeBuilder::new()
        .build(NodeBuilder::from_boxed(built, "g".into()))
        .unwrap();
    assert_eq!(tree2.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree2.blackboard().get(&Key::<u32>::new("result")).unwrap(),
        Some(6)
    );
}

#[derive(BTNode)]
#[node(name = "RawIdent", kind = "action")]
struct RawIdentNode {
    #[port(input)]
    r#type: Input<String>,
}

impl Node for RawIdentNode {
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

#[test]
fn derive_unraws_rust_identifiers_for_port_names() {
    assert!(RawIdentNode::MANIFEST.port("type").is_some());
    assert!(RawIdentNode::MANIFEST.port("r#type").is_none());
}

#[derive(Clone, Debug, PartialEq)]
struct RejectingPort;

impl PortValue for RejectingPort {
    fn from_port_str(_text: &str) -> Result<Self, String> {
        Err("RejectingPort rejects all text".into())
    }

    fn to_port_str(&self) -> Result<String, String> {
        Ok("rejected".into())
    }
}

#[derive(BTNode)]
#[node(name = "BadDefault", kind = "action")]
struct BadDefaultNode {
    #[port(input, default = "nope")]
    value: Input<RejectingPort>,
}

impl Node for BadDefaultNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        match self.value.get(ctx) {
            Ok(_) => Ok(Status::Success),
            Err(err) => Err(NodeError::new(err.to_string())),
        }
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn custom_default_parse_error_is_reported_at_runtime_without_panic() {
    let node_instance = BadDefaultNode::default();
    let mut tree = TreeBuilder::new().build(node(node_instance)).unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("rejects"), "{err}");
}
