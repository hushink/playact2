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

## Usage Examples

All examples assume `use playact2::*;` and a built-in factory:

```rust
let mut factory = Factory::new();
factory.register_builtins()?;
```

### Switch2 .. Switch6

Children are always ordered `case_1`, `case_2`, ..., `case_N`, `default`; the node requires exactly `N + 1` children.
The `switch2()`..`switch6()` builders use the default blackboard keys `variable`, `case_1`..`case_N` (all `String`):

```rust
let mut bb = Blackboard::new();
bb.set(&Key::<String>::new("variable"), "auto".to_string())?;
bb.set(&Key::<String>::new("case_1"), "manual".to_string())?;
bb.set(&Key::<String>::new("case_2"), "auto".to_string())?;

let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(
        switch2()
            .named("mode_switch")
            .child(always_failure().named("manual"))
            .child(always_success().named("auto"))
            .child(always_failure().named("default")),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

For custom ports, use `NodeDef`/`Factory` or XML. `variable` and `case_N` accept literals or `{blackboard_key}` pointers:

```rust
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Switch3")
        .with_port("variable", "{mode}")
        .with_port("case_1", "alpha")
        .with_port("case_2", "beta")
        .with_port("case_3", "gamma")
        .with_child(NodeDef::new("AlwaysFailure")) // case_1
        .with_child(NodeDef::new("AlwaysSuccess")) // case_2
        .with_child(NodeDef::new("AlwaysFailure")) // case_3
        .with_child(NodeDef::new("AlwaysFailure")), // default
);
let mut bb = Blackboard::new();
bb.set(&Key::<String>::new("mode"), "beta".to_string())?;
let mut tree = factory.instantiate_tree_with(&def, |b| b.with_blackboard(bb))?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

Enum names resolve through the factory enum table. With `playact2-script`, `ScriptEnums` implements `EnumTable`:

```rust
use std::sync::Arc;
use playact2_script::ScriptEnums;

let enums = Arc::new(
    ScriptEnums::new()
        .with_enum("RED", 1)
        .with_enum("BLUE", 2),
);
factory.set_enum_table(Arc::clone(&enums));
// `playact2_script::ScriptFactoryExt::register_script_nodes(Some(enums))` also sets this table automatically.

let def = TreeDefinition::new(
    "Main",
    NodeDef::new("Switch2")
        .with_port("variable", "BLUE") // enum name -> 2
        .with_port("case_1", "RED")
        .with_port("case_2", "2") // numeric string -> 2
        .with_child(NodeDef::new("AlwaysFailure"))
        .with_child(NodeDef::new("AlwaysSuccess"))
        .with_child(NodeDef::new("AlwaysFailure")),
);
let mut tree = factory.instantiate_tree(&def)?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

Equivalent XML loaded through `playact2_xml::XmlLoader`:

```xml
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Switch2 variable="BLUE" case_1="RED" case_2="2">
      <AlwaysFailure/>
      <AlwaysSuccess/>
      <AlwaysFailure/>
    </Switch2>
  </BehaviorTree>
</root>
```

```rust
let def = playact2_xml::XmlLoader::new().load(xml)?;
let mut tree = factory.instantiate_tree(&def)?;
```

All `Switch2`..`Switch6` types also support direct construction with a per-node enum table:

```rust
let enums: Arc<dyn EnumTable> = Arc::new(
    ScriptEnums::new()
        .with_enum("RED", 1)
        .with_enum("BLUE", 2),
);
let switch = Switch2::from_port_values(&[
    PortValueDef { port: "variable".into(), value: "{mode}".into() },
    PortValueDef { port: "case_1".into(), value: "RED".into() },
    PortValueDef { port: "case_2".into(), value: "2".into() },
])?
.with_enums(Arc::clone(&enums));

let mut bb = Blackboard::new();
bb.set(&Key::<String>::new("mode"), "BLUE".to_string())?;
let mut tree = TreeBuilder::new()
    .with_blackboard(bb)
    .build(
        node(switch)
            .named("mode_switch")
            .child(always_failure())
            .child(always_success())
            .child(always_failure()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

Without `playact2-script`, implement `EnumTable` directly:

```rust
struct MyEnums;
impl EnumTable for MyEnums {
    fn lookup(&self, name: &str) -> Option<i64> {
        match name {
            "RED" => Some(1),
            "BLUE" => Some(2),
            _ => None,
        }
    }
}
factory.set_enum_table(Arc::new(MyEnums));
```

### ParallelAll

```rust
// With 3 children, max_failures = -1 is equivalent to 3: fail only when all children fail.
let mut tree = TreeBuilder::new()
    .build(
        parallel_all(-1)
            .named("load_all")
            .child(always_success())
            .child(always_failure())
            .child(always_success()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);
```

```rust
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("ParallelAll")
        .with_port("max_failures", "1") // literals or {key} pointers are supported
        .with_child(NodeDef::new("AlwaysSuccess"))
        .with_child(NodeDef::new("AlwaysFailure")),
);
let mut tree = factory.instantiate_tree(&def)?;
assert_eq!(tree.tick_once()?, NodeState::Failure);
```

```xml
<ParallelAll max_failures="1">
  <AlwaysSuccess/>
  <AlwaysFailure/>
</ParallelAll>
```

### SequenceWithMemory

```rust
let mut tree = TreeBuilder::new()
    .build(
        sequence_with_memory()
            .named("retryable_pipeline")
            .child(always_success())
            .child(always_failure()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Failure);
// The next tick resumes from the second (failed) child instead of re-running the first.
```

`node(SequenceWithMemory::new())` is equivalent; in `NodeDef`/XML use `SequenceWithMemory` or the upstream-compatible alias `SequenceStar`:

```xml
<SequenceWithMemory>
  <AlwaysSuccess/>
  <AlwaysFailure/>
</SequenceWithMemory>
```

### ManualSelector

```rust
// Literal selection: 0-based child index or SUCCESS/FAILURE/RUNNING/SKIPPED.
let mut tree = TreeBuilder::new()
    .build(
        manual_selector(false, "1")
            .named("pick")
            .child(always_failure())
            .child(always_success()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// `{key}` blackboard pointer and repeat_last_selection.
let mut bb = Blackboard::new();
bb.set(&Key::<i64>::new("choice"), 1)?;
let def = TreeDefinition::new(
    "Main",
    NodeDef::new("ManualSelector")
        .with_port("selection", "{choice}")
        .with_port("repeat_last_selection", "true")
        .with_child(NodeDef::new("AlwaysFailure"))
        .with_child(NodeDef::new("AlwaysSuccess")),
);
let mut tree = factory.instantiate_tree_with(&def, |b| b.with_blackboard(bb))?;
assert_eq!(tree.tick_once()?, NodeState::Success);

// Direct Rust construction: bind the blackboard key with with_selection_key.
let pick = ManualSelector::new(false).with_selection_key("choice");
```

```xml
<ManualSelector selection="{choice}" repeat_last_selection="false">
  <AlwaysFailure/>
  <AlwaysSuccess/>
</ManualSelector>
```

### AsyncSequence / AsyncFallback

```rust
use std::time::Duration;

let mut tree = TreeBuilder::new()
    .build(
        async_sequence()
            .named("cooperative")
            .child(always_success())
            .child(always_success()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Running); // yields before the second child
assert!(tree.sleep(Duration::ZERO)); // the yield emitted a wake-up signal; sleep returns immediately
assert_eq!(tree.tick_once()?, NodeState::Success);

let mut tree = TreeBuilder::new()
    .build(
        async_fallback()
            .named("cooperative_fallback")
            .child(always_failure())
            .child(always_success()),
    )?;
assert_eq!(tree.tick_once()?, NodeState::Running);
assert_eq!(tree.tick_once()?, NodeState::Success);
```

`node(Sequence::new().with_async(true))` / `node(Fallback::new().with_async(true))` are equivalent; XML uses `AsyncSequence` / `AsyncFallback`:

```xml
<AsyncSequence>
  <AlwaysSuccess/>
  <AlwaysSuccess/>
</AsyncSequence>
```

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
