# playact2-macros

Procedural macro crate for `playact2`, providing `#[derive(BTNode)]`, which generates a node manifest (`NodeManifest`), `Default`, and `FromPortValues` implementations from struct fields.

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2-macros.svg)](https://crates.io/crates/playact2-macros)
[![docs.rs](https://docs.rs/playact2-macros/badge.svg)](https://docs.rs/playact2-macros)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

English | [简体中文](https://github.com/hushink/playact2/blob/main/crates/playact2-macros/README.zh-CN.md)

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md)

## Installation

Prerequisites: Rust 1.95 or newer (edition 2024).

Normally you do not need to depend on this crate directly: `playact2` already re-exports `BTNode`, so after importing `playact2` you can write `use playact2::BTNode;` or `use playact2::*;`. Add the crate directly only when you need the procedural macro crate on its own:

```bash
cargo add playact2 playact2-macros
```

## Usage

```rust
use playact2::*;

#[derive(BTNode)]
#[node(name = "MoveTo", kind = "action", description = "Move to a target")]
struct MoveTo {
    #[port(input, required = true, description = "Target id")]
    target: Input<u32>,
    #[port(output)]
    done: Output<bool>,
}

impl Node for MoveTo {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let target = self.target.get(ctx)?;
        self.done.set(ctx, target > 0)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}
```

See `playact2` for a complete runnable example:

```bash
cargo run -p playact2 --example quick_start
```

## Attributes

Container attribute `#[node(...)]`:

| Option | Description |
|---|---|
| `name = "..."` | Node name registered in the factory, XML, and configuration |
| `kind = "action\|condition\|control\|decorator"` | Node category written into the manifest; must match the value returned by `Node::kind()` (see Usage Guide §4.1 for how to choose) |
| `description = "..."` | Description written into `TreeNodesModel` |

Port field attribute `#[port(...)]`:

| Option | Description |
|---|---|
| `input` / `output` / `inout` | Port direction (choose exactly one; required) |
| `required = true\|false` | Whether the port is required; defaults to `true` |
| `default = "..."` | Default value (input/inout ports only; rejected on output ports) |
| `description = "..."` | Port description |
| `convertible` | Allow string port conversion |

> `#[derive(BTNode)]` generates the manifest `kind` but does not implement `Node`; your manual `impl Node::kind()` must return the matching `NodeKind`. See Section 4.1 of the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md#41-choosing-nodekind-for-custom-nodes) for the `Action` / `Condition` / `Decorator` / `Control` decision guide.

## Documentation and license

See Section 4 of the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) for usage examples, and the [Core Abstraction Layer Document](https://github.com/hushink/playact2/blob/main/docs/design/milestone-1-abstractions.md) for the abstraction contracts.

Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
