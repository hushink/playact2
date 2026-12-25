//! JSON Schema export for playact2 configuration and typed blackboard JSON (`schema` feature).

use std::fs;
use std::path::Path;

use playact2::LoaderError;
use serde_json::{Value, json};

const SCHEMA_DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";

/// JSON Schema for the unified tree configuration format (JSON/YAML/TOML/RON).
pub fn tree_config_schema() -> Value {
    json!({
        "$schema": SCHEMA_DRAFT,
        "$id": "https://github.com/hushink/playact2/schemas/tree-config.schema.json",
        "title": "playact2 tree configuration",
        "description": "Unified tree configuration accepted by playact2-config.",
        "$ref": "#/$defs/tree",
        "$defs": {
            "tree": {
                "type": "object",
                "required": ["id", "root"],
                "additionalProperties": false,
                "properties": {
                    "id": {"type": "string"},
                    "root": {"$ref": "#/$defs/node"},
                    "subtrees": {
                        "type": "array",
                        "items": {"$ref": "#/$defs/tree"}
                    },
                    "models": {
                        "type": "array",
                        "items": {"$ref": "#/$defs/model"}
                    }
                }
            },
            "node": {
                "type": "object",
                "description": "A node definition: define non-empty `type` or `subtree`, not both.",
                "additionalProperties": false,
                "properties": {
                    "type": {"type": "string", "minLength": 1},
                    "subtree": {"type": "string", "minLength": 1},
                    "name": {"type": "string"},
                    "ports": {"$ref": "#/$defs/stringMap"},
                    "children": {
                        "type": "array",
                        "items": {"$ref": "#/$defs/node"}
                    }
                },
                "oneOf": [
                    {
                        "required": ["type"],
                        "properties": {
                            "type": {"type": "string", "minLength": 1},
                            "subtree": {"const": ""}
                        }
                    },
                    {
                        "required": ["subtree"],
                        "properties": {
                            "subtree": {"type": "string", "minLength": 1},
                            "type": {"const": ""}
                        }
                    }
                ]
            },
            "model": {
                "type": "object",
                "required": ["kind", "id"],
                "additionalProperties": false,
                "properties": {
                    "kind": {
                        "type": "string",
                        "enum": ["action", "condition", "control", "decorator", "subtree"]
                    },
                    "id": {"type": "string"},
                    "description": {"type": "string"},
                    "ports": {
                        "type": "array",
                        "items": {"$ref": "#/$defs/modelPort"}
                    },
                    "metadata": {"$ref": "#/$defs/stringMap"}
                }
            },
            "modelPort": {
                "type": "object",
                "required": ["direction", "name"],
                "additionalProperties": false,
                "properties": {
                    "direction": {
                        "type": "string",
                        "enum": ["input", "output", "inout"]
                    },
                    "name": {"type": "string"},
                    "type": {"type": "string"},
                    "default": {"type": "string"},
                    "description": {"type": "string"}
                }
            },
            "stringMap": {
                "type": "object",
                "additionalProperties": {"type": "string"}
            }
        }
    })
}

/// JSON Schema for typed blackboard JSON produced by `BlackboardJsonCodec`.
pub fn blackboard_json_schema() -> Value {
    json!({
        "$schema": SCHEMA_DRAFT,
        "$id": "https://github.com/hushink/playact2/schemas/blackboard-json.schema.json",
        "title": "playact2 typed blackboard JSON",
        "description": "Blackboard JSON keyed by blackboard entry name; each value is a {__type, value} envelope.",
        "type": "object",
        "additionalProperties": {"$ref": "#/$defs/entry"},
        "$defs": {
            "entry": {
                "type": "object",
                "required": ["__type", "value"],
                "additionalProperties": false,
                "properties": {
                    "__type": {"type": "string", "minLength": 1},
                    "value": {}
                }
            }
        }
    })
}

fn write_schema(path: &Path, schema: &Value) -> Result<(), LoaderError> {
    let text = serde_json::to_string_pretty(schema)
        .map_err(|err| LoaderError::new(format!("failed to serialize JSON Schema: {err}")))?;
    fs::write(path, format!("{text}\n"))
        .map_err(|err| LoaderError::new(format!("failed to write '{}': {err}", path.display())))
}

/// Writes the tree configuration JSON Schema as pretty JSON.
pub fn write_tree_config_schema(path: impl AsRef<Path>) -> Result<(), LoaderError> {
    write_schema(path.as_ref(), &tree_config_schema())
}

/// Writes the typed blackboard JSON Schema as pretty JSON.
pub fn write_blackboard_json_schema(path: impl AsRef<Path>) -> Result<(), LoaderError> {
    write_schema(path.as_ref(), &blackboard_json_schema())
}
