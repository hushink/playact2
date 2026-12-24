use std::sync::{Arc, Mutex};

use playact2::*;

#[derive(Debug, Clone, PartialEq)]
struct Meters(f64);

impl PortValue for Meters {
    fn from_port_str(text: &str) -> Result<Self, String> {
        text.parse::<f64>()
            .map(Meters)
            .map_err(|err| err.to_string())
    }

    fn to_port_str(&self) -> Result<String, String> {
        Ok(self.0.to_string())
    }
}

#[derive(BTNode)]
#[node(name = "PortProbe", kind = "action")]
struct PortProbe {
    #[port(input, default = "{point}")]
    point_b: Input<u32>,
    #[port(input, default = "9")]
    defaulted: Input<u32>,
    #[port(input, required = false)]
    text_num: Input<u32>,
    #[port(input, convertible)]
    distance: Input<Meters>,
    #[port(output)]
    out: Output<u32>,
    #[port(inout, default = "5")]
    counter: InOut<i32>,
}

impl Node for PortProbe {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let point_b = self.point_b.get(ctx)?;
        let defaulted = self.defaulted.get(ctx)?;
        let text_num = self.text_num.get_optional(ctx)?.unwrap_or(0);
        let distance = self.distance.get(ctx)?;
        let mut counter = self.counter.get(ctx)?;
        counter += 1;
        self.counter.set(ctx, counter)?;
        self.out
            .set(ctx, point_b + defaulted + text_num + distance.0 as u32)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[derive(BTNode)]
#[node(name = "FailingProbe", kind = "action")]
struct FailingProbe {
    #[port(input, default = "1")]
    value: Input<u32>,
}

impl Node for FailingProbe {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let _ = self.value.get(ctx)?;
        Err(NodeError::new("boom"))
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[derive(Clone, Default)]
struct PortRecorder {
    updates: Arc<Mutex<Vec<TreePortValuesSnapshot>>>,
}

impl Observer for PortRecorder {
    fn on_event(&mut self, _event: &ObserverEvent) {}

    fn wants_port_values(&self) -> bool {
        true
    }

    fn on_port_values(&mut self, update: &TreePortValuesSnapshot) {
        self.updates.lock().unwrap().push(update.clone());
    }
}

#[derive(Clone, Default)]
struct DisabledRecorder {
    updates: Arc<Mutex<Vec<TreePortValuesSnapshot>>>,
}

impl Observer for DisabledRecorder {
    fn on_event(&mut self, _event: &ObserverEvent) {}

    fn on_port_values(&mut self, update: &TreePortValuesSnapshot) {
        self.updates.lock().unwrap().push(update.clone());
    }
}

fn probe_tree(recorder: &PortRecorder) -> Tree {
    let mut factory = Factory::new();
    factory.register_ports::<PortProbe>().unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("PortProbe")
            .with_port("text_num", "{count}")
            .with_port("distance", "{distance}")
            .with_port("out", "{result}"),
    );
    let recorder = recorder.clone();
    factory
        .instantiate_tree_with(&def, move |builder| {
            builder.with_observer(Box::new(recorder))
        })
        .unwrap()
}

fn find_port<'a>(values: &'a [ResolvedPortValue], port: &str) -> &'a ResolvedPortValue {
    values
        .iter()
        .find(|value| value.port == port)
        .unwrap_or_else(|| panic!("missing port '{port}' in {values:?}"))
}

#[test]
fn captures_resolved_typed_input_output_and_inout_values() {
    let recorder = PortRecorder::default();
    let updates = Arc::clone(&recorder.updates);
    let mut tree = probe_tree(&recorder);
    tree.set_blackboard(&Key::<u32>::new("point"), 7).unwrap();
    tree.set_blackboard(&Key::<String>::new("count"), "42".to_string())
        .unwrap();
    tree.set_blackboard(&Key::<String>::new("distance"), "3.5".to_string())
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let updates = updates.lock().unwrap();
    assert_eq!(updates.len(), 1);
    let update = &updates[0];
    assert_eq!(update.tree_id.as_deref(), Some("Main"));
    assert_eq!(update.tick_seq, 1);

    let point_b = find_port(&update.values, "point_b");
    assert_eq!(point_b.node, tree.root_id());
    assert_eq!(point_b.port, "point_b");
    assert_eq!(point_b.key, "point");
    assert_eq!(point_b.direction, PortDirection::Input);
    assert_eq!(point_b.type_name, std::any::type_name::<u32>());
    assert_eq!(point_b.value.downcast_ref::<u32>(), Some(&7));
    assert_eq!(point_b.source, PortValueSource::Blackboard);
    assert_eq!(point_b.tick_seq, 1);

    let defaulted = find_port(&update.values, "defaulted");
    assert_eq!(defaulted.key, "defaulted");
    assert_eq!(defaulted.value.downcast_ref::<u32>(), Some(&9));
    assert_eq!(defaulted.source, PortValueSource::Default);

    let text_num = find_port(&update.values, "text_num");
    assert_eq!(text_num.key, "count");
    assert_eq!(text_num.type_name, std::any::type_name::<u32>());
    assert_eq!(text_num.value.downcast_ref::<u32>(), Some(&42));
    assert_eq!(text_num.source, PortValueSource::Blackboard);

    let distance = find_port(&update.values, "distance");
    assert_eq!(distance.key, "distance");
    assert_eq!(distance.type_name, std::any::type_name::<Meters>());
    assert_eq!(distance.value.downcast_ref::<Meters>(), Some(&Meters(3.5)));
    assert_eq!(distance.source, PortValueSource::Blackboard);

    let out = find_port(&update.values, "out");
    assert_eq!(out.key, "result");
    assert_eq!(out.direction, PortDirection::Output);
    assert_eq!(out.value.downcast_ref::<u32>(), Some(&61));
    assert_eq!(out.source, PortValueSource::Written);

    let counter = find_port(&update.values, "counter");
    assert_eq!(counter.key, "counter");
    assert_eq!(counter.direction, PortDirection::InOut);
    assert_eq!(counter.type_name, std::any::type_name::<i32>());
    assert_eq!(counter.value.downcast_ref::<i32>(), Some(&6));
    assert_eq!(counter.source, PortValueSource::Written);
}

#[test]
fn observers_not_requesting_port_values_receive_no_capture() {
    let recorder = DisabledRecorder::default();
    let updates = Arc::clone(&recorder.updates);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(recorder))
        .build(sleep(0))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(updates.lock().unwrap().is_empty());
}

#[test]
fn captured_port_values_are_flushed_when_tick_errors() {
    let recorder = PortRecorder::default();
    let updates = Arc::clone(&recorder.updates);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(recorder))
        .build(node(FailingProbe::default()))
        .unwrap();
    assert!(tree.tick_once().is_err());

    let updates = updates.lock().unwrap();
    assert_eq!(updates.len(), 1);
    let value = find_port(&updates[0].values, "value");
    assert_eq!(value.value.downcast_ref::<u32>(), Some(&1));
    assert_eq!(value.source, PortValueSource::Default);
    assert_eq!(value.direction, PortDirection::Input);
}
