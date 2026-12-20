# BT.CPP v4-Compatible XML Loader and Writer (playact2-xml)

English | [简体中文](xml-loader.zh-CN.md)

> Standalone optional crate: `crates/playact2-xml`, depending on `roxmltree`; the core library keeps zero third-party dependencies.
> Goal: read/write BehaviorTree.CPP v4 format XML ↔ format-agnostic `TreeDefinition` ↔
> `Factory::instantiate_tree`, which performs strict port validation against registered node manifests and instantiates `Tree`.

## 1. API

```rust
use playact2::TreeLoader;
use playact2_xml::{XmlLoader, XmlWriter, write_nodes_model_xml, write_xml};

let loader = XmlLoader::new();
let def = loader.load(xml_text)?;               // text (includes require a base directory)
let custom = XmlLoader::new().with_include_resolver(MyResolver); // custom <include> resolution
let validated = XmlLoader::new().with_validator(MyValidator); // custom document validation (called before parsing the root and each include)
let strict = XmlLoader::new().with_strict_subtree_ports(); // error on missing required model ports (off by default)
let def = XmlLoader::with_base_dir(dir).load(xml_text)?;
let def = loader.load_file("path/to/tree.xml")?; // file (includes resolve relative to each file's directory)
let doc = loader.load_document(xml_text)?;       // multi-tree document: main + remaining BehaviorTree definitions (subtrees expanded)
let doc = loader.load_document_file("path/to/tree.xml")?; // load a multi-tree document from a file
// TreeDocument { main, subtrees } is provided by the playact2 core and re-exported by playact2_config; doc.register_subtrees(&mut factory)
let models = loader.load_models(xml_text)?;      // extract only TreeNodesModel (supports full tree documents or model-only documents)
let models = loader.load_models_file("models.xml")?; // load models from a file (includes resolve relative to the file's directory)

let xml = XmlWriter::new().write(&def)?;          // write back BT.CPP v4 XML text
let xml = write_xml(&def)?;                       // convenience function
XmlWriter::new().write_file(&def, "out.xml")?;    // write to file
let models_xml = XmlWriter::new().write_node_models(&models)?; // write model document
let models_xml = write_nodes_model_xml(&factory)?;             // generated from the Factory's registered manifest

let factory = /* registered nodes (register_builtins / register_ports, etc.) */;
let tree = factory.instantiate_tree(&def)?;
```

`XmlLoader` implements `TreeLoader<Source = str>`.

Custom include resolution is provided by implementing `IncludeResolver`:

```rust
use playact2::LoaderError;
use playact2_xml::{IncludeResolver, ResolvedInclude, XmlLoader};

struct MyResolver;
impl IncludeResolver for MyResolver {
    fn resolve(&self, path: &str, base_dir: Option<&std::path::Path>) -> Result<ResolvedInclude, LoaderError> {
        Ok(ResolvedInclude {
            canonical_id: format!("mem://{path}"),
            xml: String::new(),                       // included document text
            base_dir: base_dir.map(std::path::Path::to_path_buf),
        })
    }
}
```

## 2. Supported XML Features

- XML namespaces: supports default namespaces and prefixed elements/attributes (matching `PLAYACT_format`, `ID`, ports, etc. by local name); `xmlns`/`xmlns:*` declarations do not leak into ports or metadata. `verify_xml` provides root-format (`PLAYACT_format="1"`), structural, name, and port validation with 1-based `Error at line N:` messages (matching upstream `VerifyXML`) and `write_tree_xsd` / `write_tree_schematron` generate schemas (XSD includes `include/@ros_pkg`, the upstream `BehaviorTree` shape, model/port `description` attributes, and `MetadataFields`); external validators can still be plugged in via `XmlValidator`.
- `<root PLAYACT_format="1" main_tree_to_execute="...">`:
  - `PLAYACT_format` must be `"1"`, otherwise an error is reported;
  - when `main_tree_to_execute` is omitted, if only one `<BehaviorTree>` is defined it is used, otherwise an error is reported;
  - an error is reported if the main tree ID does not exist.
- `<BehaviorTree ID="...">`: must contain an ID and exactly one root node element; duplicate IDs error (files skipped by cyclic/duplicate includes do not trigger duplication).
- Regular nodes: element tag name → `NodeDefKind::Node.registration_name`; attributes → ports (`name` attribute is the instance name and does not enter ports); child elements → `children`.
- Upstream metadata attributes `_description`, `_fullpath`, and `_uid` are accepted and ignored on nodes and `<SubTree>` (they do not enter `ports` and are not stored/written); `<BehaviorTree _description="...">` is likewise ignored.
- Condition attributes (`_failureIf`, etc.) still error by default and must be enabled with `with_script_conditions()`; other unknown `_` attributes (such as `_bogus`) still error.
- `<TreeNodesModel>`: parsed into `TreeDefinition.models: Vec<NodeModel>` (Groot2 metadata); supports `Action` / `Condition` / `Control` / `Decorator` / `SubTree` models and `input_port` / `output_port` / `inout_port` declarations:
  - Model `ID` and port `name` must be non-empty; duplicate model `ID`s (including after include merging) or duplicate port names within the same model report errors;
  - Model `description` supports either an attribute or a `<description>` child element (both present errors); port descriptions support either a `description` attribute or element text (both present errors);
  - Port `type` / `default` are stored as-is;
  - Attributes of `<Metadata attr="value" .../>` inside `<MetadataFields>` are stored in appearance order, flattened, as `TreeDefinition.model_metadata: Vec<ModelMetadata { model_id, fields: Vec<(String, String)> }>` (at most one record per model; empty fields are not recorded); unknown `<MetadataFields>` child elements or a `<Metadata>` with child elements report errors;
  - When writing, `model_metadata` is looked up by model ID and `<MetadataFields>` is output at the end of the model (one `<Metadata key="value" />` per field; field names must be valid XML names, and values are escaped);
  - Only one `<TreeNodesModel>` is allowed per document; models from multiple `<include>` files are merged;
  - Model default-port remapping: when expanding a `<SubTree>` without `_autoremap`, model ports that are not explicitly remapped and have a `default` participate in remapping using the default value; explicit attributes take precedence; `default=""` is treated as a declared default (replaced with the empty string); `inout_port` is handled the same as input; `{name}` in default values composes with outer remapping;
  - `_autoremap="true"` (or anything other than `false`/`0`) keeps identity mapping and skips model default ports; `_autoremap="false"`/`0` applies defaults as usual;
  - Default (lenient) loading does not check whether ports without a `default` are remapped, and unremapped `{port}` pointers remain as-is; after calling `XmlLoader::with_strict_subtree_ports()`, model ports (input/output/inout) in non-`_autoremap` subtrees that lack a `default` and are not explicitly remapped report errors (the error message includes the subtree ID and port name); `default=""` and `_autoremap="true"` do not error.
- Opt-in options related to cross-validation against official upstream examples (strict error behavior remains the default):
  - `XmlLoader::with_anonymous_trees()`: when `<BehaviorTree>` omits `ID`, automatically names it `BehaviorTree_0`, `BehaviorTree_1`, …;
  - `XmlLoader::with_main_tree(id)`: specifies a default main tree when the XML does not set `main_tree_to_execute`;
  - `XmlLoader::with_runtime_subtrees()`: keeps `<SubTree>` references not defined in the current document as `NodeDefKind::SubTreeRef`, resolved at instantiation time by `Factory::register_tree_definition`.
  See [upstream-examples-cross-validation.md](upstream-examples-cross-validation.md) for details.
- `<include path="..."/>`:
  - By default, resolved relative to **the directory of the file containing it**;
  - Deduplicates by canonicalized path, supporting cyclic/self-includes and repeated includes (silently skipping already visited files);
  - Text loading (`TreeLoader::load`) requires `XmlLoader::with_base_dir` or `load_file`, otherwise an error is reported;
  - `XmlLoader::with_include_resolver` can substitute a custom `IncludeResolver` (virtual paths/remote loading, etc.): the resolver returns `canonical_id` (deduplication key), `xml`, and `base_dir` for nested includes; its errors propagate unchanged, and it also applies to `load_models`.
- `<SubTree ID="..." .../>`:
  - References a `<BehaviorTree ID="...">` in the same document/includes;
  - Other attributes are port remappings: `port="{name}"` replaces `{port}` pointers inside the subtree; `port="literal"` replaces with a literal; remappings of nested subtrees are composed with outer remappings; upstream root/global pointers `{@key}` resolve to the plain key `key` on the shared blackboard (likewise `@key` in scripts and `Blackboard` APIs);
  - `_autoremap` keeps identity mapping under playact2's shared blackboard model and skips model default-port remapping;
  - The expansion result is a `SubTree` node (`NodeDefKind::Node { registration_name: "SubTree" }`, port `ID=<tree_id>`, instance name taken from the `name` attribute and defaulting to the referenced tree ID) whose only child is the expanded subtree root—preserving the subtree boundary for path/snapshot/monitoring visibility;
  - Undefined subtree ID → error; recursive subtree references (A → B → A) → error.

## 3. Writing Rules (`XmlWriter`)

- Generates `<root PLAYACT_format="1" main_tree_to_execute="<def.id>">` containing the main tree `<BehaviorTree ID="<def.id>">`; `XmlWriter::with_default_namespace(uri)` writes `xmlns="<uri>"` on `<root>` (elements themselves are still output by local name; the same applies to `write_node_models`).
- Regular nodes are written as `<RegistrationName name="instance name" port="value" ...>` (`name` is written only when `instance_name` exists; nodes without children use a self-closing tag).
- Each expanded `SubTree` boundary node (`registration_name == "SubTree"`, port `ID`, exactly one child) is **extracted** into a standalone `<BehaviorTree ID="...">` definition, with `<SubTree ID="..." name="..." />` written in its original position:
  - identical subtree content reuses the same tree ID (deduplication);
  - when the same `ID` corresponds to different subtree content, it is automatically renamed to `<ID>_1`, `<ID>_2`, … (avoiding the main tree ID);
  - nested subtrees are likewise extracted recursively;
  - therefore load → write → reload yields an exactly equal structure in a single round-trip in common cases; subtrees with the same ID and different remappings may have reference IDs renamed after round-trip, but remain semantically equivalent.
- Attribute values and IDs are XML-escaped (`& < > " '`); element names/port names must be valid XML names (`[A-Za-z_][A-Za-z0-9_.-]*`), otherwise `LoaderError` is returned.
- If `models` is non-empty, writes `<TreeNodesModel>` after all `<BehaviorTree>` elements: model tags are `Action`/`Condition`/`Control`/`Decorator`/`SubTree`, port descriptions are written as element text, and the model description is written as a `<description>` child element; empty descriptions/empty `type` are omitted, while `default=""` is preserved.
- `XmlWriter::write_node_models(models)` generates a `<root PLAYACT_format="1">` document containing only `<TreeNodesModel>` (an empty list omits `TreeNodesModel`); `write_nodes_model_xml(&factory)` is equivalent to calling it with `factory.node_models()`:
  - includes **all** registered nodes in the Factory (including built-in nodes), sorted by registration name, with ports in manifest declaration order;
  - port `type` is the Rust `std::any::type_name::<T>()` text (e.g. `f64`, `alloc::string::String`);
  - only maps the manifest's `name`/`kind`/`description`/port direction/default/description; does not express the `required` flag and does not include subtree definition models.
- `XmlLoader::load_models(xml)` reuses the tree loader's root/format/include validation and model validation, but does not require a `BehaviorTree` to be defined.
- Unexpanded `SubTreeRef` nodes, `SubTree` wrapper nodes missing the `ID` port or not having exactly one child return `LoaderError`.
- Output does not include an XML declaration or comments.
- Write validation: `& < > " '` in attributes/text as well as `\t`/`\n`/`\r` are escaped as entities/numeric character references to preserve round-trip consistency; XML 1.0 illegal characters (such as NUL) error; reserved port names (`name`, `xmlns`, unknown `_` prefixes) and empty/duplicate model IDs error; tree nesting depth limit is 256.
- Load safety limits: default `<include>` file resolution is confined to the initial base directory (no `..`/absolute-path escape); include depth limit 64, included file count limit 1024, single included file size limit 16 MiB; `xml:*` namespace attributes are ignored, duplicate local attribute names error; XML node depth limit 256; subtree expansion depth limit 256 where each `SubTree` level counts as two nesting levels (matching upstream 4.11.2; runtime `SubTreeRef` expansion uses the same two-level rule), total expanded node count limit 100000; `roxmltree` disallows DTDs and limits the node count to 1000000.

## 4. Explicitly Unsupported (v1)

- Pre/postcondition script attributes (`_failureIf`/`_successIf`/`_skipIf`/`_while`/`_onlyIf`/`_onStart`/`_onHalted`/`_onFailure`/`_onSuccess`/`_post`): default loading returns `LoaderError` (backward compatible); after calling `XmlLoader::with_script_conditions()`, known condition attributes are accepted and stored in node `ports` in canonical order (compiled with `Factory::set_condition_compiler`), unknown `_` attributes still error; see [Pre/postconditions](conditions.md) for details. The known metadata attributes `_description` / `_fullpath` / `_uid` are always accepted but ignored (not retained).
- Built-in remote loader (can be plugged in by implementing `IncludeResolver`) is not implemented; built-in structural validation and XSD/Schematron generation are provided (`verify_xml` / `write_tree_xsd` / `write_tree_schematron`), and an `XmlValidator` (`validate(&self, xml: &str) -> Result<(), LoaderError>`) can be injected via `XmlLoader::with_validator`, called before parsing the root document and each included document; returning an error aborts loading (applies to `load` / `load_file` / `load_models` / `load_models_file`).
- `TreeNodesModel` applies `SubTree` model default-port remapping; validation for missing required ports (no `default`) is off by default (under the shared blackboard, unremapped ports point directly to a key of the same name) and can be explicitly enabled with `XmlLoader::with_strict_subtree_ports()`.
- The configuration loader (`playact2-config`) likewise carries `TreeDefinition.models` and `model_metadata` via the optional `models` field (`metadata` mapping on model entries; see `config-loaders.md` for field names and enum casing); duplicate metadata keys cannot be expressed in a configuration map (writing reports an error).
- Port value type checking is delegated to `Factory::instantiate_tree`: port names/required flags/text converters are validated against the registered node manifest (custom types must implement `PortValue`, otherwise only `{key}` pointers can be used).

## 5. Differences from Upstream

| Item | BehaviorTree.CPP 4.11.2 | playact2 XML loader |
|---|---|---|
| Subtree blackboard | Each subtree has an independent blackboard + port remapping/`_autoremap` | Single shared blackboard; remapping expands to port pointer replacement at load time; `_autoremap` is treated as identity |
| Root/global `@` keys | `@key` resolves to the root blackboard | Single shared blackboard is the root, so `{@key}` pointers, `@key` scripts and `Blackboard` API keys (`Key::new("@key")`, `unset`, `copy_entry`, subscriptions) resolve to `key` |
| `_autoremap` + model defaults | Unremapped modelled input port with a literal default gets the default when the parent has no same-named entry at creation time | `_autoremap="true"` keeps identity mapping and skips model default ports entirely (deterministic at load time) |
| Subtree nesting depth | Each `SubTree` counts as two nesting levels toward the 256 limit | Expansion/runtime `SubTreeRef` also increment depth by two per `SubTree`; XML node depth and subtree chain depth are bounded separately at 256 each |
| Node instance name | Auto-generated when not explicitly named | Taken from the `name` attribute; when omitted, left to `Factory` to use the registration name (subtree defaults to the tree ID) |
| Pre/postconditions | String script attributes | Rejected by default; opt-in loading stores them as reserved attributes and compiles them into Guard/Hook via `ScriptConditionCompiler` |
| Verification / XSD | `VerifyXML` reports `Error at line N`; XSD allows `include/@ros_pkg`, requires `BehaviorTree/@ID` and one root node | `verify_xml` reports line numbers and additionally checks port existence/name rules; XSD matches `ros_pkg` and `BehaviorTree` shape while keeping `SubTree` in `treeNodesModelNodeGroup` (needed for modelled subtrees) |
| Root format/version attributes | Upstream `BTCPP` attribute prefix | `PLAYACT_` prefix (`PLAYACT_format`, `PLAYACT_version`) |
| XML writer layout | Always writes `name`, `<TreeNodesModel>` (even empty) and `<BehaviorTree _fullpath>`; version attribute is library major.minor | Writes `name` only when set, omits an empty `<TreeNodesModel>`, omits `<BehaviorTree _fullpath>`; `write_tree_xml` writes the playact2 crate version as `PLAYACT_version` |
| Validation timing | Runtime getInput/XML validation | Load-time structural errors + instantiation-time manifest port validation |

## 6. Test Coverage

`crates/playact2-xml/tests/xml_loader.rs` (9 tests):
- Basic document parsing, instance name and port extraction, single-tree default main;
- XML → `Factory::instantiate_tree` end-to-end execution (including macro node `MoveTo` and blackboard input/output);
- Subtree expansion remapping (pointer replacement, literals, nested composition) and `SubTree` boundary preservation, end-to-end execution;
- include relative path resolution, `with_base_dir`, self-include cycles;
- undefined/recursive subtree errors;
- various invalid documents (XML syntax, format version, unknown root element, missing ID, empty tree, multiple trees missing main, unknown main, reserved `_` attributes, multiple root nodes);
- include error when no base directory is available.

`crates/playact2-xml/tests/xml_writer.rs` (7 tests):
- simple tree round-trip equality; subtree extraction/round-trip equality; nested subtree round-trip equality;
- identical subtree deduplication, same ID with different content auto-renaming (including end-to-end execution verifying semantics);
- attribute escaping round-trip; errors on invalid `SubTree` wrappers/unexpanded references/invalid names;
- writing a file then reading it back via `load_file`.

`crates/playact2-xml/tests/xml_models.rs` (4 tests):
- five model categories, three port directions, attribute/text descriptions, and `MetadataFields` ignored during parsing;
- errors for invalid models/ports/duplicate IDs/duplicate ports/conflicting descriptions/unknown elements/multiple `TreeNodesModel`;
- model writing and round-trip equality (including description text and attribute escaping, and constructing models from scratch);
- subtree models remain unchanged after subtree extraction round-trip.

`crates/playact2-xml/tests/xml_subtree_defaults.rs` (3 tests):
- model default ports fill missing remappings, explicit remappings take precedence, `default=""` and `inout_port` default values;
- `_autoremap="true"` skips defaults and keeps identity mapping, `_autoremap="false"` applies defaults and the wrapper node does not leak `_autoremap`;
- empty `default=""` is preserved through model parsing and writing round-trips.

`crates/playact2-xml/tests/xml_nodes_model.rs` (3 tests):
- `Factory::node_models()` generates models from custom/built-in node manifests (sorting, four-kind mapping, type/default/description);
- `write_nodes_model_xml` and `XmlWriter::write_node_models` escape output correctly and round-trip equally through `XmlLoader::load_models`;
- `load_models` supports full tree documents and rejects invalid roots/formats/multiple `TreeNodesModel`/unknown elements.

`crates/playact2-xml/tests/xml_models_file.rs` (1 test): `load_models_file` reads a model document and resolves relative includes; missing files return `LoaderError`.

`crates/playact2-xml/tests/xml_strict_model.rs` (3 tests):
- default lenient loading does not require model port remapping;
- strict mode reports errors for missing required input/output/inout ports (including subtree ID and port name);
- strict mode accepts explicit remapping, non-empty/empty default values, and `_autoremap="true"`.

`crates/playact2-xml/tests/xml_reserved_attrs.rs` (2 tests):
- `_description`/`_fullpath`/`_uid` are accepted on nodes and subtrees/BehaviorTree and do not enter ports (including instantiation and execution);
- condition attributes still error by default; when enabled, only condition attributes are retained and `_description` is ignored.

`crates/playact2-xml/tests/xml_model_metadata.rs` (3 tests):
- `MetadataFields` is parsed into flat fields attributed to models, with original `models` values preserved;
- `MetadataFields` writing round-trip, value escaping, and invalid field name errors;
- errors for unknown `MetadataFields` child elements and `Metadata` with child elements.

`crates/playact2-xml/tests/xml_include_resolver.rs` (3 tests):
- custom `IncludeResolver` resolves nested includes (passing `base_dir`) and skips cyclic includes by `canonical_id`;
- resolver errors propagate unchanged;
- `load_models` likewise merges models from included documents through a custom resolver.

`crates/playact2-xml/tests/xml_namespaces.rs` (2 tests):
- default-namespace documents load, parse models, and instantiate/run;
- prefixed elements/attributes (`PLAYACT_format`/`ID`/`name`/model and port attributes) load, and namespace declarations do not enter ports.

`crates/playact2-xml/tests/xml_validator.rs` (2 tests):
- a custom `XmlValidator` is called once each for the root document and every included document (before parsing);
- when an included document fails validation, loading aborts with the error, and `load_models` also goes through validation.

`crates/playact2-xml/tests/xml_document.rs` (2 tests):
- `load_document` returns the main tree and remaining `BehaviorTree` definitions (with subtrees expanded, models/metadata attached, registrable via `register_subtrees`);
- `load_document_file` resolves relative `<include>`s and includes subtree definitions from included files.

`crates/playact2-xml/tests/xml_writer_namespaces.rs` (2 tests):
- `XmlWriter::with_default_namespace` writes `xmlns` and can be read back by `XmlLoader`;
- `write_node_models` also writes the default namespace declaration.
