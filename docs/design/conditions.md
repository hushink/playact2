# Pre- and Postconditions (Script Attributes + Guard/Hook Compilation)

English | [简体中文](conditions.zh-CN.md)

Building on the core `Guard`/`Hook` abstractions, this adds the XML pre/postcondition semantics of upstream BehaviorTree.CPP v4: `_failureIf`, `_successIf`, `_skipIf`, `_while`, `_onlyIf`, `_onStart`, and `_onSuccess`, `_onFailure`, `_onHalted`, `_post`. The core keeps zero script dependencies; actual script evaluation is injected by `playact2-script::ScriptConditionCompiler`.

## Core Abstraction Enhancements (`playact2`)

- **`GuardOutcome::Success`**: new short-circuit result; when a guard returns `Success`, the node is not ticked and completes directly with `Success`.
- **`GuardScope`** and `Guard::scope()` (default `GuardScope::Always`):
  - `Always`: evaluated on every tick (including while the node is `Running`); corresponds to `_while`.
  - `ActivationOnly`: evaluated only when the node is not `Running` (once per activation); corresponds to `_failureIf`/`_successIf`/`_skipIf`/`_onlyIf`/`_onStart`.
- **`ConditionCompiler`** trait (`Send + Sync`):
  ```rust
  pub trait ConditionCompiler: Send + Sync {
      fn compile_precondition(&self, kind: PreconditionKind, script: &str) -> Result<Box<dyn Guard>, Error>;
      fn compile_postcondition(&self, kind: PostconditionKind, script: &str) -> Result<Box<dyn Hook>, Error>;
  }
  ```
- **`PreconditionKind`** (`FailureIf`, `SuccessIf`, `SkipIf`, `While`, `OnlyIf`, `OnStart`) and **`PostconditionKind`** (`OnSuccess`, `OnFailure`, `OnHalted`, `Post`): provide `ALL` (canonical order), `attribute_name()` (`_failureIf`, etc.), and `from_attribute_name`; `is_condition_attribute(name)` checks reserved names.
- **Representation of reserved attributes in `NodeDef`**: no new `NodeDef` field is added, keeping existing IR and tests compatible; script attributes are stored in `NodeDef.ports` as `PortValueDef { port: "_failureIf", value: "<script>" }`.
- **`Factory::set_condition_compiler(Arc<dyn ConditionCompiler>)`** + `build_definition`:
  - strips all reserved attributes from node `ports` (they are not passed to node manifest validation);
  - if reserved attributes exist but no compiler is set: returns `LoaderError` (prompting to call `set_condition_compiler`);
  - compiles in the canonical order of `PreconditionKind::ALL` / `PostconditionKind::ALL` and attaches guards / hooks in sequence;
  - compilation errors propagate directly; regular ports are still validated against the manifest.
- **Engine short-circuiting and postcondition hooks**:
  - when a guard returns `Failure` / `Success`, the node is considered complete: first (if the node was previously `Running`, e.g. triggered by `_while`) halt the node and run `after_halt` hooks; then run `after_tick` hooks (status is the corresponding `Failure`/`Success`); finally update the node state.
  - when a guard returns `Skip`, `after_tick` hooks do not run (matching upstream `_skipIf`, which does not trigger `_onSuccess`/`_onFailure`/`_post`).
  - normal tick path unchanged: first `before_tick`, then node `tick`, then `after_tick`, finally update state.
  - halt path (including triggered by `_while` while running) runs `after_halt` hooks.

## Script Condition Compiler (`playact2-script`)

```rust
use std::sync::Arc;
use playact2::Factory;
use playact2_script::ScriptConditionCompiler;

let mut factory = Factory::new();
factory.register_builtins()?;
factory.set_condition_compiler(Arc::new(ScriptConditionCompiler));
```

Scripts use native Rhai syntax (see [scripting.md](scripting.md)) and are parsed at compile time (errors map to `PortError::ParseFailed` with a `port` such as `"_failureIf"`); at evaluation time they access the blackboard through `BlackboardEnv` and support side effects.

| Attribute | GuardScope | Behavior |
|---|---|---|
| `_failureIf` | ActivationOnly | Script truthy → `Failure`, otherwise continue |
| `_successIf` | ActivationOnly | Script truthy → `Success`, otherwise continue |
| `_skipIf` | ActivationOnly | Script truthy → `Skip`, otherwise continue |
| `_while` | Always | Script falsy → `Skip` (when triggered while running, the engine first halts the node and runs `_onHalted`), otherwise continue |
| `_onlyIf` | ActivationOnly | Script falsy → `Skip`, otherwise continue |
| `_onStart` | ActivationOnly | Evaluate the script (side effects) and continue; evaluated after all other preconditions and only if not short-circuited |

| Postcondition attribute | Hook timing | Behavior |
|---|---|---|
| `_onSuccess` | `after_tick` + `status == Success` | Execute script |
| `_onFailure` | `after_tick` + `status == Failure` | Execute script |
| `_onHalted` | `after_halt` | Execute script (including halt triggered by `_while`) |
| `_post` | `after_tick` + `status == Success` or `Failure` | Executed after `_onSuccess`/`_onFailure`; not executed on halt |

Evaluation errors return `NodeError` (`script error: ...`); the engine attaches the node path and emits a `NodeError` event. Multiple preconditions are evaluated in canonical order and the first short-circuit result takes effect; `_onSuccess`/`_onFailure` run before `_post`.

### Code-level Lifecycle Hook Mapping

The core intentionally keeps `Guard` / `Hook` as orthogonal primitives rather than adding `Node` or `HookFn` lifecycle methods named after every upstream callback. The equivalent code-level recipes are:

- `onStart` → `guard_fn(GuardScope::ActivationOnly, ...)` returning `GuardOutcome::Continue` (runs once per activation after earlier guards pass, before `before_tick`/`tick`). Script: `_onStart`.
- `onRunning` (after a tick returns `Running`) → `Hook::after_tick` with `status == Status::Running`.
- `onRunning` (continuous check every tick) → `guard_fn(GuardScope::Always, ...)`. Script: `_while`.
- Entering the `Running` state → `Tree::subscribe_status_change` or `ObserverEvent::NodeStateChanged`.
- `onSuccess` / `onFailure` → `Hook::after_tick` matching `Status::Success` / `Status::Failure` (includes guard short-circuits). Script: `_onSuccess` / `_onFailure` / `_post`.
- `onHalted` → `Hook::after_halt`. Script: `_onHalted`.

See [Section 5.3 of the Usage Guide](../usage.md#53-runtime-guard--hook) for a complete recipe and ordering notes.

### `<Precondition>` Decorator

`playact2_script::PreconditionNode` aligns with upstream `ScriptPrecondition` (`script_precondition.h`):

- On activation (when the child is not `Running`), evaluates the `if` script; if true, ticks the child, and if false, returns the `else` status (default `FAILURE`; supports `SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED`);
- Once the child returns `Running`, subsequent ticks resume the child directly without re-evaluating `if`;
- After the child completes (`Success`/`Failure`/`Skipped`) or errors, the activation state is reset so the next tick re-evaluates the condition; when the child completes, `halt_child` is executed to reset it, aligning with upstream `resetChild()`;
- The `if` and `else` ports support `{key}` blackboard pointers: the script string/status string pointed to is read on every tick, and when the script content changes it is re-parsed and cached; `else` is a string status name (`SUCCESS`, etc.);
- The Rust builder provides `with_condition_key(key)` / `with_else_key(key)`, equivalent to XML pointers;
- Literal `if` scripts are parsed at build time (error type `PortError::ParseFailed`); dynamic scripts are parsed at tick time, and parse/evaluation errors become `NodeError`; `halt` clears the running/resume state.

Side-by-side XML vs Rust example (full version in [`docs/usage.md`](../usage.md), Section 12.4):

```xml
<Precondition if="battery &gt; 20" else="SKIPPED">
  <MoveToGoal _while="battery &gt; 20" _onHalted="let status = &quot;interrupted&quot;"/>
</Precondition>
```

```rust
let prep = PreconditionNode::from_port_values(&[
    PortValueDef { port: "if".into(), value: "battery > 20".into() },
    PortValueDef { port: "else".into(), value: "SKIPPED".into() },
])?;
let tree = TreeBuilder::new().build(
    node(prep)
        .named("Precondition")
        .child(node(MoveToGoal::new()).named("MoveToGoal")
            .with_guard(Box::new(BatteryGuard { threshold: 20 }))   // corresponds to _while
            .with_hook(Box::new(RecordOnHalt::new("status", "interrupted")))), // corresponds to _onHalted
)?;
```

### Alignment Check Against Upstream v4.11.2

Checked against upstream `include/behaviortree_cpp/tree_node.h`, `src/tree_node.cpp`, `include/behaviortree_cpp/decorators/script_precondition.h`, `tests/gtest_preconditions.cpp`, and `tests/gtest_postconditions.cpp`:

| Item | Upstream behavior | playact2 |
|---|---|---|
| Precondition order | `_failureIf` → `_successIf` → `_skipIf` → `_while` → `_onlyIf` → `_onStart` | Consistent (`PreconditionKind::ALL`) |
| Activation-only condition scope | `_failureIf`/`_successIf`/`_skipIf`/`_onlyIf`/`_onStart` once per activation only | Consistent (`GuardScope::ActivationOnly`) |
| `_while` | Evaluated in both IDLE and Running; when false while running, halts and returns `SKIPPED`, triggering `_onHalted` | Consistent (`GuardScope::Always` + halt hooks) |
| Short-circuit results and postconditions | `Failure`/`Success` short-circuits execute `_onFailure`/`_onSuccess` and `_post`; `Skipped` does not | Consistent |
| `_onStart` | Located after all preconditions; executes side effects once only when not short-circuited | Consistent |
| Postcondition execution order | On completion, `_onSuccess` or `_onFailure` first, then `_post`; on halt only `_onHalted` | Consistent |
| `Precondition` decorator | Does not recompute the condition while running; calls `resetChild()` after completion; supports `if`/`else` ports | Consistent (including `{key}` blackboard pointers and child reset) |
| Skip status representation | Keeps the node's internal `IDLE` when skipped, returning `SKIPPED` to the parent | playact2 engine records the state as `NodeState::Skipped` (an intentional improvement separating `Status`/`NodeState`) |
| Repeated ticks in non-Running states | Only `IDLE`/`SKIPPED` re-evaluate conditions | playact2 treats each new tick in any non-`Running` state as a new activation and re-evaluates activation-only conditions (constrained by existing tests) |
| Postcondition enum declaration order | `PostCond`: `_onHalted`, `_onFailure`, `_onSuccess`, `_post` | `PostconditionKind::ALL`: `_onSuccess`, `_onFailure`, `_onHalted`, `_post` (canonical storage order for XML/config; execution semantics identical) |
| `ThreadedAction` | Bypasses pre/postconditions | Async executor nodes also uniformly execute guards/hooks (intentional improvement, see below) |
| XML default behavior | Recognizes condition attributes by default | Rejected by default; must be explicitly enabled with `with_script_conditions()` (backward compatible) |

The upstream documentation `docs/pre_postconditions.md` describes `_post` in its table as "SUCCESS, FAILURE, or HALTED", but upstream source `TreeNode::checkPostConditions` only executes `ALWAYS` (`_post`) when `isStatusCompleted` (SUCCESS/FAILURE), while the halt path executes `ON_HALTED`; playact2 is consistent with the upstream source and `gtest_postconditions.cpp` (Issue601).

## XML Integration (Opt-In)

To avoid breaking v1 default behavior (existing tests require `_failureIf` to be rejected by default with `not supported`), `XmlLoader` provides an explicit switch:

```rust
let def = XmlLoader::new().with_script_conditions().load(xml)?;
```

- **Default (without calling `with_script_conditions`)**: all `_`-prefixed reserved attributes (except `_autoremap`) still report errors.
- **When enabled**:
  - known condition attributes are allowed and stored in node `ports` (regular ports keep their original order; condition attributes are appended in canonical order: `PreconditionKind::ALL` followed by `PostconditionKind::ALL`);
  - unknown `_`-prefixed attributes still report `not supported`;
  - condition attributes on `<SubTree>` remain in the expanded `SubTree` wrapper node's `ports` (after `ID`) and do not participate in subtree port remapping; condition attributes on nodes inside the subtree are stored as usual, and their bare keys are rewritten according to subtree `{port}` pointer remapping (literal remappings are not rewritten);
  - `XmlWriter` writes condition attributes in node `ports` verbatim (escaping attribute values), and preserves additional attributes other than `ID` on `<SubTree .../>` (condition attributes), so round-trip loading restores them.

## Differences from Upstream

- Pre/postcondition scripts are integrated through a pluggable `ConditionCompiler`; the core library does not depend on a script engine; definitions with condition attributes cannot be instantiated when no compiler is configured.
- Condition attributes are stored in `NodeDef.ports` under reserved port names, with no new `NodeDef` fields (avoiding breaking existing IR construction code).
- XML loading still rejects condition attributes by default; they must be explicitly enabled with `with_script_conditions()` (maintaining backward compatibility).
- Upstream `ThreadedAction` bypasses pre/postconditions; this engine uniformly executes guards/hooks for all nodes (async executor nodes are likewise controlled).
- `_description`/`_fullpath`/`_uid` metadata attributes are accepted and ignored by the XML loader (they do not enter conditions/ports); other unknown `_` attributes still error; condition scripts on `<SubTree>` do not undergo subtree port-name remapping (they evaluate the original script against the shared blackboard).
- Upstream guard short-circuits `Success`/`Failure` also execute postcondition scripts; this implementation is consistent; `Skipped` from `_skipIf`/`_onlyIf` does not execute postcondition scripts.
- The skip state is recorded as `NodeState::Skipped` (upstream internally keeps `IDLE` and only returns `SKIPPED` to the parent); behavior tree control nodes and observers can see this state.
- In playact2, a new tick in a non-`Running` state is treated as a new activation (including ticking a node again directly after it returned `Success`/`Failure` on the previous tick), so activation-only conditions are re-evaluated; control nodes reset their children on completion, so this matches upstream regular tree execution.
- `PostconditionKind::ALL` stores in the order `_onSuccess`, `_onFailure`, `_onHalted`, `_post` (consistent with the existing test contract); at execution time, `_onSuccess`/`_onFailure` still run before `_post` on completion, and only `_onHalted` runs on halt.

## Tests

- `crates/playact2/tests/conditions_core.rs` (6): condition kind and attribute-name mapping, `GuardScope` activation/every-tick evaluation semantics and defaults, short-circuit and `after_tick` hook behavior for `GuardOutcome::Success`/`Failure`/`Skip`, `Factory` canonical-order compilation and extraction of reserved attributes, missing compiler and compilation error propagation, regular unknown ports still error.
- `crates/playact2-script/tests/conditions.rs` (12): `_failureIf`/`_successIf` short-circuit and `_onFailure`/`_onSuccess`/`_post` scripts, `_skipIf`/`_onlyIf` not triggering postconditions, canonical evaluation order, `_onStart` activating once and skipped when short-circuited, activation-only conditions not re-evaluated while running, `_while` halting while running and executing `_onHalted`, idle `_while` not triggering `_onHalted`, `_post` not executed on halt, script parse/evaluation errors, compiler error types.
- `crates/playact2-script/tests/precondition_alignment.rs` (3): `Precondition` child reset after completion, `if` blackboard script pointer (including re-parsing when the script changes), `else` blackboard status pointer.
- `crates/playact2-xml/tests/xml_conditions.rs` (5): default rejection and opt-in parsing canonical order, unknown reserved attributes still rejected, `<SubTree>` wrapper node condition preservation and port-remapping isolation, writer escaping and round-trip, `XmlLoader + ScriptConditionCompiler + Factory` end-to-end execution.
