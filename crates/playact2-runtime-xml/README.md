# playact2-runtime-xml

Live XML observer for `playact2` runtime trees: maps the static tree structure (registration names, raw ports, hierarchy) and runtime node states into XML nodes, and builds loadable `TreeDefinition` XML from the captured metadata.

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2-runtime-xml.svg)](https://crates.io/crates/playact2-runtime-xml)
[![docs.rs](https://docs.rs/playact2-runtime-xml/badge.svg)](https://docs.rs/playact2-runtime-xml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

English | [简体中文](https://github.com/hushink/playact2/blob/main/crates/playact2-runtime-xml/README.zh-CN.md)

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [XML Crate](https://github.com/hushink/playact2/blob/main/crates/playact2-xml/README.md)

## Installation

Prerequisites: Rust 1.95 or newer (edition 2024).

```bash
cargo add playact2 playact2-runtime-xml
```

## Quick start

```rust
use std::time::Duration;

use playact2::*;
use playact2_runtime_xml::RuntimeXmlObserver;

let clock = ManualClock::new();
let observer = RuntimeXmlObserver::new();
let handle = observer.clone(); // share live state with a GUI/monitor thread

let mut tree = TreeBuilder::new()
    .named("Main")
    .with_clock(Box::new(clock.clone()))
    .with_observer(Box::new(observer))
    .build(seq().named("root").child(sleep(50).named("wait")))?;

tree.tick_once()?;
println!("{}", handle.render_xml().unwrap());
// <root PLAYACT_format="1" main_tree_to_execute="Main" tick_seq="1" root_state="running">
//   <BehaviorTree ID="Main">
//     <Sequence name="root" _id="0" _state="running">
//       <Sleep name="wait" msec="50" _id="1" _state="running"/>
//     </Sequence>
//   </BehaviorTree>
// </root>

let definition_xml = handle.render_definition_xml()?; // loadable via playact2-xml
```

The observer receives `Observer::on_tree_structure(&TreeMetadataSnapshot)` when the tree is built, when it is added at runtime, and on `Tree::broadcast_tree_snapshot`; runtime states come from `on_tree_snapshot` and events (`NodeStateChanged`, `TickStarted/Finished`).

## Capabilities overview

- **Live runtime XML (`render_xml`)**: uses real node registration tags (`Sequence`, `Sleep`, ...), falling back to the node kind tag (`Control`, `Decorator`, `Action`, `Condition`) when a node has no registration name. Node attributes include `name`, port values, `_id` (`NodeId`), and `_state` (`idle`/`running`/`success`/`failure`/`skipped`); `<root>` carries `tick_seq`, `root_state`, and `main_tree_to_execute` when a tree ID is present. Attribute values are XML-escaped.
- **Loadable definition export (`tree_definition`, `render_definition_xml`)**: reconstructs a `TreeDefinition` from captured structure metadata and serializes standard `<root PLAYACT_format="1">` XML through `playact2-xml` (including `<SubTree>` extraction). Requires a non-empty tree ID and a registration name on every node; otherwise returns `RuntimeXmlError::{NotReady, MissingTreeId, MissingRegistrationName, InvalidStructure, Serialization}`.
- **Cheap shared handle**: `RuntimeXmlObserver` is `Clone`; clones share one `Arc<Mutex<...>>` state, so a GUI/monitor thread can read `render_xml()`/`render_definition_xml()` while the tick thread feeds the boxed observer.
- **No core XML dependency**: XML rendering/export lives in this crate; `playact2` only exposes the additive `TreeMetadataSnapshot` / `Observer::on_tree_structure` hook.

Notes:

- Live XML is a display/monitor view: runtime attributes `_state`/`_id` and root `tick_seq`/`root_state` are not accepted by `XmlLoader`; use `render_definition_xml()` for loadable definitions.
- Definition XML does not include `<TreeNodesModel>` models; combine with `XmlWriter`/`Factory` if model sections are required.
- Unnamed trees still render live XML (without `BehaviorTree ID` / `main_tree_to_execute`), but definition export requires `TreeBuilder::named` (or `Factory::instantiate_tree`).

## Related documentation and license

See Section 5.2/9 of the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) and the [XML design document](https://github.com/hushink/playact2/blob/main/docs/design/xml-loader.md).

Licensed under Apache-2.0; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
