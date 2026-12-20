//! Cross-validation against the official BehaviorTree.CPP v4.11.2 examples.
//!
//! Each test references its upstream example file and the adaptation points for this case; detailed results in
//! `docs/design/upstream-examples-cross-validation.md`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use playact2::*;
use playact2_logger::StatisticsObserver;
use playact2_script::{ScriptEnums, ScriptFactoryExt};
use playact2_xml::XmlLoader;

const MESSAGE_PORTS: &[PortManifest] = &[PortManifest::convertible::<String>(
    "message",
    PortDirection::Input,
)];

fn format_blackboard_value(ctx: &dyn NodeContext, raw: &str) -> Result<String, NodeError> {
    let key = if let Some(key) = raw.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        key
    } else if let Some(key) = raw.strip_prefix('=') {
        key
    } else {
        return Ok(raw.to_string());
    };
    let view = ctx
        .blackboard()
        .get_view(key)
        .cloned()
        .ok_or_else(|| NodeError::new(format!("blackboard entry '{key}' is missing")))?;
    if let Some(value) = view.downcast_ref::<String>() {
        return Ok(value.clone());
    }
    if let Some(value) = view.downcast_ref::<bool>() {
        return Ok(value.to_string());
    }
    macro_rules! numeric {
        ($($ty:ty),*) => {
            $(
                if let Some(value) = view.downcast_ref::<$ty>() {
                    return Ok(format!("{:.6}", *value as f64));
                }
            )*
        };
    }
    numeric!(i8, i16, i32, i64, u8, u16, u32, u64, f32, f64);
    Err(NodeError::new(format!(
        "unsupported message type {}",
        view.type_name()
    )))
}

/// Cross-validation adapter for upstream DummyNodes::SaySomething:
/// supports string literals and blackboard pointers (numbers are formatted with the upstream `std::to_string(double)` 6-decimal style).
fn register_say_something(factory: &mut Factory, name: &'static str, log: Arc<Mutex<Vec<String>>>) {
    factory
        .register_simple_action_with_ports(
            NodeManifestInfo::new(name, NodeKind::Action, MESSAGE_PORTS),
            move |ctx, ports| {
                let raw = ports
                    .raw("message")
                    .ok_or_else(|| NodeError::new("missing message port"))?
                    .to_string();
                let message = format_blackboard_value(ctx, &raw)?;
                log.lock().unwrap().push(format!("Robot says: {message}"));
                Ok(Status::Success)
            },
        )
        .unwrap();
}

// ---------------------------------------------------------------------------
// t01_build_your_first_tree.cpp
// ---------------------------------------------------------------------------
#[test]
fn upstream_t01_build_your_first_tree() {
    let xml = r#"
 <root PLAYACT_format="1" >
     <BehaviorTree ID="MainTree">
        <Sequence name="root_sequence">
            <CheckBattery   name="battery_ok"/>
            <OpenGripper    name="open_gripper"/>
            <ApproachObject name="approach_object"/>
            <CloseGripper   name="close_gripper"/>
        </Sequence>
     </BehaviorTree>
 </root>
"#;
    let log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let battery_log = Arc::clone(&log);
    factory
        .register_simple_condition("CheckBattery", move |_ctx| {
            battery_log.lock().unwrap().push("Battery: OK".to_string());
            Ok(Status::Success)
        })
        .unwrap();
    for (name, message) in [
        ("OpenGripper", "GripperInterface::open"),
        ("CloseGripper", "GripperInterface::close"),
    ] {
        let log = Arc::clone(&log);
        factory
            .register_simple_action(name, move |_ctx| {
                log.lock().unwrap().push(message.into());
                Ok(Status::Success)
            })
            .unwrap();
    }
    let approach_log = Arc::clone(&log);
    factory
        .register_simple_action("ApproachObject", move |ctx| {
            approach_log
                .lock()
                .unwrap()
                .push(format!("ApproachObject: {}", ctx.name()));
            Ok(Status::Success)
        })
        .unwrap();

    let def = XmlLoader::new().load(xml).unwrap();
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "Battery: OK",
            "GripperInterface::open",
            "ApproachObject: approach_object",
            "GripperInterface::close",
        ]
    );
}

// ---------------------------------------------------------------------------
// t02_basic_ports.cpp
// ---------------------------------------------------------------------------
const THINK_PORTS: &[PortManifest] = &[PortManifest::new::<String>("text", PortDirection::Output)];

#[test]
fn upstream_t02_basic_ports() {
    let xml = r#"
 <root PLAYACT_format="1" >
     <BehaviorTree ID="MainTree">
        <Sequence name="root">
            <SaySomething     message="hello" />
            <SaySomething2    message="this works too" />
            <ThinkWhatToSay   text="{the_answer}"/>
            <SaySomething2    message="{the_answer}" />
        </Sequence>
     </BehaviorTree>
 </root>
"#;
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    register_say_something(&mut factory, "SaySomething", Arc::clone(&log));
    let say2_log = Arc::clone(&log);
    factory
        .register_simple_action_with_ports(
            NodeManifestInfo::new("SaySomething2", NodeKind::Action, MESSAGE_PORTS),
            move |ctx, ports| {
                let raw = ports.raw("message").unwrap().to_string();
                let message = format_blackboard_value(ctx, &raw)?;
                say2_log
                    .lock()
                    .unwrap()
                    .push(format!("Robot says: {message}"));
                Ok(Status::Success)
            },
        )
        .unwrap();
    factory
        .register_simple_action_with_ports(
            NodeManifestInfo::new("ThinkWhatToSay", NodeKind::Action, THINK_PORTS),
            |ctx, ports| {
                ports.set(ctx, "text", "The answer is 42".to_string())?;
                Ok(Status::Success)
            },
        )
        .unwrap();

    let def = XmlLoader::new().load(xml).unwrap();
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "Robot says: hello",
            "Robot says: this works too",
            "Robot says: The answer is 42",
        ]
    );
    assert_eq!(
        tree.blackboard()
            .get(&Key::<String>::new("the_answer"))
            .unwrap(),
        Some("The answer is 42".into())
    );
}

// ---------------------------------------------------------------------------
// t03_generic_ports.cpp (port type conversion adapter)
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, PartialEq)]
struct Position2D {
    x: f64,
    y: f64,
}

impl PortValue for Position2D {
    fn from_port_str(text: &str) -> Result<Self, String> {
        let parts: Vec<&str> = text.split(';').collect();
        if parts.len() != 2 {
            return Err("invalid Position2D (expected x;y)".into());
        }
        Ok(Position2D {
            x: parts[0]
                .parse()
                .map_err(|err: std::num::ParseFloatError| err.to_string())?,
            y: parts[1]
                .parse()
                .map_err(|err: std::num::ParseFloatError| err.to_string())?,
        })
    }

    fn to_port_str(&self) -> Result<String, String> {
        Ok(format!("{};{}", self.x, self.y))
    }
}

const GOAL_PORTS: &[PortManifest] = &[PortManifest::new::<Position2D>(
    "goal",
    PortDirection::Output,
)];
const TARGET_PORTS: &[PortManifest] = &[PortManifest::convertible::<String>(
    "target",
    PortDirection::Input,
)];

#[test]
fn upstream_t03_generic_ports() {
    // Same as the upstream XML; the PrintTarget adapter handles blackboard strings like upstream convertFromString.
    let xml = r#"
 <root PLAYACT_format="1" >
     <BehaviorTree ID="MainTree">
        <Sequence name="root">
            <CalculateGoal   goal="{GoalPosition}" />
            <PrintTarget     target="{GoalPosition}" />
            <Script          code="let OtherGoal = &quot;-1;3&quot;" />
            <PrintTarget     target="{OtherGoal}" />
        </Sequence>
     </BehaviorTree>
 </root>
"#;
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.register_script_nodes(None).unwrap();
    factory
        .register_simple_action_with_ports(
            NodeManifestInfo::new("CalculateGoal", NodeKind::Action, GOAL_PORTS),
            |ctx, ports| {
                ports.set(ctx, "goal", Position2D { x: 1.1, y: 2.3 })?;
                Ok(Status::Success)
            },
        )
        .unwrap();
    let target_log = Arc::clone(&log);
    factory
        .register_simple_action_with_ports(
            NodeManifestInfo::new("PrintTarget", NodeKind::Action, TARGET_PORTS),
            move |ctx, ports| {
                let raw = ports.raw("target").unwrap();
                let key = raw
                    .strip_prefix('{')
                    .and_then(|s| s.strip_suffix('}'))
                    .unwrap_or(raw);
                let view = ctx
                    .blackboard()
                    .get_view(key)
                    .cloned()
                    .ok_or_else(|| NodeError::new(format!("missing target '{key}'")))?;
                if let Some(goal) = view.downcast_ref::<Position2D>() {
                    target_log.lock().unwrap().push(format!(
                        "Target positions: [ {:.1}, {:.1} ]",
                        goal.x, goal.y
                    ));
                } else if let Some(text) = view.downcast_ref::<String>() {
                    target_log
                        .lock()
                        .unwrap()
                        .push(format!("Converting string: \"{text}\""));
                    let parts: Vec<&str> = text.split(';').collect();
                    if parts.len() != 2 {
                        return Err(NodeError::new("invalid input"));
                    }
                    let x: f64 = parts[0].parse().map_err(|_| NodeError::new("invalid x"))?;
                    let y: f64 = parts[1].parse().map_err(|_| NodeError::new("invalid y"))?;
                    target_log
                        .lock()
                        .unwrap()
                        .push(format!("Target positions: [ {x:.1}, {y:.1} ]"));
                } else {
                    return Err(NodeError::new("unexpected target type"));
                }
                Ok(Status::Success)
            },
        )
        .unwrap();

    let def = XmlLoader::new().load(xml).unwrap();
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "Target positions: [ 1.1, 2.3 ]",
            "Converting string: \"-1;3\"",
            "Target positions: [ -1.0, 3.0 ]",
        ]
    );
    let stored = tree
        .blackboard()
        .get(&Key::<Position2D>::new("GoalPosition"))
        .unwrap();
    assert_eq!(stored, Some(Position2D { x: 1.1, y: 2.3 }));
}

// ---------------------------------------------------------------------------
// t04_reactive_sequence.cpp
// ---------------------------------------------------------------------------
const GOAL_STRING_PORTS: &[PortManifest] = &[PortManifest::convertible::<String>(
    "goal",
    PortDirection::Input,
)];

fn run_t04(xml: &str) -> (u32, u32, Vec<String>) {
    let battery_calls = Arc::new(Mutex::new(0u32));
    let move_calls = Arc::new(Mutex::new(0u32));
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let battery = Arc::clone(&battery_calls);
    factory
        .register_simple_condition("BatteryOK", move |_ctx| {
            *battery.lock().unwrap() += 1;
            Ok(Status::Success)
        })
        .unwrap();
    let moves = Arc::clone(&move_calls);
    factory
        .register_simple_action_with_ports(
            NodeManifestInfo::new("MoveBase", NodeKind::Action, GOAL_STRING_PORTS),
            move |ctx, ports| {
                let _goal: String = ports.get(ctx, "goal")?;
                let mut count = moves.lock().unwrap();
                *count += 1;
                if *count == 1 {
                    Ok(Status::Running)
                } else {
                    Ok(Status::Success)
                }
            },
        )
        .unwrap();
    register_say_something(&mut factory, "SaySomething", Arc::clone(&log));

    let def = XmlLoader::new().load(xml).unwrap();
    let mut tree = factory.instantiate_tree(&def).unwrap();
    let mut root_ticks = 0u32;
    let state = loop {
        root_ticks += 1;
        let state = tree.tick_once().unwrap();
        if state != NodeState::Running {
            break state;
        }
        assert!(root_ticks < 10, "tree did not finish");
    };
    assert_eq!(state, NodeState::Success);
    let log = log.lock().unwrap().clone();
    (*battery_calls.lock().unwrap(), root_ticks, log)
}

#[test]
fn upstream_t04_reactive_sequence() {
    let xml_sequence = r#"
 <root PLAYACT_format="1" >
     <BehaviorTree ID="MainTree">
        <Sequence name="root">
            <BatteryOK/>
            <SaySomething   message="mission started..." />
            <MoveBase       goal="1;2;3"/>
            <SaySomething   message="mission completed!" />
        </Sequence>
     </BehaviorTree>
 </root>
"#;
    let xml_reactive = r#"
 <root PLAYACT_format="1" >
     <BehaviorTree ID="MainTree">
        <ReactiveSequence name="root">
            <BatteryOK/>
            <Sequence>
                <SaySomething   message="mission started..." />
                <MoveBase       goal="1;2;3"/>
                <SaySomething   message="mission completed!" />
            </Sequence>
        </ReactiveSequence>
     </BehaviorTree>
 </root>
"#;
    let (battery_seq, ticks_seq, log_seq) = run_t04(xml_sequence);
    let (battery_react, ticks_react, log_react) = run_t04(xml_reactive);
    assert_eq!(battery_seq, 1, "Sequence evaluates BatteryOK once");
    assert_eq!(ticks_seq, 2);
    assert_eq!(ticks_react, 2);
    assert_eq!(
        battery_react, ticks_react,
        "ReactiveSequence evaluates BatteryOK at every tick"
    );
    let expected = vec![
        "Robot says: mission started...".to_string(),
        "Robot says: mission completed!".to_string(),
    ];
    assert_eq!(log_seq, expected);
    assert_eq!(log_react, expected);
}

// ---------------------------------------------------------------------------
// t06_subtree_port_remapping.cpp (adaptation: direct Script key writes changed to nodes with Output ports)
// ---------------------------------------------------------------------------
const RESULT_PORTS: &[PortManifest] =
    &[PortManifest::new::<String>("result", PortDirection::Output)];

#[test]
fn upstream_t06_subtree_port_remapping() {
    let xml = r#"
<root PLAYACT_format="1">
    <BehaviorTree ID="MainTree">
        <Sequence>
            <Script code="let move_goal = &quot;1;2;3&quot;" />
            <SubTree ID="MoveRobot" target="{move_goal}" result="{move_result}" />
            <SaySomething message="{move_result}"/>
        </Sequence>
    </BehaviorTree>

    <BehaviorTree ID="MoveRobot">
        <Fallback>
            <Sequence>
                <MoveBase  goal="{target}"/>
                <SetResult result="{result}" />
            </Sequence>
            <ForceFailure>
                <SetResult result="{result}" />
            </ForceFailure>
        </Fallback>
    </BehaviorTree>
</root>
"#;
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.register_script_nodes(None).unwrap();
    register_say_something(&mut factory, "SaySomething", Arc::clone(&log));
    factory
        .register_simple_action_with_ports(
            NodeManifestInfo::new("MoveBase", NodeKind::Action, GOAL_STRING_PORTS),
            |ctx, ports| {
                let goal: String = ports.get(ctx, "goal")?;
                if goal == "1;2;3" {
                    Ok(Status::Success)
                } else {
                    Ok(Status::Failure)
                }
            },
        )
        .unwrap();
    factory
        .register_simple_action_with_ports(
            NodeManifestInfo::new("SetResult", NodeKind::Action, RESULT_PORTS),
            |ctx, ports| {
                ports.set(ctx, "result", "goal reached".to_string())?;
                Ok(Status::Success)
            },
        )
        .unwrap();

    let loader = XmlLoader::new().with_main_tree("MainTree");
    let document = loader.load_document(xml).unwrap();
    let mut tree = factory.instantiate_tree(&document.main).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<String>::new("move_result"))
            .unwrap(),
        Some("goal reached".into())
    );
    assert_eq!(
        *log.lock().unwrap(),
        vec!["Robot says: goal reached".to_string()]
    );
}

// ---------------------------------------------------------------------------
// t07_load_multiple_xml.cpp
// ---------------------------------------------------------------------------
#[test]
fn upstream_t07_load_multiple_xml() {
    let xml_main = r#"
<root PLAYACT_format="1">
    <BehaviorTree ID="MainTree">
        <Sequence>
            <SaySomething message="starting MainTree" />
            <SubTree ID="SubA"/>
            <SubTree ID="SubB"/>
        </Sequence>
    </BehaviorTree>
</root>
"#;
    let xml_sub_a = r#"
<root PLAYACT_format="1">
    <BehaviorTree ID="SubA">
        <SaySomething message="Executing SubA" />
    </BehaviorTree>
</root>
"#;
    let xml_sub_b = r#"
<root PLAYACT_format="1">
    <BehaviorTree ID="SubB">
        <SaySomething message="Executing SubB" />
    </BehaviorTree>
</root>
"#;
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    register_say_something(&mut factory, "SaySomething", Arc::clone(&log));
    let loader = XmlLoader::new().with_runtime_subtrees();
    let sub_a = loader.load(xml_sub_a).unwrap();
    let sub_b = loader.load(xml_sub_b).unwrap();
    let main = loader.load(xml_main).unwrap();
    factory.register_tree_definition(sub_a.clone()).unwrap();
    factory.register_tree_definition(sub_b).unwrap();
    factory.register_tree_definition(main).unwrap();
    assert_eq!(
        factory.tree_definition_ids(),
        vec!["MainTree", "SubA", "SubB"]
    );

    let main_def = factory.tree_definition("MainTree").unwrap().clone();
    let mut main_tree = factory.instantiate_tree(&main_def).unwrap();
    assert_eq!(main_tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "Robot says: starting MainTree",
            "Robot says: Executing SubA",
            "Robot says: Executing SubB",
        ]
    );

    log.lock().unwrap().clear();
    let mut sub_a_tree = factory.instantiate_tree(&sub_a).unwrap();
    assert_eq!(sub_a_tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(*log.lock().unwrap(), vec!["Robot says: Executing SubA"]);
}

// ---------------------------------------------------------------------------
// t09_scripting.cpp (supports ID-less BehaviorTree via with_anonymous_trees)
// ---------------------------------------------------------------------------
#[test]
fn upstream_t09_scripting() {
    let xml = r#"
 <root PLAYACT_format="1">
     <BehaviorTree>
        <Sequence>
            <Script code="let msg = &quot;hello world&quot;" />
            <Script code="let A = THE_ANSWER; let B = 3.14; let color = RED" />
            <Precondition if="A&gt;-B &amp;&amp; color != BLUE" else="FAILURE">
                <Sequence>
                  <SaySomething message="{A}"/>
                  <SaySomething message="{B}"/>
                  <SaySomething message="{msg}"/>
                  <SaySomething message="{color}"/>
                </Sequence>
            </Precondition>
        </Sequence>
     </BehaviorTree>
 </root>
"#;
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let enums = Arc::new(
        ScriptEnums::new()
            .with_enum("RED", 1)
            .with_enum("BLUE", 2)
            .with_enum("GREEN", 3)
            .with_enum("THE_ANSWER", 42),
    );
    factory.register_script_nodes(Some(enums)).unwrap();
    register_say_something(&mut factory, "SaySomething", Arc::clone(&log));

    let def = XmlLoader::new().with_anonymous_trees().load(xml).unwrap();
    assert_eq!(def.id, "BehaviorTree_0");
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "Robot says: 42.000000",
            "Robot says: 3.140000",
            "Robot says: hello world",
            "Robot says: 1.000000",
        ]
    );
}

// ---------------------------------------------------------------------------
// t10_observer.cpp
// ---------------------------------------------------------------------------
#[test]
fn upstream_t10_observer() {
    let xml = r#"
<root PLAYACT_format="1">

    <BehaviorTree ID="MainTree">
        <Sequence>
            <Fallback>
                <AlwaysFailure name="failing_action"/>
                <SubTree ID="SubTreeA" name="mysub"/>
            </Fallback>
            <AlwaysSuccess name="last_action"/>
        </Sequence>
    </BehaviorTree>

    <BehaviorTree ID="SubTreeA">
        <Sequence>
            <AlwaysSuccess name="action_subA"/>
            <SubTree ID="SubTreeB" name="sub_nested"/>
            <SubTree ID="SubTreeB" />
        </Sequence>
    </BehaviorTree>

    <BehaviorTree ID="SubTreeB">
        <AlwaysSuccess name="action_subB"/>
    </BehaviorTree>

</root>
"#;
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let document = XmlLoader::new()
        .with_main_tree("MainTree")
        .load_document(xml)
        .unwrap();
    let observer = StatisticsObserver::new();
    let handle = observer.handle();
    let mut tree = factory
        .instantiate_tree_with(&document.main, |builder| {
            builder.with_observer(Box::new(observer))
        })
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let snapshot = tree.tree_snapshot();
    let last_action = snapshot
        .nodes
        .iter()
        .find(|node| node.name == "last_action")
        .expect("last_action node");
    let stats = handle
        .get_statistics_by_path(&last_action.full_path)
        .expect("last_action stats by path");
    assert_eq!(stats.transitions_count, 1);
    assert_eq!(stats.success, 1);
    assert_eq!(stats.failure, 0);

    let failing = snapshot
        .nodes
        .iter()
        .find(|node| node.name == "failing_action")
        .expect("failing_action node");
    assert_eq!(
        handle
            .get_statistics_by_path(&failing.full_path)
            .unwrap()
            .failure,
        1
    );

    let sub_b_nodes: Vec<&NodeSnapshot> = snapshot
        .nodes
        .iter()
        .filter(|node| node.name == "action_subB")
        .collect();
    assert_eq!(sub_b_nodes.len(), 2);
    for node in &sub_b_nodes {
        let stats = handle.get_statistics_by_uid(node.id).unwrap();
        assert_eq!(stats.success, 1);
        assert_eq!(
            handle.uid_to_path(node.id).as_deref(),
            Some(node.full_path.as_str())
        );
        assert_eq!(handle.path_to_uid(&node.full_path), Some(node.id));
    }

    let mut visited = 0;
    tree.apply_visitor(|_| visited += 1);
    assert_eq!(visited, snapshot.nodes.len());
}

// ---------------------------------------------------------------------------
// t15_nodes_mocking.cpp (adaptation: SubTree path prefix wildcards)
// ---------------------------------------------------------------------------
#[test]
fn upstream_t15_nodes_mocking() {
    let xml = r#"
<root PLAYACT_format="1">

  <BehaviorTree ID="MainTree">
    <Sequence>
      <SaySomething name="talk" message="hello world"/>

      <SubTree ID="MySub" name="mysub"/>

      <Script name="set_message" code="let msg = &quot;the original message&quot;" />
      <SaySomething message="{msg}"/>

      <Sequence name="counting">
        <SaySomething message="1"/>
        <SaySomething message="2"/>
        <SaySomething message="3"/>
      </Sequence>
    </Sequence>
  </BehaviorTree>

  <BehaviorTree ID="MySub">
    <Sequence>
      <AlwaysSuccess name="action_subA"/>
      <AlwaysSuccess name="action_subB"/>
    </Sequence>
  </BehaviorTree>

</root>
"#;
    let original_log = Arc::new(Mutex::new(Vec::new()));
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.register_script_nodes(None).unwrap();
    register_say_something(&mut factory, "SaySomething", Arc::clone(&original_log));

    let document = XmlLoader::new()
        .with_main_tree("MainTree")
        .load_document(xml)
        .unwrap();
    let mut original_tree = factory.instantiate_tree(&document.main).unwrap();
    assert_eq!(original_tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        *original_log.lock().unwrap(),
        vec![
            "Robot says: hello world",
            "Robot says: the original message",
            "Robot says: 1",
            "Robot says: 2",
            "Robot says: 3",
        ]
    );

    let substituted_log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    // Reusing the registered SaySomething cannot switch log targets, so register the substituted tree on a new factory.
    let mut substituted_factory = Factory::new();
    substituted_factory.register_builtins().unwrap();
    substituted_factory.register_script_nodes(None).unwrap();
    register_say_something(
        &mut substituted_factory,
        "SaySomething",
        Arc::clone(&substituted_log),
    );
    let dummy_action_log = Arc::clone(&substituted_log);
    substituted_factory
        .register_simple_action("DummyAction", move |ctx| {
            dummy_action_log.lock().unwrap().push(format!(
                "DummyAction substituting node with fullPath(): {}",
                ctx.full_path()
            ));
            Ok(Status::Success)
        })
        .unwrap();
    let dummy_say_log = Arc::clone(&substituted_log);
    substituted_factory
        .register_simple_action_with_ports(
            NodeManifestInfo::new("DummySaySomething", NodeKind::Action, MESSAGE_PORTS),
            move |ctx, ports| {
                let raw = ports.raw("message").unwrap().to_string();
                let message = format_blackboard_value(ctx, &raw)?;
                dummy_say_log
                    .lock()
                    .unwrap()
                    .push(format!("DummySaySomething: {message}"));
                Ok(Status::Success)
            },
        )
        .unwrap();

    // Adaptation points: upstream path wildcard `mysub/action_*` changed to `*mysub*/action_*` and
    // scripts use Rhai syntax (`let`) (see the cross-validation report).
    let json = r#"{
      "TestNodeConfigs": {
        "NewMessage": {
          "async_delay": 2000,
          "return_status": "SUCCESS",
          "post_script": "let msg = \"message SUBSTITUTED\""
        },
        "NoCounting": {
          "return_status": "SUCCESS"
        }
      },
      "SubstitutionRules": {
        "*mysub*/action_*": "DummyAction",
        "talk": "DummySaySomething",
        "set_message": "NewMessage",
        "counting": "NoCounting"
      }
    }"#;
    substituted_factory
        .load_test_node_substitutions(json)
        .unwrap();

    let clock = ManualClock::new();
    let mut tree = substituted_factory
        .instantiate_tree_with(&document.main, |builder| {
            builder.with_clock(Box::new(clock.clone()))
        })
        .unwrap();
    let mut pending_ticks = 0;
    let state = loop {
        let state = tree.tick_once().unwrap();
        if state != NodeState::Running {
            break state;
        }
        pending_ticks += 1;
        assert!(pending_ticks < 5, "async substitute did not complete");
        clock.advance(Duration::from_millis(2000));
    };
    assert_eq!(state, NodeState::Success);
    let entries = substituted_log.lock().unwrap().clone();
    assert_eq!(entries.len(), 4, "{entries:?}");
    assert_eq!(entries[0], "DummySaySomething: hello world");
    assert!(entries[1].contains("action_subA"), "{entries:?}");
    assert!(entries[2].contains("action_subB"), "{entries:?}");
    assert_eq!(entries[3], "Robot says: message SUBSTITUTED");
}

// ---------------------------------------------------------------------------
// t17_blackboard_backup.cpp
// ---------------------------------------------------------------------------
#[test]
fn upstream_t17_blackboard_backup() {
    let xml = r#"
<root PLAYACT_format="1">
  <BehaviorTree ID="MainTree">
    <Sequence>
      <Script code="let val_A = &quot;john&quot;" />
      <Script code="let val_B = 42" />
      <SaySomething message="{val_A}" />
      <SaySomething message="hello world" />
      <SubTree ID="Sub" val="{val_A}" _autoremap="true" />
      <SaySomething message="{reply}" />
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="Sub">
    <Sequence>
      <SaySomething message="{val}" />
      <SaySomething message="{val_B}" />
      <Script code="let reply = &quot;done&quot;" />
    </Sequence>
  </BehaviorTree>
</root>
"#;
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.register_script_nodes(None).unwrap();
    register_say_something(&mut factory, "SaySomething", Arc::clone(&log));

    let document = XmlLoader::new()
        .with_main_tree("MainTree")
        .load_document(xml)
        .unwrap();
    let mut tree = factory.instantiate_tree(&document.main).unwrap();
    let backup = tree.blackboard_backup();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let first_pass = log.lock().unwrap().clone();
    assert_eq!(
        first_pass,
        vec![
            "Robot says: john",
            "Robot says: hello world",
            "Robot says: john",
            "Robot says: 42.000000",
            "Robot says: done",
        ]
    );

    tree.restore_blackboard(&backup);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let entries = log.lock().unwrap().clone();
    assert_eq!(&entries[..first_pass.len()], first_pass.as_slice());
    assert_eq!(&entries[first_pass.len()..], first_pass.as_slice());
}

// ---------------------------------------------------------------------------
// t16_global_blackboard.cpp
// ---------------------------------------------------------------------------
#[test]
fn upstream_t16_global_blackboard() {
    // `@key` is the root/global blackboard prefix; playact2 uses a single shared blackboard, so
    // `@key` and `key` are the same entry. Script syntax is adapted to Rhai (`let`).
    let xml = r#"
<root PLAYACT_format="1">
  <BehaviorTree ID="MainTree">
    <Sequence>
      <PrintNumber name="main_print" val="{@value}" />
      <SubTree ID="MySub" />
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="MySub">
    <Sequence>
      <PrintNumber name="sub_print" val="{@value}" />
      <Script code="let value_sqr = @value * @value" />
    </Sequence>
  </BehaviorTree>
</root>
"#;
    let seen = Arc::new(Mutex::new(Vec::<i64>::new()));
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.register_script_nodes(None).unwrap();
    const PRINT_PORTS: &[PortManifest] = &[PortManifest::convertible::<i64>(
        "val",
        PortDirection::Input,
    )];
    let manifest = NodeManifestInfo::new("PrintNumber", NodeKind::Action, PRINT_PORTS);
    let seen_cb = Arc::clone(&seen);
    factory
        .register_simple_action_with_ports(manifest, move |ctx, ports| {
            let val: i64 = ports.get(ctx, "val")?;
            seen_cb.lock().unwrap().push(val);
            Ok(Status::Success)
        })
        .unwrap();

    let document = XmlLoader::new()
        .with_main_tree("MainTree")
        .load_document(xml)
        .unwrap();
    let mut tree = factory.instantiate_tree(&document.main).unwrap();
    for i in 1..=3i64 {
        tree.blackboard_mut()
            .set(&Key::<i64>::new("value"), i)
            .unwrap();
        assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
        assert_eq!(
            tree.blackboard()
                .get(&Key::<i64>::new("value_sqr"))
                .unwrap(),
            Some(i * i)
        );
    }
    assert_eq!(*seen.lock().unwrap(), vec![1, 1, 2, 2, 3, 3]);
}
