# Script Expression Engine (`playact2-script`)

English | [简体中文](scripting.zh-CN.md)

Optional standalone crate providing a [Rhai](https://rhai.rs)-based scripting engine, blackboard adapter, and the `Script` / `ScriptCondition` / `Precondition` / `TestNode` nodes. The crate depends on `rhai` (with the `sync` and `internals` features); the core `playact2` library and runtime remain dependency-free.

## Supported Syntax

Scripts use **native Rhai syntax** (the previous BehaviorTree.CPP-style script dialect has been replaced; see "Differences from Upstream" below).

### Literals and Variables

- Integers: decimal (`42`), `0x` hexadecimal; floats (`3.14`, `1.5e-3`, `3e2`); Booleans `true`/`false` (Rhai `bool`, mapped to `ScriptValue::Int(1)`/`Int(0)` at the evaluation boundary).
- Strings: double-quoted (`"hello"`, `"it's ready"`, `"say \"hello\""`); supported escapes are Rhai's `\\`, `\"`, `\'`, `\n`, `\r`, `\t`, `\xNN`, `\uNNNN`, `\UNNNNNNNN`. Single quotes denote Rhai character literals (e.g. `'a'`, mapped to a one-character string in `ScriptValue`).
- Variables: Rhai identifiers; `let x = ...;` / `const x = ...;` declare variables; `x = ...` assigns.
- Comments: `//` line comments and `/* ... */` block comments; an unclosed block comment is a parse error.
- Rhai standard statements/expressions are supported, including `if`/`else` expressions, `while`/`loop`/`for` loops, `fn` declarations, arrays, object maps, strings/numbers and their standard methods.

### Statements and Assignment

- Multiple statements are separated by `;`; the last expression/statement value is the script result. An empty/whitespace-only script is a parse error.
- `let x = expr` creates a variable; `x = expr`, `x += expr`, `x -= expr`, `x *= expr`, `x /= expr`, `x %= expr`, `x &= expr`, `x |= expr`, `x ^= expr` update an existing variable (assignment to an undefined variable is an evaluation error).
- Existing variables referenced by the script (including blackboard entries) are preloaded from `ScriptEnv`; script results are written back through `ScriptEnv::set` (see "Environment Integration").
- Variable types are enforced by the environment: existing blackboard entries keep their native Rust type; incompatible writes error without overwriting.

### Built-in Functions

- Rhai's standard library is available (string/array/map methods, `print`, `debug`, `type_of`, etc.).
- Playact2 registers/retains these helpers with typed conversion and checked behavior:
  - `abs(x)`: absolute value of a number or numeric string; integer uses `checked_abs` so `i64::MIN` reports an overflow evaluation error.
  - `min(a, b)` / `max(a, b)`: smaller/larger value; integer inputs return an integer, otherwise a float; NaN comparison reports an evaluation error.
  - `int(x)`: `Int` unchanged; `Double` truncated toward zero (must be finite and in `i64` range); `String` parsed as integer first, then float truncated; failures are evaluation errors.
  - `double(x)`: `Int` to `f64`; `Double` unchanged; `String` parsed as `f64`; failures are evaluation errors.
  - `string(x)`: converts any `ScriptValue` to a string using the shortest-general double format (`1e-05`, `0.0001`, `0`, `nan`, `inf`, `-inf`).
- Unknown function names fall back to the environment:
  - `ScriptEnv::call_function(&mut self, name, args) -> Option<Result<ScriptValue, ScriptError>>` (defaults to `None`); built-in function names take precedence.
  - Shared table `ScriptFunctions`: `new()`, `with_function(name, |&[ScriptValue]| ...)`, `contains`/`len`/`is_empty`/`call` (`Fn + Send + Sync + 'static`; re-registering a name overrides it). Bind it with `BlackboardEnv::with_functions`, `.with_functions` on `ScriptNode`/`ScriptConditionNode`/`PreconditionNode`/`TestNode`, and `ScriptConditionCompilerWithEnums::with_functions`.
  - Unresolved function calls report `ScriptError::Eval` with Rhai's "function not found" message; errors returned by environment functions propagate as `ScriptError::Eval`.

### Rhai Semantics Notes

- Numeric model at the API boundary: `ScriptValue::{Int(i64), Double(f64), String(String)}`. Rhai results are converted: `int` → `Int`, `float` → `Double`, `string` → `String`, `bool` → `Int(0/1)`, `char` → one-character `String`, `()` (unit, e.g. from a trailing assignment statement) → `Int(0)`. Arrays, maps, and other custom values are rejected with `unsupported script value type`.
- Rhai arithmetic is used natively: integer `/` truncates (`7 / 2 == 3`); mixing with a float produces a float; integer overflow and division/modulo by zero report evaluation errors; float arithmetic follows IEEE (division by zero yields `inf`/`nan`).
- `+` on strings concatenates and formats the other operand (e.g. `"v" + 1.5` → `"v1.5"`); there is no numeric-string coercion in arithmetic/comparisons (`"42" + 1` → `"421"`, `"3" * "4"` is an error).
- Comparisons, logical operators (`&&`/`||` short-circuit and require `bool` operands), and precedence follow Rhai (`if cond { a } else { b }` replaces the old ternary; `..` is Rhai's range operator). Blackboard `bool` entries are exposed as `Int(0/1)`, so inside Rhai scripts compare them with `0`/`1` (e.g. `if flag != 0 { ... }`); `ScriptValue::truthy()` still treats non-zero numbers and non-empty strings as true.

## Environment Integration

- `ScriptEnv` trait: `get(name) -> Result<Option<ScriptValue>, ScriptError>`, `set(name, &ScriptValue) -> Result<(), ScriptError>`, plus `get_enum(name) -> Option<i64>` and `call_function(name, args)` (both default to `None`).
- During `Script::eval`:
  1. Identifiers referenced in the source are preloaded into a Rhai `Scope`: values from `env.get(name)` take precedence; otherwise `env.get_enum(name)` provides enum constants as integers. Identifier reads outside the preloaded set resolve lazily through the same environment.
  2. The compiled Rhai AST runs against this scope; unknown functions fall back to `env.call_function`.
  3. Final scope values are compared with the preloaded values; new or changed variables are written back via `env.set` in order (including variables declared with `let`). Unchanged preloaded values (including enum constants that were not modified) are not written. On a script evaluation error, writes that already happened before the error are still applied on a best-effort basis.
- `BlackboardEnv::new(&mut Blackboard)`:
  - Reads: `bool` → `Int(0/1)`, all integer widths → `Int(i64)` (`u64` out of `i64` range errors), `f32`/`f64` → `Double`, `String` → `String`; custom types report `unsupported type` errors when accessed.
  - Writes: existing entry types are preserved (integer bounds checks; floats accept `Int`/`Double`; `bool` accepts only `Int(0)`/`Int(1)`; `String` accepts only `String`); new entries are created as `Int` → `i64`, `Double` → `f64`, `String` → `String`; type mismatches error without overwriting.
  - Standalone `BlackboardEnv::new(&mut Blackboard)` / `with_enums(&mut Blackboard, &ScriptEnums)` records each successful write as a `BlackboardChange::Written` retrievable via `take_changes()` (no observer events). Script nodes and condition Guards/Hooks instead wrap the tracked `BlackboardMut` guard via `BlackboardEnv::from_guard` / `with_enums_from_guard`; each successful assignment emits `ObserverEvent::BlackboardChanged` immediately through the guard (in assignment order, no post-evaluation batch notification).
- `ScriptEnums`: enum constant table (`new()`, `with_enum(name, value)`, `insert`, `get`, `contains`, `len`, `is_empty`, `iter`). `BlackboardEnv::with_enums(&mut Blackboard, &ScriptEnums)` exposes constants as integer script variables; variables take precedence over same-named enum constants. Unknown identifiers report an evaluation error.

## Limits and Security

- Static source cap: 256 KiB; empty script rejected; unclosed block comments rejected.
- Rhai engine limits: 64/32 expression depth (global/function), 32 call levels, 10,000 operations per evaluation, 64 KiB string length, 4,096 array/map entries, 256 variables, 64 script functions, 0 module imports.
- Rhai parsing enforces its own literal/escape/syntax rules; deep nesting, oversized literals, and loop scripts exceeding the operation limit return `ScriptError::Parse` or `ScriptError::Eval` errors instead of hanging or overflowing the stack.

## Rust API

```rust
use playact2::{Blackboard, Key};
use playact2_script::{BlackboardEnv, Script, ScriptValue};

let mut bb = Blackboard::new();
bb.set(&Key::<i32>::new("count"), 10)?;

let script = Script::parse("count += 5; let label = \"n=\" + count; label")?;
let mut env = BlackboardEnv::new(&mut bb);
assert_eq!(script.eval(&mut env)?, ScriptValue::String("n=15".into()));
```

- `Script::parse(source)` / `parse_script(source)`: compiles a Rhai script (can be evaluated repeatedly; `Clone`/`Debug` preserved).
- `validate_script(source)`: compiles without executing.
- `Script::eval(&mut dyn ScriptEnv)` / `eval_script(source, env)`: evaluates.
- `ScriptValue`: `truthy()`, `type_name()`, `as_i64()`, `as_f64()`, `as_str()`.
- `ScriptError::{Parse(String), Eval(String)}`, implementing `Display` / `std::error::Error`.

Enum example:

```rust
use playact2::{Blackboard, Key};
use playact2_script::{BlackboardEnv, Script, ScriptEnums};

let enums = ScriptEnums::new().with_enum("RED", 1).with_enum("BLUE", 3);
let mut bb = Blackboard::new();
bb.set(&Key::<i32>::new("color"), 0)?;
let mut env = BlackboardEnv::with_enums(&mut bb, &enums);
Script::parse("color = BLUE")?.eval(&mut env)?;
assert_eq!(bb.get(&Key::<i32>::new("color"))?, Some(3));
```

## Nodes

The nodes implement the core `Node` / `NodeManifest` / `FromPortValues` contracts:

| Node | Type | Ports | Behavior |
|---|---|---|---|
| `ScriptNode` (`Script`) | Action | `code: String` (required) | Executes the script and returns `Success`; errors become `NodeError` (`script error: ...`) |
| `ScriptConditionNode` (`ScriptCondition`) | Condition | `code: String` (required) | Executes the script and returns `Success`/`Failure` from `ScriptValue::truthy()`; errors become `NodeError` |
| `PreconditionNode` (`Precondition`) | Decorator | `if: String` (required), `else: String` (default `FAILURE`) | Evaluates `if` once when not resuming; returns the `else` status (`SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED`) when false, ticks the child when true |

`Precondition` details:
- Once the child returns `Running`, subsequent ticks directly tick the child without re-evaluating `if`; the tick after the child completes re-evaluates the condition.
- `halt` clears the resume state and halts the child.
- `if` is evaluated through the blackboard environment, allowing side effects (e.g. `counter += 1; counter > 1`); evaluation errors return `NodeError`.
- `else` accepts only `SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED` (`IDLE` and other strings report `PortError::ParseFailed` at build time).

Enum table binding:
- All three nodes provide `.with_enums(Arc<ScriptEnums>)`; ticks evaluate with the guard-backed `BlackboardEnv::with_enums_from_guard`.
- `ScriptConditionCompilerWithEnums::new(Arc<ScriptEnums>)` provides an enum table for the pre/postcondition compiler (`ScriptConditionCompiler` remains enum-less).

Registration and XML usage:

```rust
use playact2::Factory;
use playact2_script::{PreconditionNode, ScriptConditionNode, ScriptNode};

let mut factory = Factory::new();
factory.register_ports::<ScriptNode>()?;
factory.register_ports::<ScriptConditionNode>()?;
factory.register_ports::<PreconditionNode>()?;

// XML nodes (once registered; scripts use Rhai syntax):
// <Script code="count += 1" />
// <ScriptCondition code="count &gt; 3" />
// <Precondition if="A == B" else="FAILURE"><Child/></Precondition>
```

`Script` does not implement `Default` (source must come from a port), so use `register_ports`, not `register`.
XML pre/postcondition attributes (`_failureIf`, `_successIf`, `_skipIf`, `_while`, `_onlyIf`, `_onStart`, `_onSuccess`, `_onFailure`, `_onHalted`, `_post`) are compiled by `ScriptConditionCompiler` into `Guard`/`Hook`; inject via `Factory::set_condition_compiler(Arc::new(ScriptConditionCompiler))` and enable with `XmlLoader::new().with_script_conditions()` (rejected by default for compatibility); see [Pre/postconditions](conditions.md).

### Convenience Factory Extension: `ScriptFactoryExt`

```rust
use std::sync::Arc;
use playact2::Factory;
use playact2_script::{ScriptEnums, ScriptFactoryExt};

let enums = Arc::new(ScriptEnums::new().with_enum("BLUE", 3).with_enum("DANGER", 2));
let mut factory = Factory::new();
factory.register_builtins()?;
factory.register_script_nodes(Some(Arc::clone(&enums)))?;      // Script/ScriptCondition/Precondition/TestNode + enums
factory.set_script_condition_compiler(Some(Arc::clone(&enums))); // XML condition scripts share the enum table
```

- `register_script_nodes(enums: Option<Arc<ScriptEnums>>)`: registers the four nodes through `register_ports_builder` (duplicate names error by default); when `enums` is provided all nodes share the enum table via `.with_enums`.
- `register_script_nodes_with_functions(enums, functions)`: same plus shared `ScriptFunctions` via `.with_functions`.
- `set_script_condition_compiler(enums: Option<Arc<ScriptEnums>>)`: `Some` uses `ScriptConditionCompilerWithEnums`; `None` uses the enum-less `ScriptConditionCompiler`.
- `set_script_condition_compiler_with_functions(enums, functions)`: can also bind shared `ScriptFunctions`; with functions but no enums, uses an empty enum table.
- `load_test_node_substitutions_with_functions(json, enums, functions)`: shares both tables with substituted `TestNode` nodes (`load_test_node_substitutions_with_enums` provides only enums).
- Applies to `<Script>`, `<ScriptCondition>`, `<Precondition>`, and `<TestNode>` loaded from XML/config, and to condition attribute scripts.
- Whenever these helpers receive an enum table (`register_script_nodes*`, `set_script_condition_compiler*`, `load_test_node_substitutions*`), it is also stored via `Factory::set_enum_table`, so `Switch2`..`Switch6` resolve enum names (`ScriptEnums` implements `playact2::EnumTable`). See [extra-control-nodes.md](extra-control-nodes.md#switch2--switch6) for Switch2..Switch6 Rust/XML usage examples with `ScriptEnums`.

## Differences from Upstream BehaviorTree.CPP Scripts

- The script dialect is **Rhai**, not the upstream BehaviorTree.CPP scripting language: `let` declares variables (no `:=`), strings use double quotes, strings concatenate with `+` (no `..`), `if` expressions replace `?:`, chained comparisons use `&&`, `~` bitwise complement is not valid Rhai syntax, and loops/functions/arrays/maps are available through Rhai. The upstream `@key` root-blackboard identifier prefix is accepted and resolved to the plain `key` on playact2's single shared (root) blackboard (outside string/char literals and comments).
- `ScriptValue` still exposes only `Int(i64)`/`Double(f64)`/`String(String)`; Rhai booleans and `()` map to `Int(0/1)`. There is no `Any` type erasure layer.
- Built-in helpers `abs`/`min`/`max`/`int`/`double`/`string` retain the previous conversion/formatting behavior (including numeric-string arguments), while all other operators and functions follow Rhai.
- Variables referenced by a script are preloaded from the environment and updated/new values are written back after evaluation; existing blackboard entry types are preserved by `BlackboardEnv::set`.
- Enum constants are provided through `ScriptEnums` / `ScriptEnv::get_enum` (variables take precedence); enum values are `Int(i64)` and write back using existing blackboard entry types while new entries use `i64`.
- Identifiers otherwise follow Rhai rules; `@key` identifiers are rewritten to `key` before Rhai compilation (`@` followed by an invalid identifier still fails to parse).
- The crate depends on `rhai`; the core `playact2` crate remains free of third-party dependencies. Scripts are still not registered by core `Factory::register_builtins`.

## Tests

```bash
cargo test -p playact2-script
```

Coverage includes Rhai literal/syntax/escape handling, `let` declarations and assignments, Rhai semantics (integer division, overflow, string/number operations, `if` expressions, short-circuiting), blackboard environment preload/write-back and native type preservation, enum constants and variable shadowing, built-in helpers, `ScriptEnv::call_function` / `ScriptFunctions` custom function extensions (environment, script nodes, TestNode, condition compiler, `ScriptFactoryExt` registration and TestNode JSON substitution rules), Rhai expression-depth/string/operation limits and stack safety, `Script`/`ScriptCondition` node execution and error propagation, `Precondition` manifest/port validation/state transitions/side effects, `blackboard_events.rs` observer notifications, and XML enum/condition end-to-end integration.
