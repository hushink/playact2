# playact2-xml

BT.CPP v4-compatible XML loader and writer for reading, validating, and generating `playact2` behavior tree definitions.

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2-xml.svg)](https://crates.io/crates/playact2-xml)
[![docs.rs](https://docs.rs/playact2-xml/badge.svg)](https://docs.rs/playact2-xml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

English | [简体中文](https://github.com/hushink/playact2/blob/main/crates/playact2-xml/README.zh-CN.md)

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [XML Design Document](https://github.com/hushink/playact2/blob/main/docs/design/xml-loader.md) · [Upstream Example Cross-Validation](https://github.com/hushink/playact2/blob/main/docs/design/upstream-examples-cross-validation.md)

## Installation and quick start

Prerequisites: Rust 1.95 or newer (edition 2024).

Add the crates from crates.io:

```bash
cargo add playact2 playact2-xml
```

Load a multi-tree XML document, register subtrees, instantiate and tick, then write it out with a default namespace:

```rust
use playact2::{Factory, Key, NodeState};
use playact2_xml::{XmlLoader, XmlWriter};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence>
      <SubTree ID="Init"/>
      <AlwaysSuccess/>
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="Init">
    <SetBlackboard value="42" output_key="answer"/>
  </BehaviorTree>
</root>"#;

    let document = XmlLoader::new().load_document(xml)?;
    let mut factory = Factory::new();
    factory.register_builtins()?;
    document.register_subtrees(&mut factory)?;

    let mut tree = factory.instantiate_tree(&document.main)?;
    assert_eq!(tree.tick_once()?, NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("answer"))?,
        Some("42".to_string())
    );

    let written = XmlWriter::new()
        .with_default_namespace("urn:playact2:example")
        .write(&document.main)?;
    assert!(written.contains("urn:playact2:example"));
    Ok(())
}
```

Run the examples from the repository root:

```bash
cargo run -p playact2-xml --example load_tree
cargo run -p playact2-xml --example subtree_usage
cargo run -p playact2-xml --example nested_subtree_usage
```

## Capabilities overview

- **`XmlLoader`**: Reads `PLAYACT_format="1"` XML, supporting default and prefixed namespaces, `<include>` with a custom `IncludeResolver`, explicit node syntax (`<Action ID="...">`, etc.), legacy `@key` root/global blackboard pointers (`{@key}` resolves to `key` on the shared blackboard), pluggable document validation via `XmlValidator`, opt-in upstream name validation (`with_name_validation()`), and ignoring metadata attributes such as `_description`/`_fullpath`/`_uid`.
- **Subtrees**: `<SubTree>` port remapping, recursive expansion and compound remapping of nested subtrees, cycle detection, strict required-port validation, subtree default port remapping, and bare-key rewriting in subtree scripts according to `{port}` pointer remapping; each `SubTree` level counts as two levels toward the 256 nesting depth limit (matching upstream 4.11.2).
- **Models and metadata**: Parses nodes, ports, and `MetadataFields` from `<TreeNodesModel>`; provides `load_models`/`load_models_file` and multi-tree documents via `load_document`/`load_document_file`.
- **Upstream-compatibility opt-ins**: `with_anonymous_trees()` (automatically names behavior trees without an ID), `with_main_tree(id)`, `with_runtime_subtrees()` (leaves undefined subtrees as runtime `SubTreeRef`s). Default behavior remains strict.
- **Script condition opt-in**: `with_script_conditions()` works with `playact2-script`'s `ScriptConditionCompiler` to compile `_failureIf`/`_successIf`/`_skipIf`/`_while`/`_onlyIf`/`_onStart`/`_onSuccess`/`_onFailure`/`_onHalted`/`_post` into Guards/Hooks.
- **Validation and schemas**: `verify_xml(xml, &factory)` validates structure/nodes/ports/names and reports `Error at line N:` messages; `write_tree_xsd(&factory, generic)` (aligned with upstream `include/@ros_pkg` and `BehaviorTree` shape) and `write_tree_schematron(&factory)` generate XSD/Schematron.
- **`XmlWriter`**: `write_xml`, `XmlWriter`, `write_nodes_model_xml`, and `write_tree_xml(&tree, &factory, add_metadata, add_builtin_models)`; supports subtree boundary extraction/deduplication/renaming, writing `TreeNodesModel` and `MetadataFields`, optional default `xmlns`, `PLAYACT_version`, port sorting, name validation, and `_uid`/`_fullpath` metadata.

## Related documentation and license

See Sections 9 and 11 of the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) for usage, and the [Cross-Validation Report](https://github.com/hushink/playact2/blob/main/docs/design/upstream-examples-cross-validation.md) for behavioral differences from the upstream v4.11.2 official examples.

Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
