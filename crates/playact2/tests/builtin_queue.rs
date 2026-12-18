use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use playact2::{
    Blackboard, ConsumeQueue, Factory, FromPortValues, Key, Node, NodeContext, NodeError, NodeKind,
    NodeManifest, NodeState, PopFromQueue, PortDirection, PortValueDef, QueueSize, SharedQueue,
    Status, TreeBuilder, node,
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
    key: &'static str,
    states: VecDeque<Status>,
    last: Status,
    values: Arc<Mutex<Vec<T>>>,
    ticks: Arc<AtomicUsize>,
}

fn record<T>(
    key: &'static str,
    states: &[Status],
) -> (RecordNode<T>, Arc<Mutex<Vec<T>>>, Arc<AtomicUsize>) {
    let values = Arc::new(Mutex::new(Vec::new()));
    let ticks = Arc::new(AtomicUsize::new(0));
    (
        RecordNode {
            key,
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
            .get(&Key::<T>::new(self.key))
            .map_err(|err| NodeError::new(err.to_string()))?
            .ok_or_else(|| NodeError::new(format!("missing value under key '{}'", self.key)))?;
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

fn shared_i32_queue(items: &[i32]) -> SharedQueue<i32> {
    Arc::new(Mutex::new(VecDeque::from(items.to_vec())))
}

#[test]
fn queue_nodes_expose_manifests_and_support_custom_registration_names() {
    let pop_manifest = PopFromQueue::<i32>::MANIFEST;
    assert_eq!(pop_manifest.name, "PopFromQueue");
    assert_eq!(pop_manifest.kind, NodeKind::Action);
    assert_eq!(
        pop_manifest.port("queue").unwrap().direction,
        PortDirection::Input
    );
    let popped = pop_manifest.port("popped_item").unwrap();
    assert_eq!(popped.direction, PortDirection::Output);
    assert_eq!(popped.type_name(), "i32");

    let size_manifest = QueueSize::<i32>::MANIFEST;
    assert_eq!(size_manifest.name, "QueueSize");
    assert_eq!(size_manifest.kind, NodeKind::Action);
    let size = size_manifest.port("size").unwrap();
    assert_eq!(size.direction, PortDirection::Output);
    assert_eq!(size.type_name(), "i32");
    assert!(size.parse.is_some());

    let consume_manifest = ConsumeQueue::<String>::MANIFEST;
    assert_eq!(consume_manifest.name, "ConsumeQueue");
    assert_eq!(consume_manifest.kind, NodeKind::Decorator);
    assert_eq!(
        consume_manifest.port("popped_item").unwrap().type_name(),
        "alloc::string::String"
    );

    let mut factory = Factory::new();
    factory
        .register_ports_as::<PopFromQueue<i32>>("PopIntQueue")
        .unwrap();
    factory
        .register_ports_as::<PopFromQueue<f64>>("PopDoubleQueue")
        .unwrap();
    factory
        .register_ports_as::<QueueSize<i32>>("SizeIntQueue")
        .unwrap();
    factory
        .register_ports_as::<ConsumeQueue<String>>("ConsumeStrings")
        .unwrap();
    assert!(factory.contains("PopIntQueue"));
    assert!(factory.contains("PopDoubleQueue"));
    assert!(factory.contains("SizeIntQueue"));
    assert!(factory.contains("ConsumeStrings"));
    assert_eq!(factory.manifest("PopIntQueue").unwrap().name, "PopIntQueue");

    assert!(
        factory
            .build_with_ports(
                "PopIntQueue",
                &[port("queue", "{q}"), port("popped_item", "{out}")],
            )
            .is_ok()
    );
    assert!(
        factory
            .build_with_ports("PopIntQueue", &[port("queue", "{q}")])
            .is_err()
    );
    assert!(
        factory
            .build_with_ports("PopIntQueue", &[port("queue", "literal")])
            .is_err()
    );
    assert!(
        factory
            .build_with_ports(
                "PopIntQueue",
                &[port("queue", "{q}"), port("popped_item", "literal")],
            )
            .is_err()
    );
    assert!(
        factory
            .build_with_ports(
                "ConsumeStrings",
                &[port("queue", "{q}"), port("popped_item", "{out}")],
            )
            .is_ok()
    );

    let consume = ConsumeQueue::<i32>::from_port_values(&ports(&[
        ("queue", "{q}"),
        ("popped_item", "{out}"),
    ]))
    .unwrap();
    let err = TreeBuilder::new().build(node(consume)).unwrap_err();
    assert!(err.to_string().contains("decorator"), "{err}");
}

#[test]
fn pop_from_queue_pops_in_order_and_fails_when_empty_or_missing() {
    let queue = shared_i32_queue(&[1, 2]);
    let mut bb = Blackboard::new();
    bb.set(&Key::<SharedQueue<i32>>::new("q"), Arc::clone(&queue))
        .unwrap();
    let pop = PopFromQueue::<i32>::from_port_values(&ports(&[
        ("queue", "{q}"),
        ("popped_item", "{out}"),
    ]))
    .unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(pop))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("out")).unwrap(),
        Some(1)
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("out")).unwrap(),
        Some(2)
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert!(queue.lock().unwrap().is_empty());

    let missing = PopFromQueue::<i32>::from_port_values(&ports(&[
        ("queue", "{missing}"),
        ("popped_item", "{out}"),
    ]))
    .unwrap();
    let mut tree = TreeBuilder::new().build(node(missing)).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

#[test]
fn queue_size_reports_size_and_fails_when_empty_or_missing() {
    let queue = shared_i32_queue(&[1, 2, 3]);
    let mut bb = Blackboard::new();
    bb.set(&Key::<SharedQueue<i32>>::new("q"), Arc::clone(&queue))
        .unwrap();
    let size_node =
        QueueSize::<i32>::from_port_values(&ports(&[("queue", "{q}"), ("size", "{n}")])).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(size_node))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("n")).unwrap(),
        Some(3)
    );

    queue.lock().unwrap().pop_front();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("n")).unwrap(),
        Some(2)
    );

    queue.lock().unwrap().clear();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("n")).unwrap(),
        Some(2)
    );

    let missing =
        QueueSize::<i32>::from_port_values(&ports(&[("queue", "{missing}"), ("size", "{n}")]))
            .unwrap();
    let mut tree = TreeBuilder::new().build(node(missing)).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

#[test]
fn consume_queue_drains_queue_in_one_tick_until_empty() {
    let queue = shared_i32_queue(&[1, 2, 3]);
    let mut bb = Blackboard::new();
    bb.set(&Key::<SharedQueue<i32>>::new("q"), Arc::clone(&queue))
        .unwrap();
    let consume = ConsumeQueue::<i32>::from_port_values(&ports(&[
        ("queue", "{q}"),
        ("popped_item", "{item}"),
    ]))
    .unwrap();
    let (child, values, ticks) = record::<i32>("item", &[Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(consume).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(*values.lock().unwrap(), vec![1, 2, 3]);
    assert_eq!(ticks.load(Ordering::SeqCst), 3);
    assert!(queue.lock().unwrap().is_empty());
}

#[test]
fn consume_queue_pauses_on_running_child_and_resumes() {
    let queue = shared_i32_queue(&[1, 2]);
    let mut bb = Blackboard::new();
    bb.set(&Key::<SharedQueue<i32>>::new("q"), Arc::clone(&queue))
        .unwrap();
    let consume = ConsumeQueue::<i32>::from_port_values(&ports(&[
        ("queue", "{q}"),
        ("popped_item", "{item}"),
    ]))
    .unwrap();
    let (child, values, ticks) = record::<i32>("item", &[Status::Running, Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(consume).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(*values.lock().unwrap(), vec![1]);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    // Second round: the child resumes and completes (still observing 1), then consumption continues with 2 in the same tick.
    assert_eq!(*values.lock().unwrap(), vec![1, 1, 2]);
    assert_eq!(ticks.load(Ordering::SeqCst), 3);
    assert!(queue.lock().unwrap().is_empty());
}

#[test]
fn consume_queue_stops_on_child_failure_and_returns_success_when_queue_missing() {
    let queue = shared_i32_queue(&[1, 2, 3]);
    let mut bb = Blackboard::new();
    bb.set(&Key::<SharedQueue<i32>>::new("q"), Arc::clone(&queue))
        .unwrap();
    let consume = ConsumeQueue::<i32>::from_port_values(&ports(&[
        ("queue", "{q}"),
        ("popped_item", "{item}"),
    ]))
    .unwrap();
    let (child, values, ticks) = record::<i32>("item", &[Status::Success, Status::Failure]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(consume).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(*values.lock().unwrap(), vec![1, 2]);
    assert_eq!(ticks.load(Ordering::SeqCst), 2);
    assert_eq!(*queue.lock().unwrap(), VecDeque::from([3]));

    let consume = ConsumeQueue::<i32>::from_port_values(&ports(&[
        ("queue", "{missing}"),
        ("popped_item", "{item}"),
    ]))
    .unwrap();
    let (child, _, ticks) = record::<i32>("item", &[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(consume).child(node(child)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(ticks.load(Ordering::SeqCst), 0);
}
