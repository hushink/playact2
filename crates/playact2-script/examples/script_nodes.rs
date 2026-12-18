//! Script node example: Script / ScriptCondition, enum table, and shared-blackboard writes.
//!
//! Run: `cargo run -p playact2-script --example script_nodes`

use std::sync::Arc;

use playact2::{Blackboard, Key, NodeState, TreeBuilder, node, seq};
use playact2_script::{ScriptConditionNode, ScriptEnums, ScriptNode};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let enums = Arc::new(
        ScriptEnums::new()
            .with_enum("BATT", 1)
            .with_enum("CONTROLLER", 2),
    );

    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("count"), 4)?;
    bb.set(&Key::<i64>::new("device"), 1)?;

    let script = ScriptNode::new("count += 1; let label = \"count=\" + count")?
        .with_enums(Arc::clone(&enums));
    let condition = ScriptConditionNode::new("device == BATT")?.with_enums(enums);

    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(seq().child(node(script)).child(node(condition)))?;
    let state = tree.tick_once()?;
    println!("tick result: {state:?}");
    println!(
        "count = {:?}",
        tree.blackboard().get(&Key::<i64>::new("count"))?
    );
    println!(
        "label = {:?}",
        tree.blackboard().get(&Key::<String>::new("label"))?
    );
    assert_eq!(state, NodeState::Success);
    Ok(())
}
