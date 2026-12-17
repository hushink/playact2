//! 运行时能力综合示例：注入时钟、观察者、运行期 Guard/Hook、快照、备份/恢复、
//! 访问器与可中断 sleep。
//!
//! 运行：`cargo run -p playact2 --example runtime_features`

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use playact2::*;

struct CountingObserver {
    events: Arc<AtomicUsize>,
}

impl Observer for CountingObserver {
    fn on_event(&mut self, _event: &ObserverEvent) {
        self.events.fetch_add(1, Ordering::SeqCst);
    }
}

struct SkipGuard;
impl Guard for SkipGuard {
    fn check(&mut self, _ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        Ok(GuardOutcome::Skip)
    }
}

struct LogHook {
    log: Arc<Mutex<Vec<String>>>,
}

impl Hook for LogHook {
    fn before_tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.log.lock().unwrap().push("before".into());
        Ok(())
    }

    fn after_tick(&mut self, _ctx: &mut dyn NodeContext, status: Status) -> Result<(), NodeError> {
        self.log.lock().unwrap().push(format!("after:{status:?}"));
        Ok(())
    }
}

fn main() -> Result<(), Error> {
    let clock = ManualClock::new();
    let events = Arc::new(AtomicUsize::new(0));
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .with_observer(Box::new(CountingObserver {
            events: Arc::clone(&events),
        }))
        .build(seq().named("root").child(sleep(50)).child(always_success()))
        .unwrap();

    // 注入时钟：第一次 tick 处于 Running，推进 50ms 后完成。
    assert_eq!(tree.tick_once()?, NodeState::Running);
    clock.advance(Duration::from_millis(50));
    assert_eq!(tree.tick_once()?, NodeState::Success);
    println!("observer events: {}", events.load(Ordering::SeqCst));

    // 快照与访问器。
    let snapshot = tree.tree_snapshot();
    println!("tree snapshot: {} node(s)", snapshot.nodes.len());
    let mut paths = Vec::new();
    tree.apply_visitor(|node| paths.push(node.full_path.clone()));
    println!("visited: {paths:?}");

    // 黑板备份/恢复。
    tree.set_blackboard(&Key::<i32>::new("x"), 1)?;
    let backup = tree.blackboard_backup();
    tree.set_blackboard(&Key::<i32>::new("x"), 99)?;
    tree.restore_blackboard(&backup);
    assert_eq!(tree.blackboard().get(&Key::<i32>::new("x"))?, Some(1));
    println!("restored x = 1");

    // 运行期追加 Guard / Hook 并移除。
    let root = tree.root_id();
    let guard_id = tree.add_guard_with_id(root, Box::new(SkipGuard))?;
    assert_eq!(tree.tick_once()?, NodeState::Skipped);
    tree.remove_guard(root, guard_id)?;

    let log = Arc::new(Mutex::new(Vec::new()));
    let hook_id = tree.add_hook_with_id(
        root,
        Box::new(LogHook {
            log: Arc::clone(&log),
        }),
    )?;
    let _ = tree.tick_once()?;
    println!("hook log: {:?}", log.lock().unwrap());
    tree.remove_hook(root, hook_id)?;

    // 可中断 sleep：另一线程发出唤醒信号。
    let signal = tree.wake_up_signal();
    let handle = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(10));
        signal.emit();
    });
    let woke = tree.sleep(Duration::from_secs(1));
    handle.join().unwrap();
    println!("sleep interrupted: {woke}");
    assert!(woke);

    Ok(())
}
