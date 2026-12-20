//! Preview example for `VisualizerObserver`: a 27-node tactical combat showcase tree.
//!
//! Enable one backend feature and run:
//! - `cargo run -p playact2-visualizer --features terminal --example preview`
//! - `cargo run -p playact2-visualizer --features file --example preview`
//! - `cargo run -p playact2-visualizer --features browser --example preview`
//!
//! The file and browser backends render an interactive dark graph (legend, status bar,
//! pan/zoom, node details); with multiple features enabled, pass the backend as the first
//! argument: `terminal`, `file`, or `browser`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mode = std::env::args().nth(1);
    run(mode.as_deref())
}

#[cfg(not(any(feature = "terminal", feature = "file", feature = "browser")))]
fn run(_mode: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    eprintln!("enable one of the features: terminal, file, or browser");
    Ok(())
}

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
fn run(mode: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    let mode = mode.unwrap_or(default_mode());
    match mode {
        #[cfg(feature = "terminal")]
        "terminal" => run_terminal(),
        #[cfg(feature = "file")]
        "file" => run_file(),
        #[cfg(feature = "browser")]
        "browser" => run_browser(),
        other => {
            eprintln!(
                "unknown or disabled mode '{other}' (available: {})",
                available_modes()
            );
            Ok(())
        }
    }
}

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
use std::time::Duration;

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
use playact2::{
    NodeBuilder, NodeContext, NodeError, Observer, Status, Tree, TreeBuilder, action_fn,
    condition_fn, fallback, force_success, if_then_else, inverter, parallel, seq,
    sequence_with_memory, while_do_else,
};
#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
use playact2_visualizer::VisualizerObserver;

#[cfg(feature = "terminal")]
const DEFAULT_MODE: &str = "terminal";
#[cfg(all(not(feature = "terminal"), feature = "file"))]
const DEFAULT_MODE: &str = "file";
#[cfg(all(not(feature = "terminal"), not(feature = "file"), feature = "browser"))]
const DEFAULT_MODE: &str = "browser";

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
const TICKS: usize = 120;
#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
const TICK_DELAY: Duration = Duration::from_millis(150);

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
fn default_mode() -> &'static str {
    DEFAULT_MODE
}

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
fn available_modes() -> String {
    let modes: &[&str] = &[
        #[cfg(feature = "terminal")]
        "terminal",
        #[cfg(feature = "file")]
        "file",
        #[cfg(feature = "browser")]
        "browser",
    ];
    modes.join(", ")
}

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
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

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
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

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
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

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
fn build_tree(observer: Option<Box<dyn Observer>>) -> Result<Tree, Box<dyn std::error::Error>> {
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
    let mut builder = TreeBuilder::new();
    if let Some(observer) = observer {
        builder = builder.with_observer(observer);
    }
    Ok(builder.build(root)?)
}

#[cfg(feature = "terminal")]
fn run_terminal() -> Result<(), Box<dyn std::error::Error>> {
    let mut tree = build_tree(Some(Box::new(VisualizerObserver::terminal())))?;
    for _ in 0..TICKS {
        tree.tick_once()?;
        std::thread::sleep(TICK_DELAY);
    }
    Ok(())
}

#[cfg(feature = "file")]
fn run_file() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join("playact2-visualizer-preview.html");
    println!("HTML file: {}", path.display());
    println!(
        "Open it in a browser: interactive graph with pan/zoom, node details and 1s refresh while the tree ticks."
    );
    let mut tree = build_tree(Some(Box::new(VisualizerObserver::file(&path))))?;
    println!("showcase tree: {} nodes", tree.node_count());
    for _ in 0..TICKS {
        tree.tick_once()?;
        std::thread::sleep(TICK_DELAY);
    }
    println!("Done. Final HTML: {}", path.display());
    Ok(())
}

#[cfg(feature = "browser")]
fn run_browser() -> Result<(), Box<dyn std::error::Error>> {
    let observer = VisualizerObserver::browser(0)?;
    let Some(url) = observer.url().map(str::to_string) else {
        return Err("browser URL unavailable".into());
    };
    println!("Live preview: {url}");
    println!(
        "Open it in a browser: interactive graph over WebSocket with pan/zoom and node details."
    );
    let mut tree = build_tree(Some(Box::new(observer)))?;
    println!("showcase tree: {} nodes", tree.node_count());
    println!(
        "Ticking for about {} seconds (Ctrl+C to stop early).",
        TICKS as u64 * TICK_DELAY.as_millis() as u64 / 1000
    );
    for _ in 0..TICKS {
        tree.tick_once()?;
        std::thread::sleep(TICK_DELAY);
    }
    Ok(())
}
