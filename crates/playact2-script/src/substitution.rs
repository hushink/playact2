//! Loads `TestNode` / node-type substitution rules from BT.CPP-compatible JSON.

use std::collections::HashMap;
use std::sync::Arc;

use playact2::{Error, Factory, LoaderError, Node, NodeDef, Status};
use serde_json::Value;

use crate::{ScriptEnums, ScriptFunctions, TestNode, TestNodeConfig};

#[derive(Debug, Clone)]
enum Rule {
    NodeType(String),
    TestNode(TestNodeConfig),
}

pub(crate) fn install_test_node_substitutions(
    factory: &mut Factory,
    json: &str,
    enums: Option<Arc<ScriptEnums>>,
    functions: Option<Arc<ScriptFunctions>>,
) -> Result<(), LoaderError> {
    let rules = parse_rules(json)?;
    for (filter, rule) in rules {
        match rule {
            Rule::NodeType(target) => factory.add_node_type_substitution(filter, target),
            Rule::TestNode(config) => {
                let enums = enums.clone();
                let functions = functions.clone();
                factory.add_node_substitution(filter, move |_def: &NodeDef, _path: &str| {
                    let mut node = TestNode::new(config.clone()).map_err(|err| {
                        Error::from(LoaderError::new(format!(
                            "test node substitution failed: {err}"
                        )))
                    })?;
                    if let Some(enums) = &enums {
                        node = node.with_enums(Arc::clone(enums));
                    }
                    if let Some(functions) = &functions {
                        node = node.with_functions(Arc::clone(functions));
                    }
                    Ok(Box::new(node) as Box<dyn Node>)
                });
            }
        }
    }
    Ok(())
}

fn parse_rules(json: &str) -> Result<Vec<(String, Rule)>, LoaderError> {
    let value: Value = serde_json::from_str(json)
        .map_err(|err| LoaderError::new(format!("invalid test node substitutions JSON: {err}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| LoaderError::new("test node substitutions JSON must be an object"))?;
    for key in object.keys() {
        if !matches!(key.as_str(), "TestNodeConfigs" | "SubstitutionRules") {
            return Err(LoaderError::new(format!(
                "unknown top-level field '{key}' in test node substitutions JSON"
            )));
        }
    }

    let mut configs = HashMap::new();
    if let Some(configs_value) = object.get("TestNodeConfigs") {
        let configs_object = configs_value
            .as_object()
            .ok_or_else(|| LoaderError::new("'TestNodeConfigs' must be an object"))?;
        for (name, config_value) in configs_object {
            let config = parse_config(name, config_value)?;
            TestNode::new(config.clone())
                .map_err(|err| LoaderError::new(format!("TestNodeConfig '{name}': {err}")))?;
            configs.insert(name.clone(), config);
        }
    }

    let rules_value = object.get("SubstitutionRules").ok_or_else(|| {
        LoaderError::new("missing 'SubstitutionRules' in test node substitutions JSON")
    })?;
    let rules_object = rules_value
        .as_object()
        .ok_or_else(|| LoaderError::new("'SubstitutionRules' must be an object"))?;
    let mut rules = Vec::with_capacity(rules_object.len());
    for (filter, target_value) in rules_object {
        if filter.trim().is_empty() {
            return Err(LoaderError::new(
                "substitution rule filter must not be empty",
            ));
        }
        let target = target_value.as_str().ok_or_else(|| {
            LoaderError::new(format!(
                "substitution rule '{filter}' target must be a string"
            ))
        })?;
        if target.trim().is_empty() {
            return Err(LoaderError::new(format!(
                "substitution rule '{filter}' target must not be empty"
            )));
        }
        let rule = match configs.get(target) {
            Some(config) => Rule::TestNode(config.clone()),
            None => Rule::NodeType(target.to_string()),
        };
        rules.push((filter.clone(), rule));
    }
    Ok(rules)
}

fn parse_config(name: &str, value: &Value) -> Result<TestNodeConfig, LoaderError> {
    let object = value
        .as_object()
        .ok_or_else(|| LoaderError::new(format!("TestNodeConfig '{name}' must be an object")))?;
    for field in object.keys() {
        if !matches!(
            field.as_str(),
            "return_status"
                | "return_status_script"
                | "success_script"
                | "failure_script"
                | "post_script"
                | "async_delay"
        ) {
            return Err(LoaderError::new(format!(
                "TestNodeConfig '{name}': unknown field '{field}'"
            )));
        }
    }
    let optional_string = |field: &str| -> Result<Option<String>, LoaderError> {
        match object.get(field) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(LoaderError::new(format!(
                "TestNodeConfig '{name}': field '{field}' must be a string"
            ))),
        }
    };

    let return_status_text = optional_string("return_status")?;
    let return_status_script =
        optional_string("return_status_script")?.filter(|script| !script.is_empty());
    if return_status_text.is_none() && return_status_script.is_none() {
        return Err(LoaderError::new(format!(
            "TestNodeConfig '{name}' must contain return_status or return_status_script"
        )));
    }
    let return_status = match return_status_text.as_deref() {
        Some(text) => parse_status(text).ok_or_else(|| {
            LoaderError::new(format!(
                "TestNodeConfig '{name}': invalid return_status '{text}'"
            ))
        })?,
        None => Status::Success,
    };
    let mut config = TestNodeConfig::new(return_status);
    config.return_status_script = return_status_script;
    config.success_script = optional_string("success_script")?.filter(|script| !script.is_empty());
    config.failure_script = optional_string("failure_script")?.filter(|script| !script.is_empty());
    config.post_script = optional_string("post_script")?.filter(|script| !script.is_empty());
    if let Some(delay_value) = object.get("async_delay") {
        let delay = delay_value.as_u64().ok_or_else(|| {
            LoaderError::new(format!(
                "TestNodeConfig '{name}': async_delay must be a non-negative integer"
            ))
        })?;
        if delay > u64::from(u32::MAX) {
            return Err(LoaderError::new(format!(
                "TestNodeConfig '{name}': async_delay {delay} is out of range"
            )));
        }
        config.async_delay_msec = delay;
    }
    Ok(config)
}

fn parse_status(text: &str) -> Option<Status> {
    match text {
        "SUCCESS" => Some(Status::Success),
        "FAILURE" => Some(Status::Failure),
        "RUNNING" => Some(Status::Running),
        "SKIPPED" => Some(Status::Skipped),
        _ => None,
    }
}
