//! JSON Lines event logging, statistics observer, and offline replay example.
//!
//! Run: `cargo run -p playact2-logger --example jsonl_and_stats`

use std::time::{SystemTime, UNIX_EPOCH};

use playact2::{NodeState, TreeBuilder, always_success, seq, set_blackboard};
use playact2_logger::{
    JsonlLogger, LogReplay, LogReplayState, StatisticsObserver, read_jsonl_file,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let unique = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = std::env::temp_dir().join(format!(
        "playact2-example-{}-{unique}.jsonl",
        std::process::id()
    ));
    let lock_path = {
        let mut name = path.as_os_str().to_os_string();
        name.push(".lock");
        std::path::PathBuf::from(name)
    };

    let stats = StatisticsObserver::new();
    let handle = stats.handle();
    let logger = JsonlLogger::to_file(&path)?;

    {
        let mut tree = TreeBuilder::new()
            .with_observer(Box::new(logger))
            .with_observer(Box::new(stats))
            .build(
                seq()
                    .child(set_blackboard("count", "42"))
                    .child(always_success()),
            )?;
        let state = tree.tick_once()?;
        assert_eq!(state, NodeState::Success);
        println!("tick result: {state:?}");
    }

    let stats = handle.stats();
    println!(
        "stats: ticks_started={}, ticks_finished={}, nodes={}",
        stats.ticks_started,
        stats.ticks_finished,
        stats.nodes.len()
    );
    for (node, node_stats) in &stats.nodes {
        println!(
            "node {node}: current={:?} last={:?} transitions={}",
            node_stats.current_status, node_stats.last_result, node_stats.transitions_count
        );
    }

    let lines = read_jsonl_file(&path)?;
    println!("log lines: {}", lines.len());
    let mut replay = LogReplay::new(lines);
    let state: &LogReplayState = replay.finish();
    println!(
        "replayed ticks={} events={} root={:?}",
        state.tick_sequence, state.events_applied, state.root_state
    );

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&lock_path);
    Ok(())
}
