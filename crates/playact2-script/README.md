# playact2-script

English | [简体中文](README.zh-CN.md)

Script expression engine and node crate for `playact2`, providing BehaviorTree.CPP-style script syntax, blackboard adaptation, script action/condition nodes, XML pre/post condition compilation, and a configurable `TestNode`.

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [Scripting Design Document](https://github.com/hushink/playact2/blob/main/docs/design/scripting.md) · [Pre/Post Conditions](https://github.com/hushink/playact2/blob/main/docs/design/conditions.md) · [TestNode](https://github.com/hushink/playact2/blob/main/docs/design/test-node.md)

## Installation and Quick Start

Prerequisites: Rust 1.95 or newer (edition 2024). Currently referenced via path dependencies:

```toml
[dependencies]
playact2 = { path = "path/to/playact2/crates/playact2" }
playact2-script = { path = "path/to/playact2/crates/playact2-script" }
```

Use `ScriptNode` in `seq()` to write to the blackboard, and `ScriptConditionNode` to read enum constants and blackboard variables:

```rust
use std::sync::Arc;

use playact2::{Blackboard, Key, NodeState, TreeBuilder, node, seq};
use playact2_script::{ScriptConditionNode, ScriptEnums, ScriptNode};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let enums = Arc::new(
        ScriptEnums::new()
            .with_enum("BATT", 1)
            .with_enum("CONTROLLER", 2),
    );

    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("count"), 4)?;
    bb.set(&Key::<i64>::new("device"), 1)?;

    let script =
        ScriptNode::new("count += 1; label := 'count=' .. count")?.with_enums(Arc::clone(&enums));
    let condition = ScriptConditionNode::new("device == BATT")?.with_enums(enums);

    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(seq().child(node(script)).child(node(condition)))?;
    assert_eq!(tree.tick_once()?, NodeState::Success);
    assert_eq!(tree.blackboard().get(&Key::<i64>::new("count"))?, Some(5));
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("label"))?,
        Some("count=5".to_string())
    );
    Ok(())
}
```

Run the example from the repository root:

```bash
cargo run -p playact2-script --example script_nodes
```

## Capabilities Overview

- **Expression engine**: literals (integers, hexadecimal, floating-point/exponential, booleans, string escapes), `;` statement sequences, `:=` to create or update variables, `=` and compound assignment (which require the variable to exist), arithmetic/bitwise/comparison/logical/ternary/`..` concatenation, `//` and `/* ... */` comments, and `@`-prefixed identifiers.
- **Functions and enums**: built-in `abs`, `min`, `max`, `int`, `double`, and `string`; `ScriptFunctions` / `ScriptEnv::call_function` support shared custom functions; `ScriptEnums` provides an enum constant table.
- **Nodes and factory integration**: `ScriptNode`, `ScriptConditionNode`, `PreconditionNode`, `TestNode`/`TestNodeConfig`; `ScriptFactoryExt` for convenient registration and TestNode JSON replacement rules. Script writes trigger blackboard observer events.
- **Pre/post conditions**: `ScriptConditionCompiler` compiles XML condition attributes (`_failureIf`, `_successIf`, `_skipIf`, `_while`, `_onlyIf`, `_onStart`, `_onSuccess`, `_onFailure`, `_onHalted`, `_post`) into Guards/Hooks; enabled in `playact2-xml` via `XmlLoader::with_script_conditions()`.
- **Limits**: variable types are determined by the blackboard entry and never change; nesting depth is capped at 128 and operator count at 256.

## Related Documentation and License

For the full syntax and examples, see Section 12 of the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md); for XML integration, see the [XML Loader Document](https://github.com/hushink/playact2/blob/main/docs/design/xml-loader.md).

Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
