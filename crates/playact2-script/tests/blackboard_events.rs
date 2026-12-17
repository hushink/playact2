use std::sync::{Arc, Mutex};

use playact2::{
    Blackboard, BlackboardChange, BlackboardChangeKind, Key, NodeState, Observer, ObserverEvent,
    TreeBuilder, node,
};
use playact2_script::{
    BlackboardEnv, PreconditionNode, ScriptConditionNode, ScriptNode, TestNode, TestNodeConfig,
    eval_script,
};

#[derive(Clone)]
struct EventRecorder {
    events: Arc<Mutex<Vec<ObserverEvent>>>,
}

impl EventRecorder {
    fn new() -> (Self, Arc<Mutex<Vec<ObserverEvent>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                events: Arc::clone(&events),
            },
            events,
        )
    }
}

impl Observer for EventRecorder {
    fn on_event(&mut self, event: &ObserverEvent) {
        self.events.lock().unwrap().push(event.clone());
    }
}

fn blackboard_writes(events: &Arc<Mutex<Vec<ObserverEvent>>>) -> Vec<(String, String)> {
    events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|event| match event {
            ObserverEvent::BlackboardChanged(BlackboardChange {
                key,
                kind: BlackboardChangeKind::Written(view),
            }) => {
                let value = if let Some(v) = view.downcast_ref::<i64>() {
                    format!("i64:{v}")
                } else if let Some(v) = view.downcast_ref::<String>() {
                    format!("str:{v}")
                } else if let Some(v) = view.downcast_ref::<i32>() {
                    format!("i32:{v}")
                } else {
                    "other".to_string()
                };
                Some((key.clone(), value))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn script_node_emits_blackboard_change_events() {
    let (recorder, events) = EventRecorder::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(recorder))
        .build(node(
            ScriptNode::new("a := 1; b := a + 1; label := 'x'").unwrap(),
        ))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        blackboard_writes(&events),
        vec![
            ("a".to_string(), "i64:1".to_string()),
            ("b".to_string(), "i64:2".to_string()),
            ("label".to_string(), "str:x".to_string()),
        ]
    );
}

#[test]
fn condition_and_precondition_scripts_emit_blackboard_change_events() {
    let (recorder, events) = EventRecorder::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(recorder))
        .build(node(
            ScriptConditionNode::new("flag := 1; flag == 1").unwrap(),
        ))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        blackboard_writes(&events),
        vec![("flag".to_string(), "i64:1".to_string())]
    );

    let (recorder, events) = EventRecorder::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(recorder))
        .build(
            node(
                PreconditionNode::with_else(
                    "counter := counter + 1; false",
                    playact2::Status::Failure,
                )
                .unwrap(),
            )
            .child(node(playact2::AlwaysSuccess::new())),
        )
        .unwrap();
    tree.set_blackboard(&Key::<i32>::new("counter"), 4).unwrap();
    events.lock().unwrap().clear();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(
        blackboard_writes(&events),
        vec![("counter".to_string(), "i32:5".to_string())]
    );
}

#[test]
fn test_node_completion_script_emits_blackboard_change_events() {
    let (recorder, events) = EventRecorder::new();
    let test_node = TestNode::new(
        TestNodeConfig::new(playact2::Status::Success).with_post_script("observed := 42"),
    )
    .unwrap();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(recorder))
        .build(node(test_node))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        blackboard_writes(&events),
        vec![("observed".to_string(), "i64:42".to_string())]
    );
}

#[test]
fn blackboard_env_exposes_recorded_changes() {
    let mut board = Blackboard::new();
    let mut env = BlackboardEnv::new(&mut board);
    eval_script("x := 7", &mut env).unwrap();
    let changes = env.take_changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].key, "x");
    match &changes[0].kind {
        BlackboardChangeKind::Written(view) => {
            assert_eq!(view.downcast_ref::<i64>(), Some(&7));
        }
        BlackboardChangeKind::Removed => panic!("expected written change"),
    }
}
