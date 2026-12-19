//! Preview example: writes a Graphviz DOT file for a small tree and prints it.
//!
//! Run: `cargo run -p playact2-graphviz --example preview`
//!
//! Open the printed `.dot` file with Graphviz (`dot -Tsvg file.dot -O`) or paste its
//! contents into an online Graphviz viewer.

use playact2::{
    Node, NodeContext, NodeError, NodeKind, NodeState, Status, TreeBuilder, always_success, node,
    seq,
};
use playact2_graphviz::GraphvizObserver;

struct Steps {
    remaining: u8,
}

impl Steps {
    fn new(remaining: u8) -> Self {
        Self { remaining }
    }
}

impl Node for Steps {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.remaining = self.remaining.saturating_sub(1);
        Ok(if self.remaining == 0 {
            Status::Success
        } else {
            Status::Running
        })
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join("playact2-graphviz-preview.dot");
    let observer = GraphvizObserver::to_file(&path);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(
            seq()
                .named("root")
                .child(node(Steps::new(2)).named("scan"))
                .child(always_success().named("finish")),
        )?;

    loop {
        let state = tree.tick_once()?;
        println!("tick => {state:?}");
        if state != NodeState::Running {
            break;
        }
    }

    let dot = std::fs::read_to_string(&path)?;
    println!("DOT file: {}", path.display());
    println!("{dot}");
    Ok(())
}
