//! Control node usage examples: Sequence / Fallback / ReactiveSequence /
//! Parallel / ParallelAll / Switch2 / IfThenElse / WhileDoElse.
//!
//! Run: `cargo run -p playact2 --example composite_nodes`

use std::sync::{Arc, Mutex};

use playact2::*;

/// Action node that logs and keeps returning Running for several ticks.
struct Step {
    label: &'static str,
    remaining: u32,
    log: Arc<Mutex<Vec<String>>>,
}

impl Step {
    fn new(label: &'static str, ticks: u32, log: &Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            label,
            remaining: ticks,
            log: Arc::clone(log),
        }
    }
}

impl Node for Step {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.log.lock().unwrap().push(self.label.to_string());
        if self.remaining > 1 {
            self.remaining -= 1;
            Ok(Status::Running)
        } else {
            Ok(Status::Success)
        }
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.remaining = 1;
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

/// Condition node that reads the `ready` flag from the blackboard.
struct Ready;
impl Node for Ready {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let ready = ctx
            .blackboard()
            .get(&Key::<bool>::new("ready"))?
            .unwrap_or(false);
        Ok(if ready {
            Status::Success
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

fn main() -> Result<(), Error> {
    let log = Arc::new(Mutex::new(Vec::new()));

    // 1. Sequence: succeeds only if all children succeed; stops immediately on failure.
    let mut sequence = TreeBuilder::new().build(
        seq()
            .named("sequence")
            .child(node(Step::new("a", 1, &log)))
            .child(node(Step::new("b", 1, &log)))
            .child(always_success()),
    )?;
    println!("Sequence => {:?}", sequence.tick_once()?);

    // 2. Fallback: tries children in order until one succeeds.
    let mut fallback = TreeBuilder::new().build(
        fallback()
            .named("fallback")
            .child(always_failure())
            .child(node(Step::new("fallback_ok", 1, &log))),
    )?;
    println!("Fallback => {:?}", fallback.tick_once()?);

    // 3. ReactiveSequence: re-checks conditions on every tick; a failed condition halts running children.
    log.lock().unwrap().clear();
    let mut reactive = TreeBuilder::new().build(
        reactive_seq()
            .named("reactive")
            .child(node(Ready))
            .child(node(Step::new("long_task", 2, &log))),
    )?;
    reactive.set_blackboard(&Key::<bool>::new("ready"), true)?;
    println!("ReactiveSequence tick1 => {:?}", reactive.tick_once()?);
    reactive.set_blackboard(&Key::<bool>::new("ready"), false)?;
    println!(
        "ReactiveSequence tick2 (condition false) => {:?}",
        reactive.tick_once()?
    );

    // 4. Parallel: success_count=2 / failure_count=2; succeeds when any two children succeed.
    let mut parallel = TreeBuilder::new().build(
        parallel(2, 2)
            .named("parallel")
            .child(always_success().named("s1"))
            .child(always_success().named("s2"))
            .child(always_failure().named("f1")),
    )?;
    println!("Parallel(2,2) => {:?}", parallel.tick_once()?);

    // 5. ParallelAll: waits for all children to finish, then decides based on the maximum failure count.
    let mut parallel_all = TreeBuilder::new().build(
        parallel_all(1)
            .named("parallel_all")
            .child(always_success().named("ok"))
            .child(always_failure().named("bad")),
    )?;
    println!(
        "ParallelAll(max_failures=1) => {:?}",
        parallel_all.tick_once()?
    );

    // 6. Switch2: selects a child based on the string values of blackboard `variable` and `case_1`/`case_2`.
    let mut switch = TreeBuilder::new().build(
        switch2()
            .named("switch")
            .child(always_failure().named("case_a"))
            .child(always_success().named("case_b"))
            .child(always_failure().named("default")),
    )?;
    switch.set_blackboard(&Key::<String>::new("case_1"), "a".to_string())?;
    switch.set_blackboard(&Key::<String>::new("case_2"), "b".to_string())?;
    switch.set_blackboard(&Key::<String>::new("variable"), "b".to_string())?;
    println!("Switch2(variable=b) => {:?}", switch.tick_once()?);
    switch.set_blackboard(&Key::<String>::new("variable"), "a".to_string())?;
    println!("Switch2(variable=a) => {:?}", switch.tick_once()?);

    // 7. IfThenElse: condition ? then : else (else is optional).
    let mut if_else = TreeBuilder::new().build(
        if_then_else()
            .named("if_then_else")
            .child(node(Ready))
            .child(always_success().named("then"))
            .child(always_failure().named("else")),
    )?;
    if_else.set_blackboard(&Key::<bool>::new("ready"), true)?;
    println!("IfThenElse(ready=true) => {:?}", if_else.tick_once()?);
    if_else.set_blackboard(&Key::<bool>::new("ready"), false)?;
    println!("IfThenElse(ready=false) => {:?}", if_else.tick_once()?);

    // 8. WhileDoElse: runs do if the condition is true, otherwise else; re-evaluates the condition on every tick.
    let mut while_else = TreeBuilder::new().build(
        while_do_else()
            .named("while_do_else")
            .child(node(Ready))
            .child(node(Step::new("do_work", 1, &log)))
            .child(node(Step::new("else_work", 1, &log))),
    )?;
    while_else.set_blackboard(&Key::<bool>::new("ready"), true)?;
    println!("WhileDoElse(ready=true) => {:?}", while_else.tick_once()?);
    while_else.set_blackboard(&Key::<bool>::new("ready"), false)?;
    println!("WhileDoElse(ready=false) => {:?}", while_else.tick_once()?);

    println!("action log: {:?}", log.lock().unwrap());
    Ok(())
}
