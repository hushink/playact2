# playact2-lint

English | [简体中文](README.zh-CN.md)

XML linter for `playact2` behavior trees. `playact2-xml` handles hard loading and `verify_xml` validation; `playact2-lint` adds semantic, structural, and style diagnostics with rule ids, severities, source positions, hints, and an optional CLI.

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [XML Crate](https://github.com/hushink/playact2/blob/main/crates/playact2-xml/README.md)

## CLI

```bash
playact2-lint tree.xml
playact2-lint --deny-warnings --disable unnamed-composite tree.xml
playact2-lint --format json tree.xml
playact2-lint --list-rules
```

Options:

- `--format <text|json>` — output format (default `text`); JSON shape: `{"files":[{"path":"...","diagnostics":[...]}]}`
- `--disable <RULE>[,<RULE>...]` — disable rules (repeatable)
- `--deny-warnings` — exit with code 1 when warnings are present
- `--list-rules` — print the rule registry
- `-h`, `--help` — print usage

Exit codes: `0` clean (errors absent; warnings only allowed without `--deny-warnings`), `1` lint errors (or warnings with `--deny-warnings`), `2` usage or I/O error.

## Library

```rust
use playact2_lint::{lint_xml, Linter};

let report = lint_xml(r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <AlwaysFailure name="stop"/>
      <AlwaysSuccess name="unreachable"/>
    </Sequence>
  </BehaviorTree>
</root>"#);
assert!(report.warnings().any(|d| d.rule == "unreachable-sibling"));
println!("{}", report.render(Some("tree.xml")));

let linter = Linter::new().with_disabled_rule("unnamed-composite");
let report = linter.lint_xml("<root PLAYACT_format=\"1\"/>");
```

`Linter::new()` registers built-in nodes; use `Linter::with_factory(factory)` to resolve custom node kinds and `Linter::with_config(LintConfig::new().disable(...))` for configuration. `Linter::lint_file(path) -> io::Result<LintReport>` reads a file.

## Rules

| Rule | Severity | Meaning |
|---|---|---|
| `xml-parse-error` | Error | XML is not well-formed or exceeds parser limits |
| `root-format` | Error | root must be `<root PLAYACT_format="1">` |
| `invalid-node` | Error | invalid node syntax (explicit node tag missing ID / SubTree missing ID) |
| `invalid-child-count` | Error | child count violates the node kind or built-in rules (Sequence, Decorator, IfThenElse, SwitchN, TryCatch, Finally, custom models, BehaviorTree root count) |
| `duplicate-tree-id` | Error | duplicate `<BehaviorTree ID>` |
| `duplicate-model-id` | Error | duplicate `<TreeNodesModel>` node ID |
| `impossible-threshold` | Error | `Parallel`/`ParallelAll` threshold can never be satisfied by the child count (negative thresholds use the same resolution as runtime) |
| `undefined-main-tree` | Error | `main_tree_to_execute` names a missing tree (skipped when `<include>` is present) |
| `duplicate-sibling-name` | Warning | siblings share the same instance name (or default node tag), making full paths ambiguous |
| `unreachable-sibling` | Warning | sibling after a constant child that always fails (`Sequence` family) or always succeeds (`Fallback` family); constants include `AlwaysSuccess`/`AlwaysFailure`, `Inverter`, `ForceSuccess`, `ForceFailure` |
| `undefined-subtree` | Warning | `<SubTree ID>` has no matching `<BehaviorTree>` in the document (skipped when `<include>` is present) |
| `deprecated-node` | Warning | deprecated node usage (`ConsumeQueue`) |
| `duplicate-switch-case` | Warning | `SwitchN` has duplicate case values |
| `unnamed-composite` | Info | control/decorator node has no explicit `name` attribute |
| `redundant-single-child-composite` | Info | one-child `Sequence`/`Fallback`/reactive/async composite can be replaced by its child |
| `double-inverter` | Info | nested `Inverter` nodes cancel out |
| `unused-tree` | Info | `BehaviorTree` is neither `main_tree_to_execute` nor referenced by any `<SubTree>` (requires `main_tree_to_execute`) |

Notes:

- Node kinds come from the built-in factory plus `<TreeNodesModel>` declarations; unknown custom nodes are skipped by kind-specific rules rather than reported as unknown.
- `<include>` files are not resolved by the linter; tree/subtree cross-file checks are skipped when `<include>` is present.
- `<SubTree>` port remapping, scripts, and pre/post-condition attributes are not evaluated; use `playact2-xml` loaders/`verify_xml` for full loading semantics.

## Related Documentation and License

See Section 9 of the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) and the [XML design document](https://github.com/hushink/playact2/blob/main/docs/design/xml-loader.md).

Licensed under Apache-2.0; see [LICENSE](LICENSE) and [NOTICE](NOTICE).
