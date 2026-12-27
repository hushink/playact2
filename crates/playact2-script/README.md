# playact2-script

Script expression engine and node crate for `playact2`, providing a [Rhai](https://rhai.rs)-based scripting language, blackboard adaptation, script action/condition nodes, XML pre/post condition compilation, and a configurable `TestNode`.

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2-script.svg)](https://crates.io/crates/playact2-script)
[![docs.rs](https://docs.rs/playact2-script/badge.svg)](https://docs.rs/playact2-script)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

English | [简体中文](https://github.com/hushink/playact2/blob/main/crates/playact2-script/README.zh-CN.md)

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [Scripting Design Document](https://github.com/hushink/playact2/blob/main/docs/design/scripting.md) · [Pre/Post Conditions](https://github.com/hushink/playact2/blob/main/docs/design/conditions.md) · [TestNode](https://github.com/hushink/playact2/blob/main/docs/design/test-node.md)

## Installation and quick start

Prerequisites: Rust 1.95 or newer (edition 2024).

Add the crates from crates.io:

```bash
cargo add playact2 playact2-script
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
        ScriptNode::new("count += 1; let label = \"count=\" + count")?.with_enums(Arc::clone(&enums));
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

## Capabilities overview

- **Expression engine**: native Rhai syntax (`let`/`const` declarations, `=`, compound assignments, arithmetic/bitwise/comparison/logical operators, `if` expressions, `while`/`for` loops, functions, arrays/maps, `//` and `/* ... */` comments). Strings use double quotes; Rhai `true`/`false` map to `Int(1)`/`Int(0)` at the `ScriptValue` boundary. The upstream `@key` root-blackboard prefix is accepted and resolves to the plain `key` on the shared blackboard.
- **Playact2 bindings**: variables referenced by a script are preloaded from `ScriptEnv` (including typed blackboard entries) and enum constants; new or changed variables are written back through `ScriptEnv::set`. Unknown functions fall back to `ScriptEnv::call_function` / `ScriptFunctions`.
- **Functions and enums**: built-in `abs`, `min`, `max`, `int`, `double`, and `string`; `ScriptFunctions` / `ScriptEnv::call_function` support shared custom functions; `ScriptEnums` provides an enum constant table.
- **Nodes and factory integration**: `ScriptNode`, `ScriptConditionNode`, `PreconditionNode`, `TestNode`/`TestNodeConfig`; `ScriptFactoryExt` for convenient registration and TestNode JSON replacement rules. Script writes go through the tracked `BlackboardMut` guard and emit blackboard observer events immediately per assignment (standalone `BlackboardEnv::new(&mut Blackboard)` keeps recording changes for `take_changes()`).
- **Pre/post conditions**: `ScriptConditionCompiler` compiles XML condition attributes (`_failureIf`, `_successIf`, `_skipIf`, `_while`, `_onlyIf`, `_onStart`, `_onSuccess`, `_onFailure`, `_onHalted`, `_post`) into Guards/Hooks; enabled in `playact2-xml` via `XmlLoader::with_script_conditions()`.
- **Debug checkpoints / script breakpoints**: script execution reports per-line checkpoints through `ScriptEnv::script_breakpoint` (default no-op); `ScriptNode`/`ScriptConditionNode` forward them to `NodeContext::script_breakpoint` → `Observer::on_script_breakpoint`, enabling Monitor `script_line` breakpoints and line-accurate pause/resume inside script evaluation (Rhai debugger breakpoints per line; returning an error aborts evaluation).
- **Limits**: variable types of existing blackboard entries never change; Rhai engine limits are 256 KiB source, 64 KiB strings, expression depth 64/32, 32 call levels, 10,000 operations, 256 variables, 64 functions, and 4,096 array/map entries.

## Related documentation and license

For the full syntax and examples, see Section 12 of the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md); for XML integration, see the [XML Loader Document](https://github.com/hushink/playact2/blob/main/docs/design/xml-loader.md).

Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
