use std::sync::{Arc, Mutex};

use playact2::*;

struct Recorder {
    events: Arc<Mutex<Vec<ObserverEvent>>>,
}

impl Observer for Recorder {
    fn on_event(&mut self, event: &ObserverEvent) {
        self.events.lock().unwrap().push(event.clone());
    }
}

fn setup(root: NodeBuilder) -> (Tree, Arc<Mutex<Vec<ObserverEvent>>>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let observer = Recorder {
        events: Arc::clone(&events),
    };
    let tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(root)
        .unwrap();
    (tree, events)
}

fn drain(events: &Arc<Mutex<Vec<ObserverEvent>>>) -> Vec<ObserverEvent> {
    std::mem::take(&mut *events.lock().unwrap())
}

fn blackboard_events(events: &[ObserverEvent]) -> Vec<&ObserverEvent> {
    events
        .iter()
        .filter(|event| matches!(event, ObserverEvent::BlackboardChanged(_)))
        .collect()
}

#[test]
fn blackboard_mut_mutations_emit_exactly_one_event() {
    let (mut tree, events) = setup(node(AlwaysSuccess::new()).named("root"));

    tree.blackboard_mut()
        .set(&Key::<u32>::new("count"), 3)
        .unwrap();
    let emitted = drain(&events);
    assert_eq!(emitted.len(), 1, "{emitted:?}");
    match &emitted[0] {
        ObserverEvent::BlackboardChanged(change) => {
            assert_eq!(change.key, "count");
            match &change.kind {
                BlackboardChangeKind::Written(view) => {
                    assert_eq!(view.downcast_ref::<u32>(), Some(&3));
                }
                other => panic!("unexpected change kind: {other:?}"),
            }
        }
        other => panic!("unexpected event: {other:?}"),
    }

    assert!(tree
        .blackboard_mut()
        .set(&Key::<String>::new("count"), "bad".to_string())
        .is_err());
    assert!(drain(&events).is_empty());

    tree.blackboard_mut()
        .set_view("a", ValueView::new(7u32))
        .unwrap();
    let emitted = drain(&events);
    assert_eq!(emitted.len(), 1, "{emitted:?}");
    assert!(matches!(
        &emitted[0],
        ObserverEvent::BlackboardChanged(change)
            if change.key == "a"
                && matches!(&change.kind, BlackboardChangeKind::Written(view)
                    if view.downcast_ref::<u32>() == Some(&7))
    ));

    assert_eq!(
        tree.blackboard_mut()
            .remove(&Key::<u32>::new("count"))
            .unwrap(),
        Some(3)
    );
    let emitted = drain(&events);
    assert_eq!(emitted.len(), 1, "{emitted:?}");
    assert!(matches!(
        &emitted[0],
        ObserverEvent::BlackboardChanged(change)
            if change.key == "count" && matches!(change.kind, BlackboardChangeKind::Removed)
    ));
    assert_eq!(
        tree.blackboard_mut()
            .remove(&Key::<u32>::new("count"))
            .unwrap(),
        None
    );
    assert!(drain(&events).is_empty());

    assert!(tree.blackboard_mut().unset("a"));
    let emitted = drain(&events);
    assert_eq!(emitted.len(), 1, "{emitted:?}");
    assert!(matches!(
        &emitted[0],
        ObserverEvent::BlackboardChanged(change)
            if change.key == "a" && matches!(change.kind, BlackboardChangeKind::Removed)
    ));
    assert!(!tree.blackboard_mut().unset("a"));
    assert!(drain(&events).is_empty());

    tree.blackboard_mut()
        .set(&Key::<u32>::new("b"), 1)
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<u32>::new("c"), 2)
        .unwrap();
    drain(&events);

    assert!(tree.blackboard_mut().copy_entry("b", "c").unwrap());
    let emitted = drain(&events);
    assert_eq!(emitted.len(), 1, "{emitted:?}");
    assert!(matches!(
        &emitted[0],
        ObserverEvent::BlackboardChanged(change)
            if change.key == "c"
                && matches!(&change.kind, BlackboardChangeKind::Written(view)
                    if view.downcast_ref::<u32>() == Some(&1))
    ));
    assert!(!tree.blackboard_mut().copy_entry("missing", "d").unwrap());
    assert!(drain(&events).is_empty());

    let keys = tree.blackboard_mut().clear();
    assert_eq!(keys, vec!["b".to_string(), "c".to_string()]);
    let emitted = drain(&events);
    assert_eq!(emitted.len(), 2, "{emitted:?}");
    for (event, expected_key) in emitted.iter().zip(["b", "c"]) {
        assert!(matches!(
            event,
            ObserverEvent::BlackboardChanged(change)
                if change.key == expected_key
                    && matches!(change.kind, BlackboardChangeKind::Removed)
        ));
    }
}

struct WriteNode;

impl Node for WriteNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        ctx.blackboard_mut()
            .set(&Key::<u32>::new("x"), 1)
            .map_err(NodeError::from)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn node_tick_direct_blackboard_write_emits_before_state_change() {
    let (mut tree, events) = setup(node(WriteNode).named("leaf"));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let emitted = drain(&events);
    assert_eq!(blackboard_events(&emitted).len(), 1, "{emitted:?}");
    let bb_index = emitted
        .iter()
        .position(|event| matches!(event, ObserverEvent::BlackboardChanged(_)))
        .unwrap();
    let state_index = emitted
        .iter()
        .position(|event| matches!(event, ObserverEvent::NodeStateChanged(_)))
        .unwrap();
    assert!(bb_index < state_index, "{emitted:?}");
    assert!(matches!(
        &emitted[bb_index],
        ObserverEvent::BlackboardChanged(change)
            if change.key == "x"
                && matches!(&change.kind, BlackboardChangeKind::Written(view)
                    if view.downcast_ref::<u32>() == Some(&1))
    ));
}

struct OutputNode {
    out: Output<u32>,
}

impl Node for OutputNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.out.set(ctx, 7)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn output_port_set_emits_a_single_blackboard_event() {
    let (mut tree, events) = setup(
        node(OutputNode {
            out: Output::new(Key::new("out")),
        })
        .named("writer"),
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let emitted = drain(&events);
    let bb = blackboard_events(&emitted);
    assert_eq!(bb.len(), 1, "{emitted:?}");
    assert!(matches!(
        bb[0],
        ObserverEvent::BlackboardChanged(change)
            if change.key == "out"
                && matches!(&change.kind, BlackboardChangeKind::Written(view)
                    if view.downcast_ref::<u32>() == Some(&7))
    ));
}

struct WriteGuard;

impl Guard for WriteGuard {
    fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        ctx.blackboard_mut()
            .set(&Key::<u32>::new("guard_key"), 9)
            .map_err(NodeError::from)?;
        Ok(GuardOutcome::Continue)
    }
}

#[test]
fn builtin_blackboard_actions_emit_a_single_event_each() {
    let (mut tree, events) = setup(set_blackboard("answer", "42").named("set"));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let emitted = drain(&events);
    let bb = blackboard_events(&emitted);
    assert_eq!(bb.len(), 1, "{emitted:?}");
    assert!(matches!(
        bb[0],
        ObserverEvent::BlackboardChanged(change)
            if change.key == "answer"
                && matches!(&change.kind, BlackboardChangeKind::Written(view)
                    if view.downcast_ref::<String>().map(String::as_str) == Some("42"))
    ));

    let (mut tree, events) = setup(unset_blackboard("answer").named("unset"));
    tree.set_blackboard(&Key::<String>::new("answer"), "x".to_string())
        .unwrap();
    drain(&events);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let emitted = drain(&events);
    let bb = blackboard_events(&emitted);
    assert_eq!(bb.len(), 1, "{emitted:?}");
    assert!(matches!(
        bb[0],
        ObserverEvent::BlackboardChanged(change)
            if change.key == "answer" && matches!(change.kind, BlackboardChangeKind::Removed)
    ));
}

#[test]
fn guard_blackboard_write_emits_observer_event() {
    let (mut tree, events) = setup(
        node(AlwaysSuccess::new())
            .named("leaf")
            .with_guard(Box::new(WriteGuard)),
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let emitted = drain(&events);
    let bb = blackboard_events(&emitted);
    assert_eq!(bb.len(), 1, "{emitted:?}");
    assert!(matches!(
        bb[0],
        ObserverEvent::BlackboardChanged(change)
            if change.key == "guard_key"
                && matches!(&change.kind, BlackboardChangeKind::Written(view)
                    if view.downcast_ref::<u32>() == Some(&9))
    ));
}
