//! Lightweight tick-throughput baseline (no external benchmark dependency).
//!
//! Run: `cargo bench -p playact2 --bench tick`

use std::hint::black_box;
use std::time::Instant;

use playact2::*;

fn bench(name: &str, iterations: u32, mut f: impl FnMut()) {
    let start = Instant::now();
    for _ in 0..iterations {
        f();
    }
    let elapsed = start.elapsed();
    let ns_per_iter = elapsed.as_nanos() as f64 / f64::from(iterations);
    println!(
        "{name}: {iterations} iterations in {:.2} ms ({ns_per_iter:.1} ns/iter)",
        elapsed.as_secs_f64() * 1000.0
    );
}

fn simple_sequence() {
    let mut tree = TreeBuilder::new()
        .build(
            seq()
                .named("root")
                .child(always_success().named("a"))
                .child(always_success().named("b"))
                .child(always_success().named("c")),
        )
        .unwrap();
    bench("simple sequence (3 leaves)", 200_000, || {
        let state = tree.tick_once().unwrap();
        black_box(state);
    });
}

fn reactive_priority_tree() {
    let mut tree = TreeBuilder::new()
        .build(
            reactive_fallback()
                .named("root")
                .child(
                    seq()
                        .named("guarded")
                        .child(condition_fn("guard", |ctx| {
                            let guard = ctx
                                .blackboard()
                                .get(&Key::<bool>::new("guard"))?
                                .unwrap_or(false);
                            Ok(if guard {
                                Status::Success
                            } else {
                                Status::Failure
                            })
                        }))
                        .child(action_fn("guarded_action", |_| Ok(Status::Success))),
                )
                .child(action_fn("work", |ctx| {
                    let count = ctx
                        .blackboard()
                        .get(&Key::<u64>::new("count"))?
                        .unwrap_or(0);
                    ctx.blackboard_mut()
                        .set(&Key::<u64>::new("count"), count.wrapping_add(1))?;
                    Ok(Status::Success)
                })),
        )
        .unwrap();
    bench(
        "reactive priority tree (condition + action)",
        100_000,
        || {
            let state = tree.tick_once().unwrap();
            black_box(state);
        },
    );
}

fn wide_parallel() {
    let mut builder = parallel(16, 1).named("root");
    for index in 0..16 {
        builder = builder.child(always_success().named(format!("leaf_{index}")));
    }
    let mut tree = TreeBuilder::new().build(builder).unwrap();
    bench("wide parallel (16 leaves)", 50_000, || {
        let state = tree.tick_once().unwrap();
        black_box(state);
    });
}

fn main() {
    simple_sequence();
    reactive_priority_tree();
    wide_parallel();
}
