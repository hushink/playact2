use std::time::Duration;

use playact2::*;
use playact2_runtime_xml::{RuntimeXmlError, RuntimeXmlObserver};
use playact2_xml::XmlLoader;

#[test]
fn live_xml_reflects_structure_and_state_updates() {
    let clock = ManualClock::new();
    let observer = RuntimeXmlObserver::new();
    let handle = observer.clone();
    let mut tree = TreeBuilder::new()
        .named("Main")
        .with_clock(Box::new(clock.clone()))
        .with_observer(Box::new(observer))
        .build(
            seq()
                .named("root")
                .child(sleep(50).named("wait"))
                .child(action_fn("do", |_| Ok(Status::Success))),
        )
        .unwrap();

    let xml = handle.render_xml().unwrap();
    assert!(
        xml.starts_with(
            "<root PLAYACT_format=\"1\" main_tree_to_execute=\"Main\" tick_seq=\"0\" root_state=\"idle\">\n"
        ),
        "{xml}"
    );
    assert!(xml.contains("  <BehaviorTree ID=\"Main\">\n"), "{xml}");
    assert!(
        xml.contains("    <Sequence name=\"root\" _id=\"0\" _state=\"idle\">\n"),
        "{xml}"
    );
    assert!(
        xml.contains("      <Sleep name=\"wait\" msec=\"50\" _id=\"1\" _state=\"idle\"/>\n"),
        "{xml}"
    );
    assert!(
        xml.contains("      <Action name=\"do\" _id=\"2\" _state=\"idle\"/>\n"),
        "{xml}"
    );
    assert!(
        xml.ends_with("    </Sequence>\n  </BehaviorTree>\n</root>\n"),
        "{xml}"
    );

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    let xml = handle.render_xml().unwrap();
    assert!(
        xml.contains("tick_seq=\"1\" root_state=\"running\""),
        "{xml}"
    );
    assert!(
        xml.contains("<Sequence name=\"root\" _id=\"0\" _state=\"running\">"),
        "{xml}"
    );
    assert!(
        xml.contains("<Sleep name=\"wait\" msec=\"50\" _id=\"1\" _state=\"running\"/>"),
        "{xml}"
    );
    assert!(
        xml.contains("<Action name=\"do\" _id=\"2\" _state=\"idle\"/>"),
        "{xml}"
    );

    clock.advance(Duration::from_millis(50));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let xml = handle.render_xml().unwrap();
    assert!(
        xml.contains("tick_seq=\"2\" root_state=\"success\""),
        "{xml}"
    );
    assert!(
        xml.contains("<Sequence name=\"root\" _id=\"0\" _state=\"success\">"),
        "{xml}"
    );
    assert!(
        xml.contains("<Sleep name=\"wait\" msec=\"50\" _id=\"1\" _state=\"idle\"/>"),
        "{xml}"
    );
    assert!(
        xml.contains("<Action name=\"do\" _id=\"2\" _state=\"idle\"/>"),
        "{xml}"
    );
}

#[test]
fn live_xml_escapes_attribute_values_and_is_well_formed() {
    let observer = RuntimeXmlObserver::new();
    let handle = observer.clone();
    let _tree = TreeBuilder::new()
        .named("Main")
        .with_observer(Box::new(observer))
        .build(
            seq()
                .named("r&d")
                .child(set_blackboard("msg", "a&b\"<").named("set")),
        )
        .unwrap();

    let xml = handle.render_xml().unwrap();
    assert!(xml.contains("name=\"r&amp;d\""), "{xml}");
    assert!(xml.contains("value=\"a&amp;b&quot;&lt;\""), "{xml}");
    roxmltree::Document::parse(&xml).expect("live XML must be well-formed");
}

#[test]
fn definition_xml_round_trips_for_tree_builder_metadata() {
    let observer = RuntimeXmlObserver::new();
    let handle = observer.clone();
    let mut tree = TreeBuilder::new()
        .named("Main")
        .with_observer(Box::new(observer))
        .build(
            seq()
                .named("root")
                .child(set_blackboard("answer", "42").named("set"))
                .child(always_success().named("ok")),
        )
        .unwrap();

    let definition = handle.tree_definition().unwrap();
    assert_eq!(definition.id, "Main");
    let xml = handle.render_definition_xml().unwrap();
    assert!(
        xml.starts_with("<root PLAYACT_format=\"1\" main_tree_to_execute=\"Main\">\n"),
        "{xml}"
    );
    assert!(xml.contains("<Sequence name=\"root\">"), "{xml}");
    assert!(
        xml.contains("<SetBlackboard name=\"set\" value=\"42\" output_key=\"answer\" />"),
        "{xml}"
    );
    assert!(xml.contains("<AlwaysSuccess name=\"ok\" />"), "{xml}");
    assert!(!xml.contains("_state"), "{xml}");
    assert!(!xml.contains("_id="), "{xml}");

    let reloaded_def = XmlLoader::new().load(&xml).unwrap();
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let mut reloaded = factory.instantiate_tree(&reloaded_def).unwrap();
    assert_eq!(reloaded.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        reloaded
            .blackboard()
            .get(&Key::<String>::new("answer"))
            .unwrap(),
        Some("42".to_string())
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn factory_instantiated_tree_with_subtree_exports_and_round_trips() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
        .register_tree_definition(TreeDefinition::new(
            "Sub",
            NodeDef::new("AlwaysSuccess").with_instance_name("sub_ok"),
        ))
        .unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence")
            .with_instance_name("root")
            .with_child(
                NodeDef::new("Sleep")
                    .with_instance_name("wait")
                    .with_port("msec", "50"),
            )
            .with_child(NodeDef::subtree_ref("Sub").with_instance_name("call")),
    );

    let observer = RuntimeXmlObserver::new();
    let handle = observer.clone();
    let _tree = factory
        .instantiate_tree_with(&def, |builder| builder.with_observer(Box::new(observer)))
        .unwrap();

    let live = handle.render_xml().unwrap();
    assert!(live.contains("<SubTree name=\"call\" ID=\"Sub\""), "{live}");
    assert!(live.contains("name=\"wait\" msec=\"50\""), "{live}");

    let xml = handle.render_definition_xml().unwrap();
    assert!(xml.contains("<Sleep name=\"wait\" msec=\"50\" />"), "{xml}");
    assert!(
        xml.contains("<SubTree ID=\"Sub\" name=\"call\" />"),
        "{xml}"
    );
    assert!(xml.contains("<BehaviorTree ID=\"Sub\">"), "{xml}");
    let reloaded = XmlLoader::new().load(&xml).unwrap();
    assert_eq!(reloaded.id, "Main");
}

#[test]
fn definition_errors_cover_not_ready_missing_id_and_missing_registration_name() {
    let empty = RuntimeXmlObserver::new();
    assert!(empty.render_xml().is_none());
    assert_eq!(
        empty.tree_definition().unwrap_err(),
        RuntimeXmlError::NotReady
    );
    assert_eq!(
        empty.render_definition_xml().unwrap_err(),
        RuntimeXmlError::NotReady
    );

    let unnamed_observer = RuntimeXmlObserver::new();
    let unnamed = unnamed_observer.clone();
    let _unnamed_tree = TreeBuilder::new()
        .with_observer(Box::new(unnamed_observer))
        .build(always_success().named("ok"))
        .unwrap();
    let live = unnamed.render_xml().unwrap();
    assert!(
        live.starts_with("<root PLAYACT_format=\"1\" tick_seq=\"0\""),
        "{live}"
    );
    assert!(live.contains("  <BehaviorTree>\n"), "{live}");
    assert_eq!(
        unnamed.render_definition_xml().unwrap_err(),
        RuntimeXmlError::MissingTreeId
    );

    let closure_observer = RuntimeXmlObserver::new();
    let closure = closure_observer.clone();
    let _closure_tree = TreeBuilder::new()
        .named("Main")
        .with_observer(Box::new(closure_observer))
        .build(action_fn("do", |_| Ok(Status::Success)))
        .unwrap();
    assert!(closure.render_xml().is_some());
    assert!(matches!(
        closure.render_definition_xml().unwrap_err(),
        RuntimeXmlError::MissingRegistrationName { node } if node == "do"
    ));
}

#[test]
fn observer_added_at_runtime_and_broadcast_refresh_live_xml() {
    let mut tree = TreeBuilder::new()
        .named("Main")
        .build(seq().named("root").child(always_success().named("ok")))
        .unwrap();
    let observer = RuntimeXmlObserver::new();
    let handle = observer.clone();
    tree.add_observer(Box::new(observer));

    let xml = handle.render_xml().unwrap();
    assert!(xml.contains("main_tree_to_execute=\"Main\""), "{xml}");
    assert!(xml.contains(r#"<BehaviorTree ID="Main">"#), "{xml}");
    tree.broadcast_tree_snapshot();
    assert!(handle.render_xml().is_some());
}
