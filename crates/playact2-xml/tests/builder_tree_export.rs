use playact2::*;
use playact2_xml::{XmlLoader, write_tree_xml};

fn factory() -> Factory {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
}

#[test]
fn write_tree_xml_serializes_tree_builder_tree_and_round_trips() {
    let factory = factory();
    let mut tree = TreeBuilder::new()
        .named("Main")
        .build(
            seq()
                .named("root")
                .child(
                    parallel(2, 1)
                        .named("par")
                        .child(always_success().named("a"))
                        .child(always_success().named("b"))
                        .child(always_failure().named("c")),
                )
                .child(
                    repeat(3)
                        .named("again")
                        .child(always_success().named("work")),
                ),
        )
        .unwrap();

    let xml = write_tree_xml(&tree, &factory, false, false).unwrap();
    assert!(xml.contains(r#"<BehaviorTree ID="Main">"#), "{xml}");
    assert!(xml.contains("<Sequence"), "{xml}");
    assert!(xml.contains(r#"success_count="2""#), "{xml}");
    assert!(xml.contains(r#"failure_count="1""#), "{xml}");
    assert!(xml.contains(r#"num_cycles="3""#), "{xml}");
    assert!(
        xml.contains(r#"<Parallel name="par" success_count="2" failure_count="1""#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<Repeat name="again" num_cycles="3""#),
        "{xml}"
    );

    let def = XmlLoader::new().load(&xml).unwrap();
    assert_eq!(def.id, "Main");
    let mut reloaded = factory.instantiate_tree(&def).unwrap();
    assert_eq!(reloaded.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn write_tree_xml_serializes_all_parameterized_builder_helpers() {
    let factory = factory();
    let tree = TreeBuilder::new()
        .named("Main")
        .build(
            seq()
                .named("root")
                .child(sleep(50).named("nap"))
                .child(timeout(25).named("limit").child(always_success()))
                .child(delay(10).named("wait").child(always_success()))
                .child(run_once(false).named("once").child(always_success()))
                .child(
                    try_catch(true)
                        .named("guard")
                        .child(always_success())
                        .child(always_success()),
                )
                .child(parallel_all(2).named("all").child(always_success()))
                .child(
                    retry_until_successful(4)
                        .named("retry")
                        .child(always_success()),
                )
                .child(set_blackboard("answer", "42").named("set"))
                .child(unset_blackboard("answer").named("unset"))
                .child(was_entry_updated("answer").named("updated"))
                .child(
                    skip_unless_updated("answer")
                        .named("skip")
                        .child(always_success()),
                )
                .child(
                    wait_value_update("answer")
                        .named("wait_update")
                        .child(always_success()),
                )
                .child(
                    manual_selector(false, "0")
                        .named("pick")
                        .child(always_success()),
                )
                .child(async_sequence().named("async_seq").child(always_success())),
        )
        .unwrap();

    let xml = write_tree_xml(&tree, &factory, false, false).unwrap();
    for needle in [
        r#"<Sleep name="nap" msec="50""#,
        r#"<Timeout name="limit" msec="25""#,
        r#"<Delay name="wait" delay_msec="10""#,
        r#"<RunOnce name="once" then_skip="false""#,
        r#"<TryCatch name="guard" catch_on_halt="true""#,
        r#"<ParallelAll name="all" max_failures="2""#,
        r#"<RetryUntilSuccessful name="retry" num_attempts="4""#,
        r#"<SetBlackboard name="set""#,
        r#"output_key="answer""#,
        r#"<UnsetBlackboard name="unset" key="answer""#,
        r#"<WasEntryUpdated name="updated" entry="answer""#,
        r#"<SkipUnlessUpdated name="skip" entry="answer""#,
        r#"<WaitValueUpdate name="wait_update" entry="answer""#,
        r#"<ManualSelector name="pick""#,
        r#"<AsyncSequence name="async_seq""#,
    ] {
        assert!(xml.contains(needle), "missing {needle:?} in:\n{xml}");
    }
    XmlLoader::new().load(&xml).unwrap();
}

#[test]
fn write_tree_xml_rejects_closure_nodes_without_definition_name() {
    let factory = factory();
    let tree = TreeBuilder::new()
        .named("Main")
        .build(action_fn("do", |_| Ok(Status::Success)))
        .unwrap();
    let err = write_tree_xml(&tree, &factory, false, false).unwrap_err();
    assert!(err.to_string().contains("registration"), "{err}");
}
