#![cfg(feature = "schema")]

use std::time::{SystemTime, UNIX_EPOCH};

use playact2_config::{
    blackboard_json_schema, tree_config_schema, write_blackboard_json_schema,
    write_tree_config_schema,
};
use serde_json::Value;

fn temp_path(name: &str) -> std::path::PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "playact2-config-{name}-{}-{unique}.json",
        std::process::id()
    ))
}

#[test]
fn tree_config_schema_describes_tree_document_and_models() {
    let schema = tree_config_schema();
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["$ref"], "#/$defs/tree");

    let defs = &schema["$defs"];
    let tree = &defs["tree"];
    assert_eq!(tree["type"], "object");
    assert_eq!(tree["additionalProperties"], false);
    assert_eq!(tree["required"], serde_json::json!(["id", "root"]));
    assert_eq!(
        tree["properties"]["subtrees"]["items"]["$ref"],
        "#/$defs/tree"
    );
    assert_eq!(
        tree["properties"]["models"]["items"]["$ref"],
        "#/$defs/model"
    );

    let node = &defs["node"];
    assert_eq!(node["additionalProperties"], false);
    let branches = node["oneOf"].as_array().unwrap();
    assert_eq!(branches.len(), 2);
    assert_eq!(
        node["properties"]["children"]["items"]["$ref"],
        "#/$defs/node"
    );
    assert_eq!(node["properties"]["ports"]["$ref"], "#/$defs/stringMap");

    let model = &defs["model"];
    assert_eq!(model["required"], serde_json::json!(["kind", "id"]));
    let kinds = model["properties"]["kind"]["enum"].as_array().unwrap();
    for kind in ["action", "condition", "control", "decorator", "subtree"] {
        assert!(kinds.iter().any(|value| value == kind), "{kinds:?}");
    }
    assert_eq!(
        model["properties"]["ports"]["items"]["$ref"],
        "#/$defs/modelPort"
    );

    let model_port = &defs["modelPort"];
    assert_eq!(
        model_port["required"],
        serde_json::json!(["direction", "name"])
    );
    assert_eq!(
        model_port["properties"]["direction"]["enum"],
        serde_json::json!(["input", "output", "inout"])
    );
    assert_eq!(
        defs["stringMap"]["additionalProperties"],
        serde_json::json!({"type": "string"})
    );
}

#[test]
fn blackboard_json_schema_describes_typed_envelopes() {
    let schema = blackboard_json_schema();
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["additionalProperties"]["$ref"], "#/$defs/entry");

    let entry = &schema["$defs"]["entry"];
    assert_eq!(entry["required"], serde_json::json!(["__type", "value"]));
    assert_eq!(entry["properties"]["__type"]["type"], "string");
    assert_eq!(entry["additionalProperties"], false);
}

#[test]
fn schema_writers_write_pretty_json_files() {
    let tree_path = temp_path("tree");
    write_tree_config_schema(&tree_path).unwrap();
    let text = std::fs::read_to_string(&tree_path).unwrap();
    assert!(text.contains('\n'));
    let parsed: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed, tree_config_schema());
    std::fs::remove_file(&tree_path).unwrap();

    let blackboard_path = temp_path("blackboard");
    write_blackboard_json_schema(&blackboard_path).unwrap();
    let parsed: Value =
        serde_json::from_str(&std::fs::read_to_string(&blackboard_path).unwrap()).unwrap();
    assert_eq!(parsed, blackboard_json_schema());
    std::fs::remove_file(&blackboard_path).unwrap();
}
