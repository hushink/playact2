//! Complex multi-tree/multi-instance showcase for `playact2-visualizer-multi`.
//!
//! Run from the repository root:
//!
//! ```text
//! cargo run -p playact2-visualizer-multi --example multi_agents
//! cargo run -p playact2-visualizer-multi --example multi_agents -- 40
//! ```
//!
//! The example runs three live instances:
//! - `commander`: a 27-node tactical combat tree;
//! - `scout-1` and `scout-2`: two instances of the same patrol tree definition, built with
//!   different phase offsets so their Running/Success/Failure patterns differ.
//!
//! After roughly half of the run, `scout-2` finishes its patrol and its tree is dropped, which
//! removes that instance from the visualizer while the other trees keep ticking.
//!
//! The optional first argument is the number of ticks (default: 160, about 24 seconds at 150 ms
//! per tick). Press Ctrl+C to stop early.

use std::time::Duration;

use playact2::{
    NodeBuilder, NodeContext, NodeError, Observer, Status, Tree, TreeBuilder, action_fn,
    condition_fn, fallback, force_success, if_then_else, inverter, parallel, seq,
    sequence_with_memory, while_do_else,
};
use playact2_visualizer_multi::MultiTreeVisualizer;

const DEFAULT_TICKS: usize = 160;
const TICK_DELAY: Duration = Duration::from_millis(150);
const REMOVE_SCOUT_AFTER: usize = 80;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ticks = std::env::args()
        .nth(1)
        .and_then(|arg| arg.parse::<usize>().ok())
        .unwrap_or(DEFAULT_TICKS);

    let visualizer = MultiTreeVisualizer::browser(0)?;
    let url = visualizer
        .url()
        .ok_or("browser URL unavailable")?
        .to_string();
    println!("Multi-tree visualizer: {url}");
    println!(
        "Instances: commander, scout-1, scout-2 (scout-1/2 share one tree definition with different phases)."
    );

    let commander_observer = visualizer.observer("commander")?;
    let scout1_observer = visualizer.observer("scout-1")?;
    let scout2_observer = visualizer.observer("scout-2")?;

    let mut trees: Vec<(&'static str, Tree)> = vec![
        ("commander", build_commander_tree(commander_observer)?),
        ("scout-1", build_scout_tree(scout1_observer, 0)?),
        ("scout-2", build_scout_tree(scout2_observer, 5)?),
    ];

    for (name, tree) in &trees {
        println!("  {name}: {} nodes", tree.node_count());
    }
    println!(
        "Ticking {ticks} times (about {} seconds; Ctrl+C to stop early)...",
        ticks as u64 * TICK_DELAY.as_millis() as u64 / 1000
    );

    let remove_at = (ticks / 2).min(REMOVE_SCOUT_AFTER);
    for tick in 0..ticks {
        for (_, tree) in &mut trees {
            tree.tick_once()?;
        }
        if tick == remove_at
            && let Some(index) = trees.iter().position(|(name, _)| *name == "scout-2")
        {
            let (_, scout2) = trees.remove(index);
            drop(scout2);
            println!("scout-2 finished its patrol and was removed from the visualizer.");
        }
        std::thread::sleep(TICK_DELAY);
    }
    Ok(())
}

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

fn pulse_cycling(name: &str, running_ticks: u64, fail_period: u64, phase: u64) -> NodeBuilder {
    let mut elapsed = 0u64;
    action_fn(
        name.to_string(),
        move |ctx: &mut dyn NodeContext| -> Result<Status, NodeError> {
            elapsed += 1;
            if elapsed < running_ticks {
                Ok(Status::Running)
            } else {
                elapsed = 0;
                let failed = ctx
                    .tick_seq()
                    .wrapping_add(phase)
                    .is_multiple_of(fail_period);
                Ok(if failed {
                    Status::Failure
                } else {
                    Status::Success
                })
            }
        },
    )
}

fn window(name: &str, period: u64, success_span: u64, phase: u64) -> NodeBuilder {
    condition_fn(
        name.to_string(),
        move |ctx: &mut dyn NodeContext| -> Result<Status, NodeError> {
            let current = ctx.tick_seq().wrapping_add(phase) % period;
            Ok(if current < success_span {
                Status::Success
            } else {
                Status::Failure
            })
        },
    )
}

/// The same 27-node tactical combat showcase as `playact2-visualizer`'s preview example.
fn build_commander_tree(
    observer: impl Observer + 'static,
) -> Result<Tree, Box<dyn std::error::Error>> {
    let root = seq()
        .named("sequence")
        .child(
            if_then_else()
                .named("If")
                .child(window("low_hp", 13, 4, 0))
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
                                .child(pulse_cycling("aim", 2, 3, 0))
                                .child(pulse("track", 1, Status::Success)),
                        ),
                )
                .child(
                    fallback()
                        .named("Race")
                        .child(pulse_cycling("dodge", 2, 2, 0))
                        .child(pulse_cycling("Wait(2.00s)", 3, 4, 0)),
                )
                .child(
                    inverter()
                        .named("Inverter")
                        .child(window("enemy_visible", 7, 1, 0)),
                ),
        )
        .child(
            while_do_else()
                .named("While")
                .child(window("has_ammo", 9, 4, 0))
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
                .child(window("victory_check", 11, 3, 0))
                .child(pulse("retreat_signal", 1, Status::Success)),
        );
    Ok(TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(root)?)
}

/// One tree definition built for each scout instance, with a per-instance phase offset.
fn build_scout_tree(
    observer: impl Observer + 'static,
    phase: u64,
) -> Result<Tree, Box<dyn std::error::Error>> {
    let root = seq()
        .named("Patrol")
        .child(
            if_then_else()
                .named("IfLowBattery")
                .child(window("low_battery", 17, 3, phase))
                .child(force_success().named("ForceSuccess").child(pulse(
                    "return_to_dock",
                    4,
                    Status::Success,
                )))
                .child(pulse("deploy_drone", 2, Status::Success)),
        )
        .child(
            fallback()
                .named("ScanOrRelocate")
                .child(
                    seq()
                        .named("ScanSequence")
                        .child(window("contacts_detected", 11, 5, phase))
                        .child(
                            parallel(-1, 1)
                                .named("Sensors")
                                .child(pulse_cycling("lidar_sweep", 2, 3, phase))
                                .child(pulse_cycling("thermal_scan", 3, 4, phase)),
                        ),
                )
                .child(pulse("relocate", 3, Status::Success)),
        )
        .child(
            while_do_else()
                .named("WhileCharge")
                .child(window("battery_ok", 9, 6, phase))
                .child(pulse("recharge", 2, Status::Success))
                .child(pulse("standby", 2, Status::Success)),
        )
        .child(
            sequence_with_memory()
                .named("AfterPatrol")
                .child(pulse("log_report", 2, Status::Success))
                .child(pulse("upload_telemetry", 1, Status::Success)),
        );
    Ok(TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(root)?)
}
