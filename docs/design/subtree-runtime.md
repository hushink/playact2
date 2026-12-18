# SubTreeRef Runtime Resolution

English | [简体中文](subtree-runtime.zh-CN.md)

Completes runtime resolution of `NodeDefKind::SubTreeRef { tree_id }` in `Factory::build_definition` / `Factory::instantiate_tree`:
through subtree definitions registered in the factory, references are expanded into a `SubTree` wrapper node + subtree root, so that configuration formats (JSON/YAML/TOML/RON) and manually constructed
formatted IR can directly express subtree reuse (the XML loader still expands subtrees at load time and is unaffected).

## Factory API

```rust
use playact2::{Factory, NodeDef, TreeDefinition};

let mut factory = Factory::new();
factory.register_builtins()?;
factory.register_tree_definition(TreeDefinition::new(
    "Sub",
    NodeDef::new("Sequence").with_child(NodeDef::new("AlwaysSuccess")),
))?;

let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Sequence").with_child(
        NodeDef::subtree_ref("Sub").with_instance_name("call"),
    ),
);
let tree = factory.instantiate_tree(&def)?;
```

- `Factory::register_tree_definition(TreeDefinition) -> Result<(), LoaderError>`: registers a subtree definition by `def.id`; duplicate IDs return an error.
- `Factory::tree_definition(&self, id: &str) -> Option<&TreeDefinition>`: looks up a registered definition.
- `Factory::tree_definition_ids(&self) -> Vec<&str>`: returns all registered subtree definition IDs sorted by ID.
- `Factory::unregister_tree_definition(&mut self, id: &str) -> bool`: removes a subtree definition (returns whether it existed and was removed); instantiating a `SubTreeRef` referencing that ID afterwards reports an unknown subtree error; it can be registered again.
- `Factory::registered_names(&self) -> Vec<&str>`: returns all registered node names sorted by name.
- `Factory::unregister(&mut self, name: &str) -> bool`: removes a node registration (returns whether it existed and was removed); afterwards `contains` / `manifest` / `node_models` / `build` / instantiation no longer include that node; it can be registered again.
- `Factory::set_runtime_subtree_remapping(bool)`: enables/disables runtime `SubTreeRef` port remapping (disabled by default).
- `Factory::set_strict_subtree_ports(bool)`: enables/disables mandatory port validation for the runtime `SubTree` model (disabled by default).
- `build_definition(&NodeDef)` / `instantiate_tree(&TreeDefinition)` resolve `SubTreeRef`.

## Expansion Rules

`NodeDef::subtree_ref("Sub").with_instance_name("call")` expands to the same node structure as the XML loader:

```text
SubTree(name="call", ports={ID="Sub"})
└── <root node and subtree defined by Sub>
```

- The wrapper node uses the registered `SubTree` node (provided by `Factory::register_builtins`; if `SubTree` is not registered, an unknown node error is returned).
- The wrapper node's instance name comes from `SubTreeRef.instance_name`, defaulting to `tree_id` (consistent with XML expansion rules).
- The wrapper node's child is the recursively built root node of the subtree definition; `SubTreeRef`s, condition attributes, node ports, etc. inside the subtree are all handled normally.
- A subtree definition can be referenced multiple times in the same tree (each reference builds its own wrapper node and subtree instance independently).
- **Port remapping (opt-in)**: after calling `Factory::set_runtime_subtree_remapping(true)`, ordinary ports on `SubTreeRef` act as substitution rules for `{port}` pointers inside the subtree:
  - a `{name}` pointer value is replaced by the mapped value, while other values are literals;
  - remapping composes layer by layer through nested subtrees (the outer layer applies first to the `SubTreeRef` port values of the inner layer);
  - remapping only applies to attribute ports (`ports`), not to script condition attribute script text;
  - condition attributes on `SubTreeRef` (`_failureIf`, `_onSuccess`, etc.) are preserved and compiled onto the `SubTree` wrapper node (requires `Factory::set_condition_compiler`).
- **Subtree model port defaults/mandatory validation (opt-in)**: a registered subtree definition can declare a `SubTree` model in its `models` (`NodeModelKind::SubTree`, ID equal to the subtree ID):
  - when runtime remapping is enabled, model ports not explicitly remapped and having a `default` participate in remapping with their default values (a `{name}` in the default value composes with upper-layer remapping); explicit remapping takes precedence;
  - after enabling `Factory::set_strict_subtree_ports(true)`, model ports that are not explicitly remapped and have no `default` return `LoaderError` (message includes the subtree ID and port name).
- When remapping is not enabled (the default), a `SubTreeRef` with ports still returns an error (backward compatibility).

## Errors

| Case | `LoaderError` message |
|---|---|
| Unregistered `tree_id` | `unknown subtree '<id>'; register it with Factory::register_tree_definition` |
| Recursive reference (including self-reference) | `recursive subtree reference detected: A -> B -> A` |
| `SubTreeRef` carries ports while remapping is disabled by default | `SubTreeRef '<id>' with port remapping is not supported at instantiation; expand/remap it in the loader or enable Factory::set_runtime_subtree_remapping` |
| Missing mandatory model port under strict port validation | `subtree '<id>' is missing mandatory port '<port>' declared in <TreeNodesModel>` |
| Duplicate registration of the same ID | `tree definition '<id>' is already registered` |

## Relationship with Upstream / XML Loader

- The XML loader expands `<SubTree>` and port remapping (`{port}` substitution) at load time, so a `TreeDefinition` obtained from XML loading does not contain `SubTreeRef`;
  runtime resolution mainly serves configuration formats and manually built IR (optionally enabling port remapping with the same rules as XML).
- Upstream `SubTreeNode` implements scoping through an independent subtree Blackboard; this project follows the approved shared blackboard model, so runtime references are fully consistent with XML expansion.
- Missing `SubTree` node registration (without calling `register_builtins` or manually registering it) returns an unknown node error at build time.

## Tests

`crates/playact2/tests/subtree_runtime.rs` (4): registering a subtree resolves into a `SubTree` wrapper node along with paths/node count, execution of nested and repeated references,
errors for unknown subtree / duplicate registration / port remapping / cyclic reference (including self-reference), root node being a `SubTreeRef`, and direct construction via `build_definition`.

`crates/playact2/tests/subtree_runtime_remap.rs` (5): opt-in remapping and literal/pointer replacement end-to-end, composed remapping through nested subtrees,
`SubTreeRef` condition attributes preserved and compiled onto the wrapper node, subtree model default port remapping with explicit precedence, strict-mode mandatory port error and relaxed-mode pass.

`crates/playact2/tests/factory_unregister.rs` (2): `Factory::unregister` removes a node registration (manifest/build/models updated in sync) and allows re-registration,
`Factory::unregister_tree_definition` removes a subtree definition (referencing instantiation errors) and allows re-registration.

`crates/playact2/tests/factory_introspection.rs` (2): ordering of `registered_names` and `tree_definition_ids` and tracking of registration/unregistration changes.
