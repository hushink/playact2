//! Preview example: exports a 27-node tactical combat showcase tree as a Graphviz DOT file.
//!
//! Run: `cargo run -p playact2-graphviz --example preview`
//!
//! Open the printed `.dot` file with Graphviz (`dot -Tsvg file.dot -O`) or paste its
//! contents into an online Graphviz viewer.

use std::time::Duration;

use playact2::{
    NodeBuilder, NodeContext, NodeError, NodeState, Status, Tree, TreeBuilder, action_fn,
    condition_fn, fallback, force_success, if_then_else, inverter, parallel, seq,
    sequence_with_memory, while_do_else,
};
use playact2_graphviz::GraphvizObserver;

const TICKS: usize = 69;

fn pulse(name: &str, running_ticks: u64, final_status: Status) -> NodeBuilder {
    let mut elapsed = 0u64;
    action_fn(
        name.to_string(),
        move |_ctx: &mut dyn NodeContext| -> Result<Status, NodeError> {
            elapsed += 1;
            if elapsed < running_ticks {
                Ok(Status::Running)
            } else {
                elapsed = 0;
                Ok(final_status)
            }
        },
    )
}

fn pulse_cycling(name: &str, running_ticks: u64, fail_period: u64) -> NodeBuilder {
    let mut elapsed = 0u64;
    action_fn(
        name.to_string(),
        move |ctx: &mut dyn NodeContext| -> Result<Status, NodeError> {
            elapsed += 1;
            if elapsed < running_ticks {
                Ok(Status::Running)
            } else {
                elapsed = 0;
                let failed = ctx.tick_seq().is_multiple_of(fail_period);
                Ok(if failed {
                    Status::Failure
                } else {
                    Status::Success
                })
            }
        },
    )
}

fn window(name: &str, period: u64, success_span: u64) -> NodeBuilder {
    condition_fn(
        name.to_string(),
        move |ctx: &mut dyn NodeContext| -> Result<Status, NodeError> {
            let phase = ctx.tick_seq() % period;
            Ok(if phase < success_span {
                Status::Success
            } else {
                Status::Failure
            })
        },
    )
}

fn build_showcase(observer: GraphvizObserver) -> Result<Tree, Box<dyn std::error::Error>> {
    let root = seq()
        .named("sequence")
        .child(
            if_then_else()
                .named("If")
                .child(window("low_hp", 13, 4))
                .child(force_success().named("AlwaysSuccess").child(pulse(
                    "flee",
                    4,
                    Status::Success,
                )))
                .child(pulse("regroup", 2, Status::Success)),
        )
        .child(
            fallback()
                .named("Selector")
                .child(
                    seq()
                        .named("Sequence")
                        .child(pulse("acquire_target", 2, Status::Success))
                        .child(
                            parallel(-1, 1)
                                .named("WhenAll")
                                .child(pulse_cycling("aim", 2, 3))
                                .child(pulse("track", 1, Status::Success)),
                        ),
                )
                .child(
                    fallback()
                        .named("Race")
                        .child(pulse_cycling("dodge", 2, 2))
                        .child(pulse_cycling("Wait(2.00s)", 3, 4)),
                )
                .child(
                    inverter()
                        .named("Inverter")
                        .child(window("enemy_visible", 7, 1)),
                ),
        )
        .child(
            while_do_else()
                .named("While")
                .child(window("has_ammo", 9, 4))
                .child(pulse("fire", 2, Status::Success))
                .child(pulse("Wait(0.30s)", 2, Status::Success)),
        )
        .child(
            sequence_with_memory()
                .named("After")
                .child(pulse("cooldown", 3, Status::Success))
                .child(pulse("ready_signal", 1, Status::Success)),
        )
        .child(
            fallback()
                .named("WhenAny")
                .child(window("victory_check", 11, 3))
                .child(pulse("retreat_signal", 1, Status::Success)),
        );
    Ok(TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(root)?)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join("playact2-graphviz-preview.dot");
    let observer = GraphvizObserver::to_file(&path);
    let mut tree = build_showcase(observer)?;
    for _ in 0..TICKS {
        tree.tick_once()?;
        std::thread::sleep(Duration::from_millis(12));
    }

    let snapshot = tree.tree_snapshot();
    let mut counts = [0usize; 5];
    for node in &snapshot.nodes {
        let slot = match node.state {
            NodeState::Idle => 0,
            NodeState::Running => 1,
            NodeState::Success => 2,
            NodeState::Failure => 3,
            NodeState::Skipped => 4,
        };
        counts[slot] += 1;
    }
    println!(
        "tree: {} nodes | tick {} | idle={} running={} success={} failure={} skipped={}",
        tree.node_count(),
        TICKS,
        counts[0],
        counts[1],
        counts[2],
        counts[3],
        counts[4]
    );
    let dot = std::fs::read_to_string(&path)?;
    println!("DOT file: {}", path.display());
    println!("{dot}");
    Ok(())
}
