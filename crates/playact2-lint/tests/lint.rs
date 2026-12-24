use playact2::Factory;
use playact2_lint::{Diagnostic, LintConfig, LintReport, Linter, Severity, lint_xml, rules};

fn by_rule<'a>(report: &'a LintReport, rule: &str) -> Vec<&'a Diagnostic> {
    report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule == rule)
        .collect()
}

fn one<'a>(report: &'a LintReport, rule: &str) -> &'a Diagnostic {
    let found = by_rule(report, rule);
    assert_eq!(
        found.len(),
        1,
        "expected exactly one {rule} diagnostic, got: {:#?}",
        report.diagnostics
    );
    found[0]
}

fn assert_known_rules(report: &LintReport) {
    for diagnostic in &report.diagnostics {
        assert!(
            rules().iter().any(|rule| rule.id == diagnostic.rule),
            "unknown rule id in diagnostic: {diagnostic:?}"
        );
    }
}

#[test]
fn clean_tree_has_no_diagnostics() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <AlwaysSuccess name="a"/>
      <AlwaysSuccess name="b"/>
    </Sequence>
  </BehaviorTree>
</root>"#;
    let report = lint_xml(xml);
    assert_known_rules(&report);
    assert!(report.is_clean(), "{:#?}", report.diagnostics);
    assert_eq!(report.error_count(), 0);
    assert_eq!(report.warning_count(), 0);
    assert_eq!(report.info_count(), 0);
    assert!(!report.has_errors());
    assert!(!report.has_warnings());
}

#[test]
fn parse_errors_are_reported_with_position() {
    let report = lint_xml("<root PLAYACT_format=\"1\"><BehaviorTree ID=\"Main\">");
    let diagnostic = one(&report, "xml-parse-error");
    assert_eq!(diagnostic.severity, Severity::Error);
    assert!(diagnostic.line >= 1);
    assert!(diagnostic.column >= 1);
    assert!(report.has_errors());
    assert_known_rules(&report);
}

#[test]
fn root_element_and_format_are_validated() {
    let missing = lint_xml(
        r#"<root><BehaviorTree ID="Main"><AlwaysSuccess name="a"/></BehaviorTree></root>"#,
    );
    let diagnostic = one(&missing, "root-format");
    assert_eq!(diagnostic.severity, Severity::Error);
    assert_eq!(diagnostic.line, 1);
    assert!(diagnostic.message.contains("PLAYACT_format"));

    let wrong_version = lint_xml(
        r#"<root PLAYACT_format="2"><BehaviorTree ID="Main"><AlwaysSuccess name="a"/></BehaviorTree></root>"#,
    );
    let diagnostic = one(&wrong_version, "root-format");
    assert!(diagnostic.message.contains("PLAYACT_format"));

    let wrong_root = lint_xml(r#"<foo PLAYACT_format="1"/>"#);
    let diagnostic = one(&wrong_root, "root-format");
    assert!(diagnostic.message.contains("<root>"));

    let wrong_version_positions = lint_xml(
        "<root PLAYACT_format=\"2\">\n  <BehaviorTree ID=\"Main\">\n    <AlwaysSuccess name=\"a\"/>\n  </BehaviorTree>\n</root>",
    );
    let diagnostic = one(&wrong_version_positions, "root-format");
    assert_eq!(diagnostic.line, 1);
    assert_eq!(diagnostic.column, 1);
}

#[test]
fn invalid_child_counts_are_errors_for_builtins_and_models() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <TreeNodesModel>
    <Action ID="CustomAction"/>
    <Decorator ID="CustomDec"/>
  </TreeNodesModel>
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <Sequence name="empty"/>
      <Inverter name="no_child"/>
      <AlwaysSuccess name="leaf"><AlwaysSuccess name="nested"/></AlwaysSuccess>
      <IfThenElse name="ite"><AlwaysSuccess name="only"/></IfThenElse>
      <Switch2 name="sw"><AlwaysSuccess name="c1"/><AlwaysSuccess name="c2"/></Switch2>
      <CustomAction name="custom_a"><AlwaysSuccess name="ca_child"/></CustomAction>
      <CustomDec name="custom_d"/>
    </Sequence>
  </BehaviorTree>
</root>"#;
    let report = lint_xml(xml);
    assert_known_rules(&report);
    let diagnostics = by_rule(&report, "invalid-child-count");
    assert_eq!(diagnostics.len(), 7, "{diagnostics:#?}");
    for diagnostic in &diagnostics {
        assert_eq!(diagnostic.severity, Severity::Error);
    }
    let paths: Vec<&str> = diagnostics
        .iter()
        .filter_map(|diagnostic| diagnostic.node_path.as_deref())
        .collect();
    for expected in [
        "Main/root/empty",
        "Main/root/no_child",
        "Main/root/leaf",
        "Main/root/ite",
        "Main/root/sw",
        "Main/root/custom_a",
        "Main/root/custom_d",
    ] {
        assert!(
            paths.contains(&expected),
            "missing path {expected}: {paths:?}"
        );
    }

    let two_roots = lint_xml(
        r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <AlwaysSuccess name="a"/>
    <AlwaysSuccess name="b"/>
  </BehaviorTree>
</root>"#,
    );
    assert_eq!(by_rule(&two_roots, "invalid-child-count").len(), 1);

    let try_catch = lint_xml(
        r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main"><TryCatch name="tc"><AlwaysSuccess name="only"/></TryCatch></BehaviorTree>
</root>"#,
    );
    assert_eq!(by_rule(&try_catch, "invalid-child-count").len(), 1);
}

#[test]
fn explicit_node_tags_require_id() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main"><Action name="x"/></BehaviorTree>
</root>"#;
    let report = lint_xml(xml);
    let diagnostic = one(&report, "invalid-node");
    assert_eq!(diagnostic.severity, Severity::Error);
    assert!(diagnostic.message.contains("ID"), "{diagnostic:?}");
}

#[test]
fn duplicate_tree_and_model_ids_are_errors() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <TreeNodesModel>
    <Action ID="DupModel"/>
    <Action ID="DupModel"/>
  </TreeNodesModel>
  <BehaviorTree ID="Main">
    <Sequence name="root"><AlwaysSuccess name="a"/></Sequence>
  </BehaviorTree>
  <BehaviorTree ID="Main">
    <AlwaysSuccess name="b"/>
  </BehaviorTree>
</root>"#;
    let report = lint_xml(xml);
    assert_known_rules(&report);
    let model = one(&report, "duplicate-model-id");
    assert_eq!(model.severity, Severity::Error);
    assert_eq!(model.line, 4);
    assert!(model.message.contains("DupModel"));

    let tree = one(&report, "duplicate-tree-id");
    assert_eq!(tree.severity, Severity::Error);
    assert_eq!(tree.line, 9);
    assert!(tree.message.contains("Main"));
}

#[test]
fn duplicate_sibling_instance_names_are_warnings() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <AlwaysSuccess name="same"/>
      <AlwaysSuccess name="same"/>
      <AlwaysSuccess/>
      <AlwaysSuccess/>
    </Sequence>
  </BehaviorTree>
</root>"#;
    let report = lint_xml(xml);
    assert_known_rules(&report);
    let diagnostics = by_rule(&report, "duplicate-sibling-name");
    assert_eq!(diagnostics.len(), 2, "{diagnostics:#?}");
    assert_eq!(diagnostics[0].severity, Severity::Warning);
    assert_eq!(diagnostics[0].line, 5);
    assert_eq!(diagnostics[0].node_path.as_deref(), Some("Main/root/same"));
    assert!(diagnostics[0].message.contains("same"));
    assert!(diagnostics[0].message.contains("line 4"));
    assert_eq!(diagnostics[1].line, 7);
    assert_eq!(
        diagnostics[1].node_path.as_deref(),
        Some("Main/root/AlwaysSuccess")
    );
}

#[test]
fn unreachable_siblings_are_warnings() {
    let sequence = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <AlwaysFailure name="stop"/>
      <AlwaysSuccess name="unreachable"/>
      <Inverter name="inv"><AlwaysSuccess name="inner"/></Inverter>
    </Sequence>
  </BehaviorTree>
</root>"#;
    let report = lint_xml(sequence);
    assert_known_rules(&report);
    let diagnostics = by_rule(&report, "unreachable-sibling");
    assert_eq!(diagnostics.len(), 2, "{diagnostics:#?}");
    assert_eq!(diagnostics[0].severity, Severity::Warning);
    assert_eq!(diagnostics[0].line, 5);
    assert_eq!(
        diagnostics[0].node_path.as_deref(),
        Some("Main/root/unreachable")
    );
    assert_eq!(diagnostics[1].line, 6);

    let fallback = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Fallback name="fb">
      <AlwaysSuccess name="ok"/>
      <AlwaysFailure name="dead"/>
    </Fallback>
  </BehaviorTree>
</root>"#;
    let report = lint_xml(fallback);
    let diagnostics = by_rule(&report, "unreachable-sibling");
    assert_eq!(diagnostics.len(), 1, "{diagnostics:#?}");
    assert_eq!(diagnostics[0].line, 5);
    assert_eq!(diagnostics[0].node_path.as_deref(), Some("Main/fb/dead"));
}

#[test]
fn style_and_redundancy_lints_are_info() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence>
      <Inverter>
        <Inverter>
          <AlwaysSuccess name="leaf"/>
        </Inverter>
      </Inverter>
    </Sequence>
  </BehaviorTree>
</root>"#;
    let report = lint_xml(xml);
    assert_known_rules(&report);
    let unnamed = by_rule(&report, "unnamed-composite");
    assert_eq!(unnamed.len(), 3, "{unnamed:#?}");
    assert!(unnamed.iter().all(|d| d.severity == Severity::Info));

    let single = one(&report, "redundant-single-child-composite");
    assert_eq!(single.severity, Severity::Info);
    assert_eq!(single.node_path.as_deref(), Some("Main/Sequence"));
    assert!(single.hint.is_some());

    let double = one(&report, "double-inverter");
    assert_eq!(double.severity, Severity::Info);
    assert_eq!(double.line, 4);
    assert_eq!(double.node_path.as_deref(), Some("Main/Sequence/Inverter"));
}

#[test]
fn deprecated_node_switch_duplicates_and_impossible_thresholds() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <TreeNodesModel>
    <Decorator ID="ConsumeQueue"/>
  </TreeNodesModel>
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <ConsumeQueue name="cq"><AlwaysSuccess name="item"/></ConsumeQueue>
      <Switch2 name="sw" case_1="a" case_2="a">
        <AlwaysSuccess name="c1"/>
        <AlwaysSuccess name="c2"/>
        <AlwaysSuccess name="def"/>
      </Switch2>
      <Parallel name="par" success_count="5" failure_count="1">
        <AlwaysSuccess name="p1"/>
        <AlwaysSuccess name="p2"/>
      </Parallel>
      <ParallelAll name="all" max_failures="3">
        <AlwaysSuccess name="pa1"/>
        <AlwaysSuccess name="pa2"/>
      </ParallelAll>
      <Parallel name="ok_neg" success_count="-1" failure_count="1">
        <AlwaysSuccess name="ok1"/>
        <AlwaysSuccess name="ok2"/>
      </Parallel>
    </Sequence>
  </BehaviorTree>
</root>"#;
    let report = lint_xml(xml);
    assert_known_rules(&report);
    let deprecated = one(&report, "deprecated-node");
    assert_eq!(deprecated.severity, Severity::Warning);
    assert_eq!(deprecated.node_path.as_deref(), Some("Main/root/cq"));
    assert!(deprecated.message.contains("ConsumeQueue"));

    let switch = one(&report, "duplicate-switch-case");
    assert_eq!(switch.severity, Severity::Warning);
    assert_eq!(switch.node_path.as_deref(), Some("Main/root/sw"));
    assert!(switch.message.contains("case_1"));
    assert!(switch.message.contains("case_2"));

    let thresholds = by_rule(&report, "impossible-threshold");
    assert_eq!(thresholds.len(), 2, "{thresholds:#?}");
    assert!(thresholds.iter().all(|d| d.severity == Severity::Error));
    assert!(
        thresholds
            .iter()
            .any(|d| d.node_path.as_deref() == Some("Main/root/par")
                && d.message.contains("success_count"))
    );
    assert!(
        thresholds
            .iter()
            .any(|d| d.node_path.as_deref() == Some("Main/root/all")
                && d.message.contains("max_failures"))
    );
}

#[test]
fn subtree_references_unused_trees_and_main_tree() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <SubTree ID="Sub"/>
      <SubTree ID="Missing"/>
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="Sub">
    <AlwaysSuccess name="sub_ok"/>
  </BehaviorTree>
  <BehaviorTree ID="Orphan">
    <AlwaysSuccess name="orphan_ok"/>
  </BehaviorTree>
</root>"#;
    let report = lint_xml(xml);
    assert_known_rules(&report);
    let undefined = one(&report, "undefined-subtree");
    assert_eq!(undefined.severity, Severity::Warning);
    assert!(undefined.message.contains("Missing"));
    assert_eq!(undefined.node_path.as_deref(), Some("Main/root/Missing"));

    let unused = one(&report, "unused-tree");
    assert_eq!(unused.severity, Severity::Info);
    assert!(unused.message.contains("Orphan"));

    let with_include = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <include path="other.xml"/>
  <BehaviorTree ID="Main">
    <Sequence name="root"><SubTree ID="External"/></Sequence>
  </BehaviorTree>
</root>"#;
    assert!(by_rule(&lint_xml(with_include), "undefined-subtree").is_empty());

    let undefined_main = r#"<root PLAYACT_format="1" main_tree_to_execute="Ghost">
  <BehaviorTree ID="Main"><AlwaysSuccess name="a"/></BehaviorTree>
</root>"#;
    let undefined_main_report = lint_xml(undefined_main);
    let error = one(&undefined_main_report, "undefined-main-tree");
    assert_eq!(error.severity, Severity::Error);
    assert!(error.message.contains("Ghost"));
}

#[test]
fn config_disables_rules_and_report_renders_and_serializes() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence>
      <Inverter>
        <Inverter>
          <AlwaysSuccess name="leaf"/>
        </Inverter>
      </Inverter>
    </Sequence>
  </BehaviorTree>
</root>"#;

    let linter = Linter::new()
        .with_disabled_rule("unnamed-composite")
        .with_disabled_rule("redundant-single-child-composite");
    let report = linter.lint_xml(xml);
    assert_eq!(by_rule(&report, "unnamed-composite").len(), 0);
    assert_eq!(
        by_rule(&report, "redundant-single-child-composite").len(),
        0
    );
    assert_eq!(by_rule(&report, "double-inverter").len(), 1);
    assert_eq!(report.info_count(), 1);
    assert!(!report.is_clean());

    let rendered = report.render(Some("tree.xml"));
    assert!(rendered.contains("tree.xml:4:7"), "{rendered}");
    assert!(rendered.contains("info[double-inverter]"), "{rendered}");
    assert!(rendered.contains("Main/Sequence/Inverter"), "{rendered}");
    assert!(rendered.contains("help:"), "{rendered}");

    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["diagnostics"][0]["rule"], "double-inverter");
    assert_eq!(json["diagnostics"][0]["severity"], "info");
    assert_eq!(json["diagnostics"][0]["line"], 4);
    assert_eq!(
        json["diagnostics"][0]["node_path"],
        "Main/Sequence/Inverter"
    );

    let config = LintConfig::new().disable("double-inverter");
    let clean = Linter::with_config(config).lint_xml(xml);
    assert_eq!(clean.error_count(), 0);
    assert_eq!(clean.warning_count(), 0);

    let factory = {
        let mut factory = Factory::new();
        factory.register_builtins().unwrap();
        factory
    };
    let from_factory = Linter::new().with_factory(factory).lint_xml(xml);
    assert!(from_factory.info_count() >= 1);
}

#[test]
fn lint_file_reads_files_and_reports_io_errors() {
    let dir = std::env::temp_dir().join(format!(
        "playact2-lint-lib-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("clean.xml");
    std::fs::write(
        &path,
        r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main"><AlwaysSuccess name="a"/></BehaviorTree>
</root>"#,
    )
    .unwrap();

    let report = Linter::new().lint_file(&path).unwrap();
    assert!(report.is_clean(), "{:#?}", report.diagnostics);

    let err = Linter::new()
        .lint_file(dir.join("missing.xml"))
        .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rule_registry_lists_all_rules_with_unique_ids() {
    let registered = rules();
    assert!(registered.len() >= 15, "{registered:#?}");
    let mut ids: Vec<&str> = registered.iter().map(|rule| rule.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), registered.len(), "duplicate rule ids");
    for rule in registered {
        assert!(!rule.description.is_empty(), "{rule:?}");
    }
    for expected in [
        "xml-parse-error",
        "root-format",
        "invalid-node",
        "invalid-child-count",
        "duplicate-tree-id",
        "duplicate-model-id",
        "impossible-threshold",
        "undefined-main-tree",
        "duplicate-sibling-name",
        "unreachable-sibling",
        "undefined-subtree",
        "deprecated-node",
        "duplicate-switch-case",
        "unnamed-composite",
        "redundant-single-child-composite",
        "double-inverter",
        "unused-tree",
    ] {
        assert!(ids.contains(&expected), "missing rule {expected}");
    }
}
