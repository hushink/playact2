//! XML linter for `playact2` behavior trees.
//!
//! `playact2-xml` provides hard load/verify checks; this crate adds semantic, structural, and
//! style diagnostics with source positions, severities, rule ids, and an optional CLI.
//!
//! ```
//! use playact2_lint::lint_xml;
//!
//! let report = lint_xml(r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
//!   <BehaviorTree ID="Main">
//!     <Sequence name="root">
//!       <AlwaysFailure name="stop"/>
//!       <AlwaysSuccess name="unreachable"/>
//!     </Sequence>
//!   </BehaviorTree>
//! </root>"#);
//! assert!(report.warnings().any(|d| d.rule == "unreachable-sibling"));
//! ```

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::Path;

use playact2::{Factory, NodeKind};
use roxmltree::{Document, Node, ParsingOptions};
use serde::Serialize;

const MAX_XML_NODES: u32 = 1_000_000;

/// Diagnostic severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Static rule metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub id: &'static str,
    pub severity: Severity,
    pub description: &'static str,
}

/// All rules supported by the linter.
pub const RULES: &[Rule] = &[
    Rule {
        id: "xml-parse-error",
        severity: Severity::Error,
        description: "XML is not well-formed or exceeds parser limits",
    },
    Rule {
        id: "root-format",
        severity: Severity::Error,
        description: "root element must be <root PLAYACT_format=\"1\">",
    },
    Rule {
        id: "invalid-node",
        severity: Severity::Error,
        description: "node syntax is invalid (for example a missing explicit-node ID)",
    },
    Rule {
        id: "invalid-child-count",
        severity: Severity::Error,
        description: "node child count violates the node kind or built-in rules",
    },
    Rule {
        id: "duplicate-tree-id",
        severity: Severity::Error,
        description: "duplicate BehaviorTree ID",
    },
    Rule {
        id: "duplicate-model-id",
        severity: Severity::Error,
        description: "duplicate TreeNodesModel node ID",
    },
    Rule {
        id: "impossible-threshold",
        severity: Severity::Error,
        description: "Parallel/ParallelAll threshold can never be satisfied by the children",
    },
    Rule {
        id: "undefined-main-tree",
        severity: Severity::Error,
        description: "main_tree_to_execute refers to an unknown BehaviorTree",
    },
    Rule {
        id: "duplicate-sibling-name",
        severity: Severity::Warning,
        description: "sibling nodes share the same instance name, making full paths ambiguous",
    },
    Rule {
        id: "unreachable-sibling",
        severity: Severity::Warning,
        description: "sibling after a constant short-circuit child can never be ticked",
    },
    Rule {
        id: "undefined-subtree",
        severity: Severity::Warning,
        description: "SubTree reference has no matching BehaviorTree definition in the document",
    },
    Rule {
        id: "deprecated-node",
        severity: Severity::Warning,
        description: "node is deprecated",
    },
    Rule {
        id: "duplicate-switch-case",
        severity: Severity::Warning,
        description: "SwitchN has duplicate case values",
    },
    Rule {
        id: "unnamed-composite",
        severity: Severity::Info,
        description: "composite/decorator node has no explicit name attribute",
    },
    Rule {
        id: "redundant-single-child-composite",
        severity: Severity::Info,
        description: "single-child Sequence/Fallback-family node can be replaced by its child",
    },
    Rule {
        id: "double-inverter",
        severity: Severity::Info,
        description: "nested Inverter nodes cancel out",
    },
    Rule {
        id: "unused-tree",
        severity: Severity::Info,
        description: "BehaviorTree is neither main nor referenced by any SubTree",
    },
];

/// Returns the static rule registry.
pub fn rules() -> &'static [Rule] {
    RULES
}

fn severity_of(rule: &str) -> Severity {
    RULES
        .iter()
        .find(|candidate| candidate.id == rule)
        .map(|candidate| candidate.severity)
        .unwrap_or(Severity::Warning)
}

/// One lint finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub rule: &'static str,
    pub severity: Severity,
    pub message: String,
    pub line: usize,
    pub column: usize,
    pub node_path: Option<String>,
    pub hint: Option<String>,
}

impl Diagnostic {
    /// Renders a compiler-style line (`source:line:column: severity[rule]: ...`) plus an optional help line.
    pub fn render(&self, source: Option<&str>) -> String {
        let mut rendered = String::new();
        if let Some(source) = source {
            rendered.push_str(source);
            rendered.push(':');
        }
        rendered.push_str(&format!(
            "{}:{}: {}[{}]: ",
            self.line, self.column, self.severity, self.rule
        ));
        if let Some(path) = &self.node_path {
            rendered.push_str(&format!("node '{path}': "));
        }
        rendered.push_str(&self.message);
        if let Some(hint) = &self.hint {
            rendered.push_str(&format!("\n  help: {hint}"));
        }
        rendered
    }
}

/// Lint results for one document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LintReport {
    pub diagnostics: Vec<Diagnostic>,
}

impl LintReport {
    pub fn errors(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
    }

    pub fn warnings(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Warning)
    }

    pub fn infos(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Info)
    }

    pub fn error_count(&self) -> usize {
        self.errors().count()
    }

    pub fn warning_count(&self) -> usize {
        self.warnings().count()
    }

    pub fn info_count(&self) -> usize {
        self.infos().count()
    }

    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
    }

    pub fn has_warnings(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Warning)
    }

    pub fn is_clean(&self) -> bool {
        self.diagnostics.is_empty()
    }

    /// Renders all diagnostics, optionally prefixed with a source name/path.
    pub fn render(&self, source: Option<&str>) -> String {
        self.diagnostics
            .iter()
            .map(|diagnostic| diagnostic.render(source))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl fmt::Display for LintReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render(None))
    }
}

/// Linter configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LintConfig {
    disabled_rules: BTreeSet<String>,
}

impl LintConfig {
    pub fn new() -> Self {
        Self::default()
    }

    /// Disables a rule by id; diagnostics for that rule are omitted.
    pub fn disable(mut self, rule: impl Into<String>) -> Self {
        self.disabled_rules.insert(rule.into());
        self
    }

    pub fn is_enabled(&self, rule: &str) -> bool {
        !self.disabled_rules.contains(rule)
    }

    pub fn disabled_rules(&self) -> impl Iterator<Item = &str> {
        self.disabled_rules.iter().map(String::as_str)
    }
}

/// XML linter; the default factory contains all built-in nodes.
pub struct Linter {
    config: LintConfig,
    factory: Factory,
}

impl Default for Linter {
    fn default() -> Self {
        Self::new()
    }
}

impl Linter {
    /// Creates a linter with default configuration and registered built-in nodes.
    pub fn new() -> Self {
        let mut factory = Factory::new();
        factory
            .register_builtins()
            .expect("registering built-in nodes on a fresh factory cannot fail");
        Self {
            config: LintConfig::new(),
            factory,
        }
    }

    /// Creates a linter with a custom configuration.
    pub fn with_config(config: LintConfig) -> Self {
        let mut linter = Self::new();
        linter.config = config;
        linter
    }

    /// Replaces the node factory used to resolve node kinds (defaults to built-ins).
    pub fn with_factory(mut self, factory: Factory) -> Self {
        self.factory = factory;
        self
    }

    /// Disables one rule on this linter.
    pub fn with_disabled_rule(mut self, rule: impl Into<String>) -> Self {
        self.config.disabled_rules.insert(rule.into());
        self
    }

    pub fn config(&self) -> &LintConfig {
        &self.config
    }

    /// Lints an XML document provided as text.
    pub fn lint_xml(&self, xml: &str) -> LintReport {
        let mut context = LintContext::new(xml, &self.factory, &self.config);
        context.run();
        context.report
    }

    /// Reads a file and lints it.
    pub fn lint_file(&self, path: impl AsRef<Path>) -> std::io::Result<LintReport> {
        let xml = fs::read_to_string(path)?;
        Ok(self.lint_xml(&xml))
    }
}

/// Convenience helper: lints XML with a default [`Linter`].
pub fn lint_xml(xml: &str) -> LintReport {
    Linter::new().lint_xml(xml)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Constant {
    Success,
    Failure,
}

impl Constant {
    fn invert(self) -> Self {
        match self {
            Constant::Success => Constant::Failure,
            Constant::Failure => Constant::Success,
        }
    }
}

struct LintContext<'a> {
    xml: &'a str,
    factory: &'a Factory,
    config: &'a LintConfig,
    report: LintReport,
    models: HashMap<String, NodeKind>,
    tree_ids: HashMap<String, usize>,
    referenced_subtrees: HashSet<String>,
    has_include: bool,
}

impl<'a> LintContext<'a> {
    fn new(xml: &'a str, factory: &'a Factory, config: &'a LintConfig) -> Self {
        Self {
            xml,
            factory,
            config,
            report: LintReport::default(),
            models: HashMap::new(),
            tree_ids: HashMap::new(),
            referenced_subtrees: HashSet::new(),
            has_include: false,
        }
    }

    fn run(&mut self) {
        let document = match Document::parse_with_options(
            self.xml,
            ParsingOptions {
                allow_dtd: false,
                nodes_limit: MAX_XML_NODES,
                entity_resolver: None,
            },
        ) {
            Ok(document) => document,
            Err(err) => {
                let position = err.pos();
                self.emit_absolute(
                    "xml-parse-error",
                    None,
                    position.row as usize,
                    position.col as usize,
                    format!("XML parse error: {err}"),
                    None,
                );
                return;
            }
        };

        let root = document.root_element();
        if root.tag_name().name() != "root" {
            self.emit_node(
                "root-format",
                &root,
                None,
                "the XML must have a root element named <root>".to_string(),
                Some("wrap the document in <root PLAYACT_format=\"1\">".to_string()),
            );
            return;
        }
        match root.attribute("PLAYACT_format") {
            Some("1") => {}
            Some(other) => {
                self.emit_node(
                    "root-format",
                    &root,
                    None,
                    format!(
                        "unsupported PLAYACT_format=\"{other}\"; expected PLAYACT_format=\"1\""
                    ),
                    Some("set PLAYACT_format=\"1\" on <root>".to_string()),
                );
                return;
            }
            None => {
                self.emit_node(
                    "root-format",
                    &root,
                    None,
                    "missing PLAYACT_format attribute; expected PLAYACT_format=\"1\"".to_string(),
                    Some("add PLAYACT_format=\"1\" to <root>".to_string()),
                );
                return;
            }
        }

        let root_children = element_children(&root);
        self.has_include = root_children
            .iter()
            .any(|child| child.tag_name().name() == "include");

        for child in &root_children {
            if child.tag_name().name() == "TreeNodesModel" {
                self.collect_models(child);
            }
        }

        let mut trees = Vec::new();
        for child in &root_children {
            if child.tag_name().name() != "BehaviorTree" {
                continue;
            }
            let tree_id = child
                .attribute("ID")
                .filter(|value| !value.trim().is_empty())
                .map(str::to_string);
            if let Some(id) = &tree_id {
                if let Some(first_line) = self.tree_ids.get(id).copied() {
                    self.emit_node(
                        "duplicate-tree-id",
                        child,
                        None,
                        format!(
                            "duplicate BehaviorTree ID '{id}' (first defined at line {first_line})"
                        ),
                        Some("give each BehaviorTree a unique ID".to_string()),
                    );
                } else {
                    let line = self.position_of(*child).0;
                    self.tree_ids.insert(id.clone(), line);
                }
            }
            trees.push((*child, tree_id));
        }

        for (tree, _) in &trees {
            collect_subtree_refs(*tree, &mut self.referenced_subtrees);
        }

        let main_id = root
            .attribute("main_tree_to_execute")
            .filter(|value| !value.trim().is_empty())
            .map(str::to_string);
        if let Some(main) = &main_id
            && !self.has_include
            && !self.tree_ids.contains_key(main)
        {
            self.emit_node(
                "undefined-main-tree",
                &root,
                None,
                format!("main_tree_to_execute refers to unknown BehaviorTree '{main}'"),
                Some(format!("define <BehaviorTree ID=\"{main}\">")),
            );
        }

        if let Some(main) = &main_id {
            for (tree, tree_id) in &trees {
                if let Some(id) = tree_id
                    && id != main
                    && !self.referenced_subtrees.contains(id)
                {
                    self.emit_node(
                        "unused-tree",
                        tree,
                        Some(id.clone()),
                        format!(
                            "BehaviorTree '{id}' is not the main tree and is not referenced by any <SubTree>"
                        ),
                        Some(format!("remove it or reference it with <SubTree ID=\"{id}\"/>")),
                    );
                }
            }
        }

        for (tree, tree_id) in &trees {
            let children = element_children(tree);
            if children.len() != 1 {
                self.emit_node(
                    "invalid-child-count",
                    tree,
                    tree_id.clone(),
                    format!(
                        "BehaviorTree must have exactly 1 root child (found {})",
                        children.len()
                    ),
                    Some("keep exactly one root node inside <BehaviorTree>".to_string()),
                );
            }
            let base = tree_id.clone().unwrap_or_else(|| "<anonymous>".to_string());
            for child in &children {
                self.lint_node(*child, &base);
            }
        }

        self.report.diagnostics.sort_by(|left, right| {
            (left.line, left.column, left.rule).cmp(&(right.line, right.column, right.rule))
        });
    }

    fn collect_models(&mut self, models_root: &Node<'_, '_>) {
        let mut model_ids: HashMap<String, usize> = HashMap::new();
        for model in element_children(models_root) {
            let tag = model.tag_name().name();
            let Some(id) = model
                .attribute("ID")
                .filter(|value| !value.trim().is_empty())
            else {
                continue;
            };
            if let Some(first_line) = model_ids.get(id).copied() {
                self.emit_node(
                    "duplicate-model-id",
                    &model,
                    None,
                    format!(
                        "duplicate TreeNodesModel ID '{id}' (first defined at line {first_line})"
                    ),
                    Some("give each node model a unique ID".to_string()),
                );
            } else {
                let line = self.position_of(model).0;
                model_ids.insert(id.to_string(), line);
            }
            if let Some(kind) = model_kind(tag) {
                self.models.entry(id.to_string()).or_insert(kind);
            }
        }
    }

    fn resolve(&self, node: &Node<'_, '_>) -> (String, Option<NodeKind>, bool) {
        let tag = node.tag_name().name();
        if tag == "SubTree" {
            return ("SubTree".to_string(), None, false);
        }
        if matches!(tag, "Action" | "Condition" | "Control" | "Decorator") {
            let id = node.attribute("ID").map(str::trim).unwrap_or("");
            if id.is_empty() {
                return (tag.to_string(), None, true);
            }
            let lookup = id.to_string();
            let kind = self
                .factory
                .manifest(&lookup)
                .map(|manifest| manifest.kind)
                .or_else(|| self.models.get(&lookup).copied());
            return (lookup, kind, false);
        }
        let lookup = tag.to_string();
        let kind = self
            .factory
            .manifest(&lookup)
            .map(|manifest| manifest.kind)
            .or_else(|| self.models.get(&lookup).copied());
        (lookup, kind, false)
    }

    fn lint_node(&mut self, node: Node<'_, '_>, parent_path: &str) {
        let tag = node.tag_name().name();
        let (lookup, kind, missing_explicit_id) = self.resolve(&node);
        let instance = instance_name(&node, &lookup, tag);
        let path = format!("{parent_path}/{instance}");

        if missing_explicit_id {
            self.emit_node(
                "invalid-node",
                &node,
                Some(path.clone()),
                format!("explicit <{tag}> node requires a non-empty ID attribute"),
                Some("add ID=\"...\" or use the node tag directly".to_string()),
            );
        }

        if tag == "SubTree" {
            self.lint_subtree(&node, &path);
        } else if kind.is_some() {
            self.check_child_count(&node, &lookup, kind, &path);
        }

        if let Some(node_kind) = kind
            && matches!(node_kind, NodeKind::Control | NodeKind::Decorator)
            && tag != "SubTree"
            && node
                .attribute("name")
                .map(str::trim)
                .is_none_or(str::is_empty)
        {
            self.emit_node(
                "unnamed-composite",
                &node,
                Some(path.clone()),
                format!("composite node '{lookup}' has no 'name' attribute"),
                Some("add name=\"...\" to make paths and monitoring readable".to_string()),
            );
        }

        if lookup == "ConsumeQueue" {
            self.emit_node(
                "deprecated-node",
                &node,
                Some(path.clone()),
                "ConsumeQueue is deprecated; prefer a Loop* / LoopNode node or a custom queue consumer"
                    .to_string(),
                Some("migrate to LoopInt/LoopString/LoopNode or a custom consumer node".to_string()),
            );
        }

        self.check_switch_cases(&node, &lookup, &path);
        self.check_thresholds(&node, &lookup, &path);

        let children = element_children(&node);
        if lookup == "Inverter" && children.len() == 1 {
            let (child_lookup, _, _) = self.resolve(&children[0]);
            if child_lookup == "Inverter" {
                self.emit_node(
                    "double-inverter",
                    &node,
                    Some(path.clone()),
                    "nested Inverter is redundant; two inversions cancel out".to_string(),
                    Some("remove both Inverter nodes".to_string()),
                );
            }
        }
        if matches!(
            lookup.as_str(),
            "Sequence"
                | "Fallback"
                | "ReactiveSequence"
                | "ReactiveFallback"
                | "AsyncSequence"
                | "AsyncFallback"
        ) && children.len() == 1
        {
            self.emit_node(
                "redundant-single-child-composite",
                &node,
                Some(path.clone()),
                format!("single-child {lookup} is redundant; it can be replaced by its child"),
                Some(format!("remove the {lookup} wrapper")),
            );
        }

        let child_infos: Vec<(String, String)> = children
            .iter()
            .map(|child| {
                let child_tag = child.tag_name().name();
                let (child_lookup, _, _) = self.resolve(child);
                let child_instance = instance_name(child, &child_lookup, child_tag);
                (child_lookup, child_instance)
            })
            .collect();

        self.check_duplicate_siblings(&children, &child_infos, &path);
        self.check_unreachable_siblings(&lookup, &children, &child_infos, &path);

        for child in &children {
            self.lint_node(*child, &path);
        }
    }

    fn lint_subtree(&mut self, node: &Node<'_, '_>, path: &str) {
        let children = element_children(node);
        if !children.is_empty() {
            self.emit_node(
                "invalid-child-count",
                node,
                Some(path.to_string()),
                format!(
                    "SubTree reference must not have children (found {})",
                    children.len()
                ),
                Some("move the referenced node into its own <BehaviorTree>".to_string()),
            );
        }
        let Some(id) = node
            .attribute("ID")
            .filter(|value| !value.trim().is_empty())
        else {
            self.emit_node(
                "invalid-node",
                node,
                Some(path.to_string()),
                "the <SubTree> tag requires a non-empty ID attribute".to_string(),
                Some("add ID=\"...\"".to_string()),
            );
            return;
        };
        if !self.has_include && !self.tree_ids.contains_key(id) {
            self.emit_node(
                "undefined-subtree",
                node,
                Some(path.to_string()),
                format!("SubTree references undefined BehaviorTree '{id}'"),
                Some(format!(
                    "define <BehaviorTree ID=\"{id}\"> or include its file"
                )),
            );
        }
    }

    fn check_child_count(
        &mut self,
        node: &Node<'_, '_>,
        lookup: &str,
        kind: Option<NodeKind>,
        path: &str,
    ) {
        let Some(kind) = kind else {
            return;
        };
        let count = element_children(node).len();
        let message = match kind {
            NodeKind::Action | NodeKind::Condition => {
                if count == 0 {
                    None
                } else {
                    Some(format!(
                        "{lookup} is a {} and must not have children (found {count})",
                        kind_name(kind)
                    ))
                }
            }
            NodeKind::Decorator => {
                if count == 1 {
                    None
                } else {
                    Some(format!(
                        "{lookup} is a Decorator and must have exactly 1 child (found {count})"
                    ))
                }
            }
            NodeKind::Control => match lookup {
                "ManualSelector" => None,
                "TryCatch" => (count < 2)
                    .then(|| format!("TryCatch must have at least 2 children (found {count})")),
                "Finally" => (count != 2)
                    .then(|| format!("Finally must have exactly 2 children (found {count})")),
                "IfThenElse" | "WhileDoElse" => (!(2..=3).contains(&count))
                    .then(|| format!("{lookup} must have 2 or 3 children (found {count})")),
                "Switch2" | "Switch3" | "Switch4" | "Switch5" | "Switch6" => {
                    let cases = lookup[6..].parse::<usize>().unwrap_or(0);
                    (count != cases + 1).then(|| {
                        format!(
                            "{lookup} must have {} children ({cases} cases + default), found {count}",
                            cases + 1
                        )
                    })
                }
                _ => (count == 0).then(|| format!("{lookup} must have at least 1 child")),
            },
        };
        if let Some(message) = message {
            self.emit_node(
                "invalid-child-count",
                node,
                Some(path.to_string()),
                message,
                Some("adjust the children to match the node's contract".to_string()),
            );
        }
    }

    fn check_switch_cases(&mut self, node: &Node<'_, '_>, lookup: &str, path: &str) {
        let Some(cases) = switch_case_count(lookup) else {
            return;
        };
        let mut seen: HashMap<String, String> = HashMap::new();
        for index in 1..=cases {
            let port = format!("case_{index}");
            let Some(value) = node.attribute(port.as_str()) else {
                continue;
            };
            if let Some(first_port) = seen.get(value) {
                self.emit_node(
                    "duplicate-switch-case",
                    node,
                    Some(path.to_string()),
                    format!(
                        "{lookup} has duplicate case value '{value}' in {first_port} and {port}"
                    ),
                    Some("remove or change the duplicate case".to_string()),
                );
            } else {
                seen.insert(value.to_string(), port);
            }
        }
    }

    fn check_thresholds(&mut self, node: &Node<'_, '_>, lookup: &str, path: &str) {
        let children = element_children(node).len();
        match lookup {
            "Parallel" => {
                let Some(success_count) = literal_i32(node, "success_count", -1) else {
                    return;
                };
                let Some(failure_count) = literal_i32(node, "failure_count", 1) else {
                    return;
                };
                let required_success = threshold(success_count, children);
                if children < required_success {
                    self.emit_node(
                        "impossible-threshold",
                        node,
                        Some(path.to_string()),
                        format!(
                            "Parallel success_count={success_count} can never be satisfied by {children} children (requires {required_success})"
                        ),
                        Some("lower success_count or add children".to_string()),
                    );
                }
                let required_failure = threshold(failure_count, children);
                if children < required_failure {
                    self.emit_node(
                        "impossible-threshold",
                        node,
                        Some(path.to_string()),
                        format!(
                            "Parallel failure_count={failure_count} can never be satisfied by {children} children (requires {required_failure})"
                        ),
                        Some("lower failure_count or add children".to_string()),
                    );
                }
            }
            "ParallelAll" => {
                let Some(max_failures) = literal_i32(node, "max_failures", 1) else {
                    return;
                };
                let required = threshold(max_failures, children);
                if children < required {
                    self.emit_node(
                        "impossible-threshold",
                        node,
                        Some(path.to_string()),
                        format!(
                            "ParallelAll max_failures={max_failures} can never be satisfied by {children} children (requires {required})"
                        ),
                        Some("lower max_failures or add children".to_string()),
                    );
                }
            }
            _ => {}
        }
    }

    fn check_duplicate_siblings(
        &mut self,
        children: &[Node<'_, '_>],
        infos: &[(String, String)],
        parent_path: &str,
    ) {
        let mut first_seen: HashMap<String, (usize, usize)> = HashMap::new();
        for (index, child) in children.iter().enumerate() {
            let instance = &infos[index].1;
            let line = self.position_of(*child).0;
            if let Some((first_line, _)) = first_seen.get(instance).copied() {
                self.emit_node(
                    "duplicate-sibling-name",
                    child,
                    Some(format!("{parent_path}/{instance}")),
                    format!(
                        "duplicate sibling instance name '{instance}' under '{parent_path}' (first used at line {first_line}); full paths are ambiguous"
                    ),
                    Some("give each sibling a unique 'name' attribute".to_string()),
                );
            } else {
                first_seen.insert(instance.clone(), (line, index));
            }
        }
    }

    fn check_unreachable_siblings(
        &mut self,
        parent_lookup: &str,
        children: &[Node<'_, '_>],
        infos: &[(String, String)],
        parent_path: &str,
    ) {
        let short_circuit = match parent_lookup {
            "Sequence" | "ReactiveSequence" | "AsyncSequence" => {
                Some((Constant::Failure, "always fails"))
            }
            "Fallback" | "ReactiveFallback" | "AsyncFallback" => {
                Some((Constant::Success, "always succeeds"))
            }
            _ => None,
        };
        let Some((blocking_constant, description)) = short_circuit else {
            return;
        };
        let Some(blocking_index) = children
            .iter()
            .position(|child| self.constant_status(child) == Some(blocking_constant))
        else {
            return;
        };
        let blocking_instance = &infos[blocking_index].1;
        for index in (blocking_index + 1)..children.len() {
            let child = &children[index];
            let instance = &infos[index].1;
            self.emit_node(
                "unreachable-sibling",
                child,
                Some(format!("{parent_path}/{instance}")),
                format!(
                    "unreachable sibling after '{blocking_instance}' (constant child {description}) in {parent_lookup}"
                ),
                Some("remove the sibling or move the constant child to the end".to_string()),
            );
        }
    }

    fn constant_status(&self, node: &Node<'_, '_>) -> Option<Constant> {
        let (lookup, _, missing_explicit_id) = self.resolve(node);
        if missing_explicit_id {
            return None;
        }
        match lookup.as_str() {
            "AlwaysSuccess" => Some(Constant::Success),
            "AlwaysFailure" => Some(Constant::Failure),
            "Inverter" => {
                let children = element_children(node);
                if children.len() == 1 {
                    self.constant_status(&children[0]).map(Constant::invert)
                } else {
                    None
                }
            }
            "ForceSuccess" => {
                let children = element_children(node);
                if children.len() == 1 && self.constant_status(&children[0]).is_some() {
                    Some(Constant::Success)
                } else {
                    None
                }
            }
            "ForceFailure" => {
                let children = element_children(node);
                if children.len() == 1 && self.constant_status(&children[0]).is_some() {
                    Some(Constant::Failure)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn position_of(&self, node: Node<'_, '_>) -> (usize, usize) {
        position_at(self.xml, node.range().start)
    }

    fn emit_node(
        &mut self,
        rule: &'static str,
        node: &Node<'_, '_>,
        node_path: Option<String>,
        message: String,
        hint: Option<String>,
    ) {
        let (line, column) = self.position_of(*node);
        self.emit_absolute(rule, node_path, line, column, message, hint);
    }

    fn emit_absolute(
        &mut self,
        rule: &'static str,
        node_path: Option<String>,
        line: usize,
        column: usize,
        message: String,
        hint: Option<String>,
    ) {
        if !self.config.is_enabled(rule) {
            return;
        }
        self.report.diagnostics.push(Diagnostic {
            rule,
            severity: severity_of(rule),
            message,
            line,
            column,
            node_path,
            hint,
        });
    }
}

fn element_children<'a, 'input>(node: &Node<'a, 'input>) -> Vec<Node<'a, 'input>> {
    node.children().filter(|child| child.is_element()).collect()
}

fn model_kind(tag: &str) -> Option<NodeKind> {
    match tag {
        "Action" => Some(NodeKind::Action),
        "Condition" => Some(NodeKind::Condition),
        "Control" => Some(NodeKind::Control),
        "Decorator" => Some(NodeKind::Decorator),
        _ => None,
    }
}

fn kind_name(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Action => "Action",
        NodeKind::Condition => "Condition",
        NodeKind::Control => "Control",
        NodeKind::Decorator => "Decorator",
    }
}

fn switch_case_count(lookup: &str) -> Option<usize> {
    match lookup {
        "Switch2" => Some(2),
        "Switch3" => Some(3),
        "Switch4" => Some(4),
        "Switch5" => Some(5),
        "Switch6" => Some(6),
        _ => None,
    }
}

fn threshold(value: i32, children: usize) -> usize {
    if value < 0 {
        (children as i64 + i64::from(value) + 1).max(0) as usize
    } else {
        value as usize
    }
}

fn literal_i32(node: &Node<'_, '_>, name: &str, default: i32) -> Option<i32> {
    let Some(raw) = node.attribute(name) else {
        return Some(default);
    };
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        return None;
    }
    trimmed.parse::<i32>().ok()
}

fn instance_name(node: &Node<'_, '_>, lookup: &str, tag: &str) -> String {
    if let Some(name) = node
        .attribute("name")
        .filter(|value| !value.trim().is_empty())
    {
        return name.to_string();
    }
    if tag == "SubTree" {
        if let Some(id) = node
            .attribute("ID")
            .filter(|value| !value.trim().is_empty())
        {
            return id.to_string();
        }
        return "SubTree".to_string();
    }
    if lookup.is_empty() {
        tag.to_string()
    } else {
        lookup.to_string()
    }
}

fn collect_subtree_refs(node: Node<'_, '_>, referenced: &mut HashSet<String>) {
    if node.tag_name().name() == "SubTree"
        && let Some(id) = node
            .attribute("ID")
            .filter(|value| !value.trim().is_empty())
    {
        referenced.insert(id.to_string());
    }
    for child in node.children().filter(|child| child.is_element()) {
        collect_subtree_refs(child, referenced);
    }
}

fn position_at(xml: &str, byte_offset: usize) -> (usize, usize) {
    let mut offset = byte_offset.min(xml.len());
    while offset > 0 && !xml.is_char_boundary(offset) {
        offset -= 1;
    }
    let prefix = &xml[..offset];
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let line_start = prefix.rfind('\n').map(|index| index + 1).unwrap_or(0);
    let column = prefix[line_start..].chars().count() + 1;
    (line, column)
}
