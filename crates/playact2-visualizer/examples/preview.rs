//! Preview example for `VisualizerObserver`.
//!
//! Enable one backend feature and run:
//! - `cargo run -p playact2-visualizer --features terminal --example preview`
//! - `cargo run -p playact2-visualizer --features file --example preview`
//! - `cargo run -p playact2-visualizer --features browser --example preview`
//!
//! With multiple features enabled, pass the backend as the first argument: `terminal`, `file`, or `browser`.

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
    Node, NodeContext, NodeError, NodeKind, Status, Tree, TreeBuilder, always_success, node, seq,
};
#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
use playact2_visualizer::VisualizerObserver;

#[cfg(feature = "terminal")]
const DEFAULT_MODE: &str = "terminal";
#[cfg(all(not(feature = "terminal"), feature = "file"))]
const DEFAULT_MODE: &str = "file";
#[cfg(all(
    not(feature = "terminal"),
    not(feature = "file"),
    feature = "browser"
))]
const DEFAULT_MODE: &str = "browser";

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
const TICKS: usize = 25;
#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
const TICK_DELAY: Duration = Duration::from_millis(400);

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
struct Cycle {
    running_ticks: u8,
    elapsed: u8,
}

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
impl Cycle {
    fn new(running_ticks: u8) -> Self {
        Self {
            running_ticks,
            elapsed: 0,
        }
    }
}

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
impl Node for Cycle {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.elapsed += 1;
        if self.elapsed >= self.running_ticks {
            self.elapsed = 0;
            Ok(Status::Success)
        } else {
            Ok(Status::Running)
        }
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.elapsed = 0;
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
fn default_mode() -> &'static str {
    DEFAULT_MODE
}

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
fn available_modes() -> String {
    let mut modes = Vec::new();
    #[cfg(feature = "terminal")]
    modes.push("terminal");
    #[cfg(feature = "file")]
    modes.push("file");
    #[cfg(feature = "browser")]
    modes.push("browser");
    modes.join(", ")
}

#[cfg(any(feature = "terminal", feature = "file", feature = "browser"))]
fn build_tree(observer: VisualizerObserver) -> Result<Tree, Box<dyn std::error::Error>> {
    Ok(TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(
            seq()
                .named("root")
                .child(node(Cycle::new(2)).named("probe"))
                .child(node(Cycle::new(3)).named("work"))
                .child(always_success().named("done")),
        )?)
}

#[cfg(feature = "terminal")]
fn run_terminal() -> Result<(), Box<dyn std::error::Error>> {
    let mut tree = build_tree(VisualizerObserver::terminal())?;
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
    println!("Open it in a browser (it auto-refreshes every second while the tree ticks).");
    let mut tree = build_tree(VisualizerObserver::file(&path))?;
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
        "Open it in a browser; the tree ticks for about {} seconds.",
        TICKS as u64 * TICK_DELAY.as_millis() as u64 / 1000
    );
    let mut tree = build_tree(observer)?;
    for _ in 0..TICKS {
        tree.tick_once()?;
        std::thread::sleep(TICK_DELAY);
    }
    Ok(())
}
