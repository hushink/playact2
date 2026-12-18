use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use playact2::{
    Blackboard, Factory, FromPortValues, Key, LoopBool, LoopDouble, LoopInt, LoopString, Node,
    NodeContext, NodeError, NodeKind, NodeState, PortDirection, PortValueDef, SharedQueue, Status,
    TreeBuilder, node,
};

fn port(name: &str, value: &str) -> PortValueDef {
    PortValueDef {
        port: name.into(),
        value: value.into(),
    }
}

fn ports(pairs: &[(&str, &str)]) -> Vec<PortValueDef> {
    pairs
        .iter()
        .map(|(name, value)| port(name, value))
        .collect()
}

struct RecordNode<T> {
    states: VecDeque<Status>,
    last: Status,
    values: Arc<Mutex<Vec<T>>>,
    ticks: Arc<AtomicUsize>,
}

fn record<T>(states: &[Status]) -> (RecordNode<T>, Arc<Mutex<Vec<T>>>, Arc<AtomicUsize>) {
    let values = Arc::new(Mutex::new(Vec::new()));
    let ticks = Arc::new(AtomicUsize::new(0));
    (
        RecordNode {
            states: states.iter().copied().collect(),
            last: *states.last().unwrap_or(&Status::Success),
            values: Arc::clone(&values),
            ticks: Arc::clone(&ticks),
        },
        values,
        ticks,
    )
}

impl<T: Clone + Send + Sync + 'static> Node for RecordNode<T> {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.ticks.fetch_add(1, Ordering::SeqCst);
        let value = ctx
            .blackboard()
            .get(&Key::<T>::new("val"))
            .map_err(|err| NodeError::new(err.to_string()))?
            .ok_or_else(|| NodeError::new("missing value under key 'val'"))?;
        self.values.lock().unwrap().push(value);
        Ok(self.states.pop_front().unwrap_or(self.last))
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn loop_nodes_are_registered_with_manifests_and_ports() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();

    for (name, value_type) in [
        ("LoopInt", "i32"),
        ("LoopBool", "bool"),
        ("LoopDouble", "f64"),
        ("LoopString", "alloc::string::String"),
    ] {
        assert!(factory.contains(name), "missing builtin {name}");
        let manifest = factory.manifest(name).unwrap();
        assert_eq!(manifest.kind, NodeKind::Decorator, "{name}");
        let queue = manifest.port("queue").expect("queue port");
        assert_eq!(queue.direction, PortDirection::InOut);
        assert!(queue.required);
        let if_empty = manifest.port("if_empty").expect("if_empty port");
        assert_eq!(if_empty.default_value, Some("SUCCESS"));
        let value = manifest.port("value").expect("value port");
        assert_eq!(value.direction, PortDirection::Output);
        assert_eq!(value.type_name(), value_type, "{name}");
    }

    assert!(
        factory
            .build_with_ports("LoopInt", &[port("queue", "1;2"), port("value", "{val}")],)
            .is_ok()
    );
    assert!(
        factory
            .build_with_ports("LoopInt", &[port("value", "{val}")])
            .is_err()
    );
    assert!(
        factory
            .build_with_ports("LoopInt", &[port("queue", "1;2")])
            .is_err()
    );
    assert!(
        factory
            .build_with_ports("LoopInt", &[port("queue", "1;2"), port("value", "literal")])
            .is_err()
    );
    assert!(
        factory
            .build_with_ports(
                "LoopInt",
                &[
                    port("queue", "1;2"),
                    port("value", "{val}"),
                    port("if_empty", "BOGUS")
                ],
            )
            .is_err()
    );
    assert!(
        factory
            .build_with_ports("LoopInt", &[port("queue", "1;abc"), port("value", "{val}")],)
            .is_err()
    );
    assert!(
        factory
            .build_with_ports("LoopInt", &[port("queue", "{q}"), port("value", "{val}")],)
            .is_ok()
    );
    assert!(
        factory
            .build_with_ports(
                "LoopDouble",
                &[port("queue", "1.5;2.5"), port("value", "{val}")],
            )
            .is_ok()
    );
    assert!(
        factory
            .build_with_ports(
                "LoopBool",
                &[port("queue", "true;false"), port("value", "{val}")],
            )
            .is_ok()
    );
    assert!(
        factory
            .build_with_ports(
                "LoopString",
                &[port("queue", "a;b"), port("value", "{val}")],
            )
            .is_ok()
    );

    let loop_int =
        LoopInt::from_port_values(&[port("queue", "1"), port("value", "{val}")]).unwrap();
    let err = TreeBuilder::new().build(node(loop_int)).unwrap_err();
    assert!(err.to_string().contains("decorator"), "{err}");
}

#[test]
fn loop_int_iterates_static_queue_then_completes_with_if_empty() {
    let loop_int =
        LoopInt::from_port_values(&ports(&[("queue", "1;2;3;4;5"), ("value", "{val}")])).unwrap();
    let (child, values, ticks) = record::<i32>(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(loop_int).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(*values.lock().unwrap(), vec![1, 2, 3, 4, 5]);
    assert_eq!(ticks.load(Ordering::SeqCst), 5);
}

#[test]
fn loop_double_bool_string_iterate_static_queues() {
    let loop_double =
        LoopDouble::from_port_values(&ports(&[("queue", "1.5;2.5;3.5"), ("value", "{val}")]))
            .unwrap();
    let (child, values, _) = record::<f64>(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(loop_double).child(node(child)))
        .unwrap();
    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(*values.lock().unwrap(), vec![1.5, 2.5, 3.5]);

    let loop_bool =
        LoopBool::from_port_values(&ports(&[("queue", "true;false;true"), ("value", "{val}")]))
            .unwrap();
    let (child, values, _) = record::<bool>(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(loop_bool).child(node(child)))
        .unwrap();
    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(*values.lock().unwrap(), vec![true, false, true]);

    let loop_string =
        LoopString::from_port_values(&ports(&[("queue", "hello;world;test"), ("value", "{val}")]))
            .unwrap();
    let (child, values, _) = record::<String>(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(loop_string).child(node(child)))
        .unwrap();
    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(
        *values.lock().unwrap(),
        vec!["hello".to_string(), "world".to_string(), "test".to_string()]
    );
}

#[test]
fn loop_empty_queue_returns_configured_status_without_ticking_child() {
    for (if_empty, expected) in [
        ("SUCCESS", NodeState::Success),
        ("FAILURE", NodeState::Failure),
        ("SKIPPED", NodeState::Skipped),
    ] {
        let loop_int = LoopInt::from_port_values(&ports(&[
            ("queue", ""),
            ("value", "{val}"),
            ("if_empty", if_empty),
        ]))
        .unwrap();
        let (child, values, ticks) = record::<i32>(&[Status::Success]);
        let mut tree = TreeBuilder::new()
            .build(node(loop_int).child(node(child)))
            .unwrap();
        assert_eq!(tree.tick_once().unwrap(), expected, "if_empty={if_empty}");
        assert_eq!(ticks.load(Ordering::SeqCst), 0);
        assert!(values.lock().unwrap().is_empty());
    }

    let loop_int =
        LoopInt::from_port_values(&ports(&[("queue", "{missing}"), ("value", "{val}")])).unwrap();
    let (child, _, ticks) = record::<i32>(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(loop_int).child(node(child)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(ticks.load(Ordering::SeqCst), 0);
}

#[test]
fn loop_stops_on_child_failure() {
    let loop_int =
        LoopInt::from_port_values(&ports(&[("queue", "1;2;3;4;5"), ("value", "{val}")])).unwrap();
    let (child, values, ticks) =
        record::<i32>(&[Status::Success, Status::Success, Status::Failure]);
    let mut tree = TreeBuilder::new()
        .build(node(loop_int).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Failure);
    assert_eq!(ticks.load(Ordering::SeqCst), 3);
    assert_eq!(*values.lock().unwrap(), vec![1, 2, 3]);
}

#[test]
fn loop_keeps_value_while_child_is_running() {
    let loop_int =
        LoopInt::from_port_values(&ports(&[("queue", "1;2"), ("value", "{val}")])).unwrap();
    let (child, values, ticks) = record::<i32>(&[
        Status::Running,
        Status::Success,
        Status::Running,
        Status::Success,
    ]);
    let mut tree = TreeBuilder::new()
        .build(node(loop_int).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(*values.lock().unwrap(), vec![1, 1, 2, 2]);
    assert_eq!(ticks.load(Ordering::SeqCst), 4);
}

#[test]
fn loop_continues_after_skipped_child() {
    let loop_int =
        LoopInt::from_port_values(&ports(&[("queue", "1;2"), ("value", "{val}")])).unwrap();
    let (child, values, ticks) = record::<i32>(&[Status::Skipped, Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(loop_int).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(*values.lock().unwrap(), vec![1, 2]);
    assert_eq!(ticks.load(Ordering::SeqCst), 2);
}

#[test]
fn loop_static_queue_restarts_after_completion_and_halt() {
    let loop_int =
        LoopInt::from_port_values(&ports(&[("queue", "1;2;3"), ("value", "{val}")])).unwrap();
    let (child, values, ticks) = record::<i32>(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(loop_int).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(*values.lock().unwrap(), vec![1, 2, 3]);

    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(*values.lock().unwrap(), vec![1, 2, 3, 1, 2, 3]);
    assert_eq!(ticks.load(Ordering::SeqCst), 6);

    // After a halt while running, iteration restarts from the beginning.
    values.lock().unwrap().clear();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(*values.lock().unwrap(), vec![1]);
    tree.halt().unwrap();
    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(*values.lock().unwrap(), vec![1, 1, 2, 3]);
}

#[test]
fn loop_dynamic_vector_queue_is_copied_per_activation() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<Vec<i32>>::new("my_vector"), vec![10, 20, 30])
        .unwrap();
    let loop_int =
        LoopInt::from_port_values(&ports(&[("queue", "{my_vector}"), ("value", "{val}")])).unwrap();
    let (child, values, ticks) = record::<i32>(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(loop_int).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(*values.lock().unwrap(), vec![10, 20, 30]);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<Vec<i32>>::new("my_vector"))
            .unwrap(),
        Some(vec![10, 20, 30])
    );

    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(*values.lock().unwrap(), vec![10, 20, 30, 10, 20, 30]);
    assert_eq!(ticks.load(Ordering::SeqCst), 6);
}

#[test]
fn loop_dynamic_shared_queue_pops_in_place() {
    let mut bb = Blackboard::new();
    let queue: SharedQueue<i32> = Arc::new(Mutex::new(VecDeque::from([1, 2, 3])));
    bb.set(&Key::<SharedQueue<i32>>::new("shared"), Arc::clone(&queue))
        .unwrap();
    let loop_int =
        LoopInt::from_port_values(&ports(&[("queue", "{shared}"), ("value", "{val}")])).unwrap();
    let (child, values, ticks) = record::<i32>(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(loop_int).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(*values.lock().unwrap(), vec![1, 2, 3]);
    assert!(queue.lock().unwrap().is_empty());

    queue.lock().unwrap().push_back(4);
    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(*values.lock().unwrap(), vec![1, 2, 3, 4]);
    assert_eq!(ticks.load(Ordering::SeqCst), 4);
}

#[test]
fn loop_dynamic_string_queue_and_invalid_queue_type_error() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<String>::new("qstr"), "7;8".to_string())
        .unwrap();
    let loop_int =
        LoopInt::from_port_values(&ports(&[("queue", "{qstr}"), ("value", "{val}")])).unwrap();
    let (child, values, _) = record::<i32>(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(loop_int).child(node(child)))
        .unwrap();
    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(*values.lock().unwrap(), vec![7, 8]);

    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("wrong"), 5).unwrap();
    let loop_int =
        LoopInt::from_port_values(&ports(&[("queue", "{wrong}"), ("value", "{val}")])).unwrap();
    let (child, _, ticks) = record::<i32>(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(loop_int).child(node(child)))
        .unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("queue"), "{err}");
    assert_eq!(ticks.load(Ordering::SeqCst), 0);
}
