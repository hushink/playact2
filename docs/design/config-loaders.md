# Config Format Loaders and Writers (JSON / YAML / TOML / RON)

English | [简体中文](config-loaders.zh-CN.md)

`playact2-config` provides four text configuration formats for `TreeDefinition` besides XML: JSON, YAML, TOML, and RON. It implements the core `TreeLoader` abstraction (`Source = str`) and works seamlessly with `Factory::build_definition` / `instantiate_tree`. In addition to the core `playact2`, it depends on `serde`, `serde_json`, `serde_yaml_ng`, `toml`, and `ron`.

## Unified Configuration Structure

All four formats share the same field model:

```json
{
  "id": "Main",
  "root": {
    "type": "Sequence",
    "name": "root",
    "ports": { "foo": "bar", "_failureIf": "x > 1" },
    "children": [
      { "type": "AlwaysSuccess" },
      {
        "type": "SetBlackboard",
        "ports": { "value": "42", "output_key": "x" }
      }
    ]
  }
}
```

| Field | Required | Description |
|---|---|---|
| `id` | Yes | Tree ID (`TreeDefinition::id`) |
| `root` | Yes | Root node configuration |
| `type` | One of `type` or `subtree` | Node registration name (`NodeDefKind::Node { registration_name }`) |
| `subtree` | One of `type` or `subtree` | Subtree reference ID (`NodeDefKind::SubTreeRef { tree_id }`) |
| `name` | No | Instance name (`NodeDef::instance_name`); omitted/empty string is treated as `None` |
| `ports` | No | `port name -> string value` mapping, **preserving written order**; values must be strings |
| `children` | No | Array of child node configurations; `subtree` nodes must not have `children` |
| `models` | No | Array of `TreeNodesModel` node/port metadata (`TreeDefinition.models`, same as XML) |

- Reserved pre/postcondition attributes (`_failureIf`, `_onSuccess`, etc.) are written directly as keys in `ports`; they are stripped and compiled by `Factory::set_condition_compiler` at instantiation time, consistent with XML.
- Examples for each format (YAML / TOML / RON):

```yaml
id: Main
root:
  type: Sequence
  children:
    - type: AlwaysSuccess
```

```toml
id = "Main"

[root]
type = "Sequence"
ports = { foo = "bar" }

[[root.children]]
type = "AlwaysSuccess"
```

```ron
(
  id: "Main",
  root: (
    type: "Sequence",
    ports: {"foo": "bar"},
    children: [(type: "AlwaysSuccess")],
  ),
)
```

### Multi-Tree Documents (`subtrees`)

The optional top-level `subtrees` array allows declaring subtree definitions referenced by the main tree in the same file:

```json
{
  "id": "Main",
  "root": {
    "type": "Sequence",
    "children": [ { "subtree": "Sub", "name": "call" } ]
  },
  "subtrees": [
    { "id": "Sub", "root": { "type": "AlwaysSuccess" } }
  ]
}
```

- `ConfigLoader::load_document(text)` / `load_document_file(path)` return `TreeDocument { main, subtrees }`;
- `TreeDocument::register_subtrees(&mut Factory)` registers each subtree via `Factory::register_tree_definition`, after which `factory.instantiate_tree(&document.main)` resolves `subtree` references (see [SubTreeRef Runtime Resolution](subtree-runtime.md));
- `ConfigWriter::write_document` / `write_document_file` write multi-tree documents; round-trips are equal in all four formats;
- Validation: main tree and subtree IDs must be unique and non-empty; subtree entries must not contain nested `subtrees` (all subtrees are listed at the top level);
- `ConfigLoader::load` / `load_text` / `load_file` (the `TreeLoader` single-tree interface) return an error when encountering a document containing `subtrees`, prompting to use `load_document`, rather than silently dropping subtrees;
- Free functions `load_tree_document_file` / `write_tree_document_file` infer the format from the extension.

### Node Models (`models`)

Both the main tree and `subtrees` entries may carry an optional `models` array, corresponding to `TreeDefinition.models` (consistent with XML `<TreeNodesModel>` metadata):

```json
{
  "id": "Main",
  "root": { "type": "AlwaysSuccess" },
  "models": [
    {
      "kind": "action",
      "id": "MoveTo",
      "description": "moves a robot",
      "ports": [
        { "direction": "input", "name": "target", "type": "u32", "default": "3", "description": "goal" },
        { "direction": "output", "name": "result" },
        { "direction": "inout", "name": "shared", "default": "" }
      ],
      "metadata": { "category": "nav", "icon": "move" }
    }
  ]
}
```

- `kind`: `action` / `condition` / `control` / `decorator` / `subtree`;
- `ports[].direction`: `input` / `output` / `inout`;
- `models[].description`, `ports[].type`, and `ports[].description` omitted or empty string are equivalent to `None`; `ports[].default` distinguishes omission from an empty string (`default: ""` is preserved as `Some("")`);
- Model `id` and port `name` must be non-empty and unique within the same tree; invalid models return `LoaderError` on load and write;
- `metadata` is an order-preserving string map corresponding to the fields of that model in `TreeDefinition.model_metadata` (the flattened result of XML `<MetadataFields>`); when writing, duplicate metadata keys for the same model return `LoaderError` (a configuration map cannot express duplicate keys); non-string values are rejected by serde.
- Round-trip writing in all four formats preserves model order and fields; `TreeDocument` round-trips the main tree's and each subtree's `models` separately.

## API

```rust
use playact2::TreeLoader;
use playact2_config::{
    ConfigFormat, ConfigLoader, ConfigWriter, TreeDocument, load_tree_file,
    load_tree_document_file, write_tree_file, write_tree_document_file,
};

let loader = ConfigLoader::new(ConfigFormat::Yaml);
let validated = ConfigLoader::new(ConfigFormat::Json).with_validator(MyValidator); // custom text validation
let def = loader.load(yaml_text)?;          // or loader.load_text(..) / loader.load_file(path)
let json = ConfigWriter::new(ConfigFormat::Json).write(&def)?;

let document: TreeDocument = loader.load_document(document_text)?;
document.register_subtrees(&mut factory)?;
let mut tree = factory.instantiate_tree(&document.main)?;

// Inferred automatically from extension (json / yaml / yml / toml / ron):
let def = load_tree_file("tree.toml")?;
write_tree_file(&def, "tree.ron")?;
let doc = load_tree_document_file("trees.json")?;
write_tree_document_file(&doc, "trees.yaml")?;
```

- `ConfigFormat::{Json, Yaml, Toml, Ron}` and `from_extension(&str)`.
- `ConfigLoader::new(format)`, `format()`, `load_text(&str)`, `load_file(path)`, `load_document(&str)`, `load_document_file(path)`, and implements `TreeLoader<Source = str>`.
- `ConfigLoader::with_validator` can inject a `ConfigValidator` (`validate(&self, text: &str) -> Result<(), LoaderError>`): it is called once on the raw configuration text before parsing; if it returns an error, loading is aborted (applies to `load_text` / `load_file` / `load_document` / `load_document_file` and `TreeLoader::load`).
- `ConfigWriter::new(format)`, `format()`, `write(&TreeDefinition)`, `write_file(&TreeDefinition, path)`, `write_document(&TreeDocument)`, `write_document_file(&TreeDocument, path)`.
- `TreeDocument { main, subtrees }`: `new`, `with_subtree`, `register_subtrees(&mut Factory)`.
- Free functions `load_tree_file` / `write_tree_file` / `load_tree_document_file` / `write_tree_document_file` infer the format from the extension; unsupported or missing extensions return `LoaderError`.

## Validation and Errors

- Top-level and node structures both enable `deny_unknown_fields`; unknown fields report parse errors (e.g. JSON's `unknown field 'bogus'`).
- Format parse errors are prefixed with the format name: `JSON parse error: ...` / `YAML parse error: ...` / `TOML parse error: ...` / `RON parse error: ...`.
- Structural conversion errors (`LoaderError`):
  - both `type` and `subtree` present: `define either 'type' or 'subtree', not both`;
  - both missing/empty: `node must define 'type' or 'subtree'`;
  - `subtree` node with `children`: `subtree '<id>' must not have children`.
- Both keys and values of `ports` must be strings (custom deserialization rejects non-string values such as numbers/booleans).
- When writing, if a `NodeDefKind::SubTreeRef` has child nodes, it returns `LoaderError`; all other fields are written completely per the configuration model, and round-trips are equal in all four formats (including port order and omission of empty fields).
- The `TreeDefinition` referenced by a `subtree` in configuration can be registered via `Factory::register_tree_definition` and resolved at instantiation time (expanded into a `SubTree` wrapper node + subtree root; see [SubTreeRef Runtime Resolution](subtree-runtime.md)); runtime references reject port remapping by default, and support `{port}`/literal remapping after enabling `Factory::set_runtime_subtree_remapping(true)`.

## Differences from Upstream

- BehaviorTree.CPP officially supports only XML; this configuration format is a playact2 extension based on the format-agnostic IR (`TreeDefinition`/`NodeDef`) and does not aim for compatibility with any third-party JSON/YAML tree format.
- Port values are strictly strings (no implicit YAML/TOML scalar-to-string conversion), avoiding cross-format ambiguity.

## Blackboard / Tree JSON Export and Import

- `BlackboardJsonCodec` plus `export_blackboard_json` / `import_blackboard_json` / `export_tree_json` / `import_tree_json`: typed-envelope format (`{"__type": "...", "value": ...}` per entry) with custom converters registered via `with_type::<T>(name)`; imports are validated atomically before writing.
- BehaviorTree.CPP-compatible helpers (upstream plain-JSON wire format): `export_blackboard_json_compat` / `import_blackboard_json_compat` / `export_tree_json_compat` / `import_tree_json_compat`, matching upstream `ExportBlackboardToJSON` / `ImportBlackboardFromJSON` / `ExportTreeToJSON` / `ImportTreeFromJSON`. Built-in scalars and homogeneous vectors are written as plain JSON values (no envelope); fresh imports map small integers to `i32`, out-of-range integers to `i64`/`u64`, floats to `f64`, strings/bools as-is, homogeneous arrays from their first element (`Vec<i32>`/`Vec<f64>`/`Vec<bool>`/`Vec<String>`), and `null` to `()`. Existing typed blackboard entries coerce JSON numbers/arrays back to their type when lossless. Empty arrays and custom `__type` objects/arrays are rejected (use the typed codec for custom types). Tree JSON contains a single entry keyed by the tree ID (or root node name when no tree ID is set) because playact2 has one shared blackboard instead of upstream's per-subtree blackboards.

## Tests

`crates/playact2-config/tests/config.rs` (6): all four formats load the same `TreeDefinition`, port order preservation and `subtree` reference node resolution, invalid nodes/unknown fields/non-string ports/format syntax errors, four-format write round-trips, extension inference and file I/O, and loaded results instantiated and ticked through `Factory`.
`crates/playact2-config/tests/document.rs` (3): multi-tree document loading and `register_subtrees` + `Factory::instantiate_tree` end-to-end, duplicate/nested/empty ID validation and single-tree `TreeLoader::load` rejecting documents with subtrees, four-format `write_document` round-trips and document file I/O.
`crates/playact2-config/tests/models.rs` (3): JSON model parsing (five kinds / three directions / defaults / descriptions), four-format round-trips of single-tree and multi-tree document models, empty ID/duplicate model/empty port/duplicate port/unknown field and invalid enum value validation.
`crates/playact2-config/tests/model_metadata.rs` (2): model `metadata` parsing and four-format single-tree/multi-tree document round-trips, rejection of non-string metadata values, and error on duplicate metadata keys when writing.

`crates/playact2-config/tests/validator.rs` (2): a custom `ConfigValidator` receives the raw text before parsing and loading succeeds; validation failure errors propagate unchanged in `load_text` / `load_document`.
