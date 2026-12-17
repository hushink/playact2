mod common;

use common::StubContext;
use playact2::{
    Key, Node, NodeContext, NodeError, NodeKind, NodeState, Output, Status, TreeBuilder, node,
};

struct SeqNode {
    out: Output<u64>,
}

impl Node for SeqNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let seq = ctx.tick_seq();
        self.out.set(ctx, seq)?;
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
fn tree_and_context_expose_current_tick_sequence() {
    let mut tree = TreeBuilder::new()
        .build(node(SeqNode {
            out: Output::new(Key::new("seq")),
        }))
        .unwrap();
    assert_eq!(tree.tick_seq(), 0);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.tick_seq(), 1);
    assert_eq!(
        tree.blackboard().get(&Key::<u64>::new("seq")).unwrap(),
        Some(1)
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.tick_seq(), 2);
    assert_eq!(
        tree.blackboard().get(&Key::<u64>::new("seq")).unwrap(),
        Some(2)
    );
}

#[test]
fn custom_context_tick_seq_defaults_to_zero() {
    let ctx = StubContext::new();
    assert_eq!(ctx.tick_seq(), 0);
}
