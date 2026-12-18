//! Minimal runnable example: deriving a custom node, blackboard input/output, and sequence composition.
//!
//! Run: `cargo run -p playact2 --example quick_start`

use playact2::*;

#[derive(BTNode)]
#[node(name = "MoveTo", kind = "action")]
struct MoveTo {
    #[port(input)]
    target: Input<u32>,
    #[port(output)]
    done: Output<bool>,
}

impl Node for MoveTo {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let target = self.target.get(ctx)?;
        self.done.set(ctx, target > 0)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

fn main() -> Result<(), Error> {
    let mut tree = TreeBuilder::new().build(
        seq()
            .named("root")
            .child(node(MoveTo::default()).named("move"))
            .child(always_success().named("done")),
    )?;
    tree.blackboard_mut().set(&Key::<u32>::new("target"), 5)?;

    let state = tree.tick_once()?;
    println!("tick result: {state:?}");
    println!(
        "done = {:?}",
        tree.blackboard().get(&Key::<bool>::new("done"))?
    );

    assert_eq!(state, NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<bool>::new("done"))?,
        Some(true)
    );
    Ok(())
}
