# playact2-config

English | [简体中文](README.zh-CN.md)

Behavior tree definition loaders and writers in JSON, YAML, TOML, and RON formats for `playact2`, plus JSON export/import for blackboards and runtime trees.

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [Config Format Design Document](https://github.com/hushink/playact2/blob/main/docs/design/config-loaders.md)

## Installation and Quick Start

Prerequisites: Rust 1.95 or newer (edition 2024). Currently referenced via path dependencies:

```toml
[dependencies]
playact2 = { path = "path/to/playact2/crates/playact2" }
playact2-config = { path = "path/to/playact2/crates/playact2-config" }
```

Load a JSON multi-tree document, register subtrees, instantiate and tick, then write it out as YAML:

```rust
use playact2::{Factory, Key, NodeState};
use playact2_config::{ConfigFormat, ConfigLoader, ConfigWriter};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let json = r#"{
      "id": "Main",
      "root": {
        "type": "Sequence",
        "children": [
          { "subtree": "Init", "name": "init" },
          { "type": "AlwaysSuccess" }
        ]
      },
      "subtrees": [
        {
          "id": "Init",
          "root": {
            "type": "SetBlackboard",
            "ports": { "value": "7", "output_key": "count" }
          }
        }
      ]
    }"#;

    let loader = ConfigLoader::new(ConfigFormat::Json);
    let document = loader.load_document(json)?;

    let mut factory = Factory::new();
    factory.register_builtins()?;
    document.register_subtrees(&mut factory)?;
    let mut tree = factory.instantiate_tree(&document.main)?;
    assert_eq!(tree.tick_once()?, NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("count"))?,
        Some("7".to_string())
    );

    let yaml = ConfigWriter::new(ConfigFormat::Yaml).write_document(&document)?;
    assert!(yaml.contains("Main"));
    Ok(())
}
```

Run the example from the repository root:

```bash
cargo run -p playact2-config --example load_config
```

## Capabilities Overview

- `ConfigLoader` implements `TreeLoader` and supports `ConfigFormat::{Json, Yaml, Toml, Ron}`; `ConfigFormat::from_extension` infers the format from a file extension.
- Supports port order preservation, `subtree` reference nodes, and multi-tree documents via `TreeDocument` (a `subtrees` list and `register_subtrees`).
- `models` and `metadata` (`TreeNodesModel`-equivalent information) round-trip between loading and writing.
- `ConfigWriter` writes documents across formats; `ConfigValidator` provides a pluggable text validation entry point.
- `ConfigLoader::with_name_validation()` / `ConfigWriter::with_name_validation()` enable upstream name validation.
- Blackboard/tree JSON export/import: `BlackboardJsonCodec` (built-in scalar and `Vec<T>` support; register custom types and vectors with `with_type::<T>(name)`) plus `export_blackboard_json` / `import_blackboard_json` / `export_tree_json` / `import_tree_json`; entries use `{"__type": "...", "value": ...}` envelopes for exact round trips, and imports validate everything before writing. Tree imports write through the `BlackboardMut` guard, emitting one `BlackboardChanged` observer event per entry (standalone `Blackboard` imports notify entry subscribers). Upstream BehaviorTree.CPP wire-format helpers are also available: `export_blackboard_json_compat` / `import_blackboard_json_compat` / `export_tree_json_compat` / `import_tree_json_compat` (plain JSON scalars/vectors; existing typed entries coerce numbers/arrays back to their type; tree JSON has one entry keyed by tree ID because playact2 has a single shared blackboard).
- Enable the `schema` feature for JSON Schema export: `tree_config_schema()` and `blackboard_json_schema()` return Draft 2020-12 JSON Schema values; `write_tree_config_schema(path)` and `write_blackboard_json_schema(path)` write pretty JSON files for editors and CI validation.

## Related Documentation and License

See Section 10 of the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) for usage, and Sections 11, 15, and 16 for combined use in comprehensive cases such as battle and subtrees.

Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
