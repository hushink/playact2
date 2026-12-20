# Cross-Validation Against Official BehaviorTree.CPP v4.11.2 Examples

English | [简体中文](upstream-examples-cross-validation.zh-CN.md)

Against upstream tag [`4.11.2`](https://github.com/BehaviorTree/BehaviorTree.CPP/tree/4a4d1ca18c2fba690e950ec2ef0a883c49162346/examples)
`examples/t*.cpp`, `crates/playact2-xml/tests/upstream_examples.rs` reproduces the XML, node behavior, and expected output of
11 representative usage cases; all tests can be re-run offline:

```bash
cargo test -p playact2-xml --test upstream_examples
```

## 1. Summary of Case Results

| Upstream example | playact2 test | Result | XML/semantic adaptation |
|---|---|---|---|
| `t01_build_your_first_tree.cpp` | `upstream_t01_build_your_first_tree` | ✅ Pass | XML structure unchanged (root uses `PLAYACT_format`); custom actions/conditions registered as closures; verifies complete execution order and logs |
| `t02_basic_ports.cpp` | `upstream_t02_basic_ports` | ✅ Pass | XML structure unchanged (root uses `PLAYACT_format`); `SaySomething`/`SaySomething2`/`ThinkWhatToSay` output port writes and `{the_answer}` pointer |
| `t03_generic_ports.cpp` | `upstream_t03_generic_ports` | ✅ Pass (adapted) | Custom `Position2D` output/input pointer and Script writes; string-to-custom-type conversion is handled by the `PrintTarget` adapter; Scripts use Rhai syntax (`let`) |
| `t04_reactive_sequence.cpp` | `upstream_t04_reactive_sequence` | ✅ Pass | XML structure unchanged (root uses `PLAYACT_format`); verifies `Sequence` executes `BatteryOK` only once, `ReactiveSequence` executes it every tick, and log order matches |
| `t06_subtree_port_remapping.cpp` | `upstream_t06_subtree_port_remapping` | ✅ Pass (adapted) | SubTree port `target`/`result` remapping passes; direct writes to subtree keys from Script are replaced with a `SetResult` node with an Output port; scripts use Rhai syntax (`let`) |
| `t07_load_multiple_xml.cpp` | `upstream_t07_load_multiple_xml` | ✅ Pass (opt-in) | Three XML files structure unchanged (root uses `PLAYACT_format`); `XmlLoader::with_runtime_subtrees()` + `Factory::register_tree_definition` implement per-file registration and instantiation by ID |
| `t09_scripting.cpp` | `upstream_t09_scripting` | ✅ Pass (opt-in + XML escaping) | `XmlLoader::with_anonymous_trees()` supports `<BehaviorTree>` without ID; `&&` is escaped as `&amp;&amp;` per XML rules; Script/Precondition expressions rewritten to Rhai syntax (`let`, double-quoted strings); enums/Precondition/output match upstream's 4 lines |
| `t10_observer.cpp` | `upstream_t10_observer` | ✅ Pass (opt-in) | `with_main_tree("MainTree")`; `StatisticsObserver` statistics path/UID queries and `apply_visitor` match expectations (queried by playact2 full paths) |
| `t15_nodes_mocking.cpp` | `upstream_t15_nodes_mocking` | ✅ Pass (adapted) | `with_main_tree("MainTree")`; JSON substitution rules, `TestNode` async delay/post-script, deterministic advancement with ManualClock; path wildcard and Rhai syntax adaptations described below |
| `t16_global_blackboard.cpp` | `upstream_t16_global_blackboard` | ✅ Pass (Rhai syntax) | `@key` root/global prefix resolved to the plain key on the shared blackboard (`{@value}` port pointers and `@value` script identifiers); Script uses Rhai `let` |
| `t17_blackboard_backup.cpp` | `upstream_t17_blackboard_backup` | ✅ Pass (opt-in) | `with_main_tree("MainTree")`; `blackboard_backup`/`restore_blackboard` logs are identical across two ticks; `playact2-config` additionally provides upstream-format `export_blackboard_json_compat` / `import_blackboard_json_compat` / `export_tree_json_compat` / `import_tree_json_compat` |

## 2. XML Compatibility Options Added During Cross-Validation

To align with upstream usage without breaking existing strict default semantics, `XmlLoader` adds three opt-in switches:

- `with_anonymous_trees()`: when `<BehaviorTree>` omits `ID`, names it automatically per upstream rules as `BehaviorTree_0`, `BehaviorTree_1`, …;
- `with_main_tree(id)`: specifies a default main tree when the XML does not declare `main_tree_to_execute`, making it easier for `load_document` to load examples with multiple trees but no main-tree attribute;
- `with_runtime_subtrees()`: when a `<SubTree>` reference is not defined in the current document, keeps it as `NodeDefKind::SubTreeRef`, to be resolved at instantiation time with `Factory::register_tree_definition` + `instantiate_tree`, corresponding to upstream's per-file registration of multiple trees.

Default behavior is unchanged: missing ID, multiple trees with no main tree, and undefined subtrees still report errors individually (constrained by existing tests).

## 3. Differences Found and Known Boundaries

The following differences are explicitly adapted in the cross-validation tests; if byte-for-byte compatibility with upstream behavior is required, they can be handled later as independent design decisions:

1. **Script dialect**: upstream uses the BehaviorTree.CPP script dialect where `=` creates new variables; playact2-script is implemented on Rhai, which uses `let` for new variables, double-quoted strings, and `if` expressions. Cross-validation rewrites the upstream script snippets to Rhai syntax; the `@key` root-blackboard prefix is supported (`@key` resolves to `key` on the shared blackboard), while other dialect differences (`:=`, `..`, single-quoted strings, `?:`) remain Rhai-specific.
2. **Subtree blackboard model and direct Script keys**: Upstream gives each subtree an independent blackboard plus port mapping that overrides bare-key writes from Script inside the subtree; playact2 uses a single shared blackboard and expands `<SubTree>` at XML load time, replacing `{port}` pointers in port values. In `t06`, the Script inside the subtree that wrote `result` is changed to a `SetResult` node with an `Output<String>` port to verify the port remapping chain; subtree script bare-key rewriting is now supported (bare keys in condition attributes and `Script`/`ScriptCondition`/`Precondition` are rewritten according to `{port}` pointer remapping; literal remappings are not rewritten, and the shared blackboard architecture is unchanged).
3. **Generic port string conversion**: Upstream `getInput<CustomType>` can convert a blackboard string via `convertFromString<CustomType>` when a node reads it; playact2 `Input<T>` converts string blackboard entries (built-in numeric/`bool` types automatically; custom types via `PortValue::from_port_str`/`from_port_json` or `Input::with_parser`). The upstream `json:` literal prefix is supported: `parse_port_text`/port parsing routes `json:` payloads to `PortValue::from_port_json` (default falls back to `from_port_str`). `t03` still uses a `PrintTarget` adapter while also verifying the strongly typed chain `Output<Position2D>` → `{GoalPosition}` → `Input` pointer. Upstream polymorphic ports (`registerPolymorphicCast`, `t19`), generic `AnyTypeAllowed` ports, and locked port content (`getLockedPortContent`, `t13`) have no Rust equivalent and are explicitly not covered.
4. **Full-path naming**: playact2's `fullPath()` includes all ancestor nodes (including anonymous control node registration names), e.g. `Sequence/mysub/Sequence/action_subA`; upstream `t15` example rules such as `mysub/action_*` and `t10`'s `getStatistics("last_action")` rely on shorter path representations. In cross-validation, `t10` obtains the full path by node name from the tree snapshot and then queries `get_statistics_by_path`, `t15` uses the equivalent wildcard `*mysub*/action_*`, and validation of `with_main_tree` and related options is preserved.
5. **XML strictness**: The upstream `t09` source contains `if="A>-B && color != BLUE"` with an unescaped `&`; playact2 uses the strict `roxmltree` parser, so the cross-validation XML writes `&amp;&amp;` per the specification.
6. **Upstream APIs not covered by this cross-validation**: `t12`'s `AnyTypeAllowed`/`JsonExporter` custom-type registry (`json:` prefixes are supported through `PortValue::from_port_json`, but custom types need a Rust impl), `t13` locked port content, `t19` polymorphic ports, dynamic plugin loading, Groot2/ZeroMQ examples (replaced by the project's own WebSocket protocol per the established architecture), and custom `LoopPose` template registration (`t18`; core Loop/Queue is already covered by existing tests). `ExportTreeToJSON`/`ImportTreeFromJSON` and `ExportBlackboardToJSON`/`ImportBlackboardFromJSON` are covered by `playact2-config`'s upstream-format helpers (`*_json_compat`, plain JSON values; existing typed blackboard entries coerce numbers/arrays back to their type); `BlackboardJsonCodec` remains available for the typed-envelope format with custom converters. Tree JSON has a single root entry because playact2 uses one shared blackboard rather than upstream's per-subtree blackboards. XML verification/XSD parity now also includes error line numbers, `include/@ros_pkg`, upstream `BehaviorTree` XSD shape, and SubTree chains counting two nesting levels (matching 4.11.2).
7. **Root attributes**: playact2 XML uses the `PLAYACT_` prefix for the root format/version attributes (`PLAYACT_format`, `PLAYACT_version`) instead of upstream's prefix; cross-validation XML differs only in that attribute name.

## 4. Conclusion

- The tree structure and core behavior semantics of 11 official upstream examples (sequential/reactive composition, blackboard pointers, root/global `@` keys, SubTree port remapping, multi-file registration, script enums/Precondition, TreeObserver statistics, TestNode substitution, blackboard backup/restore) all pass cross-validation.
- The parts needing adaptation are concentrated in: XML parsing strictness, the Rhai script dialect, the shared blackboard model, strongly typed port conversion, and full-path conventions; all of these are explicitly marked in test comments and this report.
