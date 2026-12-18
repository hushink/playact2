# Extended Control Nodes

English | [简体中文](extra-control-nodes.zh-CN.md)

Supplements three commonly used BehaviorTree.CPP v4 control node families; all implement `NodeManifest` / `FromPortValues` and are added to
`Factory::register_builtins` (can be instantiated directly from XML):

| Node | Registered name | Ports | Description |
|---|---|---|---|
| `ParallelAll` | `ParallelAll` | `max_failures: i32` (default `1`) | Waits for all children to complete before deciding success/failure |
| `Switch2`..`Switch6` | `Switch2`..`Switch6` | `variable: String`, `case_1`..`case_N: String` (all optional) | Selects one of `N` case children by variable value; the last child is default |
| `SequenceWithMemory` | `SequenceWithMemory` (alias `SequenceStar`) | none | Sequence node that preserves the current child index after failure |

## ParallelAll

- Each tick advances only children that are not yet complete; `Success`/`Failure` are recorded in the completed set, and `Failure` additionally increments the failure count.
- When all children return `Skipped` in this round, returns `Skipped`.
- When `skipped children this round + completed count >= child count`: clears internal state, `reset_children`, returns `Failure` if the failure count reaches the threshold, otherwise `Success`.
- `max_failures` supports Python-style negative indexing: a negative value `k` is equivalent to the threshold `max(children + k + 1, 0)` (`-1` means failure only when all children fail).
- If the child count is less than the threshold, tick returns `NodeError` (consistent with upstream's "Can never fail" semantics).
- `halt` clears state and resets all children.
- Combinator: `parallel_all(max_failures)`.

## Switch2 .. Switch6

- Child count must be `N + 1` (`N` cases + 1 default), validated at build time by `validate_children`.
- All ports are optional `Input<String>` (with text converter, `required = false`):
  - `variable`: the variable compared against each case; supports a `{blackboard_key}` pointer or a literal default value. If missing/unset, goes to the default child.
  - `case_1` .. `case_N`: match value of each branch (also supports pointer or literal).
  - Type-safety tradeoff: only string values are accepted (the `Blackboard` should store `String`); unlike upstream `Any`, arbitrary blackboard entries are not silently converted to strings.
- String comparison rules match upstream `CheckStringEquality`: exact equality first; next, enum names are resolved through the factory's `EnumTable` (`Factory::set_enum_table`, or automatically when `playact2-script` enums are passed through `ScriptFactoryExt`) and parsed as integers, then integers compared (`"01" == "1"`); next enum/float values are parsed as floats and compared with `|a - b| <= f32::EPSILON` (`"5" == "5.0"`); values with trailing/whitespace characters such as `"5abc"` and `"5 "` do not match numeric cases. `SwitchN::with_enums(Arc<dyn EnumTable>)` binds a table directly in Rust.
- Each tick re-reads the variable and re-selects the branch; if the previously running child differs from the branch matched this time, `halt_child` the old branch first.
- If the matched branch returns `Running`, records the running branch; after it completes (including `Skipped`), resets all children and returns that result.
- `halt` clears the running branch and resets all children.

## SequenceWithMemory

- Ticks children in order like `Sequence`, but on `Failure` does not reset `current_child_idx`: the next tick continues directly from the failed child (or a later index).
- On failure, halts children from the current index to the end; completed indices are not reset.
- After all children return `Success`, resets all children and the index and returns `Success`; all `Skipped` returns `Skipped`.
- `halt` only resets children and the internal active flag, preserving `current_child_idx` (consistent with upstream); the next tick still continues from the remembered position.
- Combinator: `sequence_with_memory()`.

## ManualSelector

Headless implementation corresponding to upstream `controls/manual_node.h` (the library does not depend on a ncurses TUI); added to `Factory::register_builtins`, instantiable from XML/config.

| Port | Direction | Type | Default | Description |
|---|---|---|---|---|
| `repeat_last_selection` | Input | `bool` | `false` | When true and a previous selection exists, reuses the last selection without re-reading `selection`; supports `{key}` pointer |
| `selection` | Input | `String` | optional (error if missing) | Child index (non-negative integer), or `SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED`; also supports a `{key}` pointer to read a `String` or integer from the blackboard (parsed as non-negative index) |

- Each tick, when `Child(index)` is selected, ticks the corresponding child and returns its result; if the previous child is still running when another child is selected, halts the previously running child first.
- Selecting a `Status` returns that status directly (halting any previously running child first).
- With `repeat_last_selection=true`, reuses the last selection (read and recorded on the first tick); `halt` aborts the running child but preserves the last selection.
- Missing `selection`, invalid text, negative/out-of-range index, missing blackboard key, or unsupported type returns `NodeError`.
- 0 children are allowed (only `Status` selection can return a status); Rust builders: `manual_selector(repeat_last_selection, selection)` or `ManualSelector::new(..).with_selection(..)` / `.with_selection_key(..)`.

## AsyncSequence / AsyncFallback

- Correspond to upstream `SequenceNode`/`FallbackNode` registered with `make_async`; added to `register_builtins`, sharing `Sequence`/`Fallback`'s manifest ports (none) and node type.
- Per-tick yielding semantics match upstream:
  - `AsyncSequence`: if a child starts this tick from an idle state and returns `Success` in one go, and there are further children, returns `Running` first (the next tick continues with subsequent children);
  - `AsyncFallback`: if a child starts this tick from an idle state and returns `Failure` in one go, and there are further children, returns `Running` first;
  - if a child was already `Running` and only completes this tick (`Success`/`Failure`), no extra yield occurs and subsequent children continue in the same tick;
  - when yielding, the node emits the tree wake-up signal (`NodeContext::emit_wake_up_signal`, waking a host blocked in `Tree::sleep`);
  - `Skipped` does not trigger a yield; `halt` resets yield state and children.
- Rust builders: `Sequence::new().with_async(true)` / `Fallback::new().with_async(true)`.

## Differences from Upstream

- `SwitchN` ports are strongly typed `String`; enum names resolve through `EnumTable` (`ScriptEnums` implements it) rather than upstream's untyped `Any` ports.
- `ParallelAll` internal state is consistent with upstream synchronous tick behavior; no async threads involved.
- No new `NodeKind` variants; all three are `NodeKind::Control`.

## Tests

`crates/playact2/tests/builtin_extra_controls.rs` covers: registration and manifest ports, `ParallelAll` threshold / negative index / unreachable threshold / skip, `Switch2` match / default / numeric string equality / enum table comparison / switching branches while running / halt on switch / child count validation, `Switch3` and construction of `Switch4`..`Switch6`, `SequenceWithMemory` failure resume / skip / memory across halt.
`crates/playact2/tests/builtin_async_aliases.rs` (3): `AsyncSequence`/`AsyncFallback` registration and manifest, `AsyncSequence` yielding per child, `AsyncFallback` yielding after the first failing child, no extra yield when an already-running child completes.
`crates/playact2/tests/builtin_manual_selector.rs` (4): `ManualSelector` registration and manifest ports, literal child selection, `{key}` pointer selection and `repeat_last_selection`, status selection / missing selection / out-of-range index errors.
`crates/playact2/tests/builtin_builder_helpers.rs` (4): `manual_selector`, `async_sequence`/`async_fallback` (including wake-up signal emission), `switch2`/`switch3` builder helper functions.
`crates/playact2/tests/builtin_sequence_star_alias.rs` covers: `SequenceStar` registered as a compatibility alias for `SequenceWithMemory` (manifest and basic instantiation execution).
