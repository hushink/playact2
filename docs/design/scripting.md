# Script Expression Engine (`playact2-script`)

English | [简体中文](scripting.zh-CN.md)

Optional standalone crate providing parsing/evaluation for a BehaviorTree.CPP v4-like scripting language, along with the `Script` / `ScriptCondition` nodes. It has no additional third-party dependencies beyond the core `playact2`; the core library and runtime remain zero-dependency.

## Supported Syntax

### Literals and Variables

- Integers: decimal (`42`), `0x`/`0X` hexadecimal (`0X100`); values outside the `i64` range report a parse error.
- Floats: `3.14`, `1.5e-3`, `3e2`; there must be digits after the decimal point (`65.` is invalid), and a number cannot be immediately followed by an identifier character (`3foo`/`0X100g` are invalid).
- Booleans: `true` → `Int(1)`, `false` → `Int(0)` (consistent with upstream; booleans are represented as integers).
- Strings: single or double quotes; may contain the other quote type inside (`'say "hello"'`, `"it's ready"`); supports escape sequences `\\`, `\'`, `\"`, `\n`, `\r`, `\t`, `\0`, `\xNN` (two hex-digit code point), and `\u{...}` (1..=6 hex-digit Unicode scalar); unknown/invalid escapes or a trailing lone backslash report a parse error.
- Variables: `[A-Za-z_][A-Za-z0-9_]*`, dynamically read and written by name in the current `ScriptEnv`.
- Comments: `//` line comments to end of line/end of input, and `/* ... */` block comments (may span lines); an unclosed block comment reports a parse error; comments may appear between any tokens (e.g. `1/**/+2`).

### Statements and Assignment

- Multiple statements are separated by `;`, with an optional trailing `;`; an empty script reports a parse error; the value of the last statement is the script's return value.
- `x := expr`: create or update a variable (`Create`).
- `x = expr`: assign only when the variable already exists (`Set`); otherwise an evaluation error prompts to use `:=`.
- `x += expr`, `x -= expr`, `x *= expr`, `x /= expr`, `x %= expr`, `x &= expr`, `x |= expr`, `x ^= expr`: the variable must already exist; the result is written back (`%=` division by zero/overflow is treated as an evaluation error; bitwise compound assignment accepts only integers).
- Assignment is an expression (right-associative), and the left-hand side must be an identifier; `3.0 = 2.0` and `'hello' = 'world'` report parse errors.
- Variable types are immutable: enforced by `ScriptEnv::set` (the blackboard adapter preserves the native type of existing blackboard entries).

### Built-in Functions

- Function call syntax: `name(arg1, arg2, ...)`; arguments are evaluated left to right; nested calls and arithmetic combinations are allowed (e.g. `max(abs(-3), 2)`, `min(1,2)+3`).
- `abs(x)`: absolute value of a number (or numeric string); integers use `checked_abs`, and `i64::MIN` overflow reports an evaluation error.
- `min(a, b)` / `max(a, b)`: return the smaller/larger value; if both are integers, returns an integer, otherwise returns a float; NaN participating in the comparison reports an evaluation error.
- `int(x)`: returns `Int` as-is; `Double` is truncated toward zero and must be finite and within the `i64` range; `String` first tries to parse an integer, then tries to parse a float and truncate it; failure reports an evaluation error.
- `double(x)`: converts `Int` to `f64`; returns `Double` as-is; parses `String` as `f64`; failure reports an evaluation error.
- `string(x)`: converts any value to a string using the same formatting rules as `..`.
- Unknown functions, wrong argument counts (fixed arity is required except for zero arguments), and invalid argument types return `ScriptError::Eval` at evaluation time; syntax errors such as a missing closing parenthesis, empty arguments, or trailing commas report errors at parse time.
- Environment custom functions: `ScriptEnv::call_function(&mut self, name, args) -> Option<Result<ScriptValue, ScriptError>>` (returns `None` by default); unknown function names fall back to calling this environment method, and built-in function names always take precedence (the environment cannot override `abs`/`min`/`max`/`int`/`double`/`string`).
- Shared function table `ScriptFunctions`: `new()`, `with_function(name, |&[ScriptValue]| ...)`, `contains`/`len`/`is_empty`/`call` (registering the same name overrides the old function; closures must be `Fn + Send + Sync + 'static`); `BlackboardEnv::with_functions(Arc<ScriptFunctions>)`, `.with_functions(Arc<ScriptFunctions>)` on `ScriptNode`/`ScriptConditionNode`/`PreconditionNode`/`TestNode`, and `ScriptConditionCompilerWithEnums::with_functions(Arc<ScriptFunctions>)` can all bind this table (the condition compiler base class `ScriptConditionCompiler` has no mutable configuration and still uses a function-less environment).

### Operator Precedence (High → Low)

1. Literals, variables, parentheses `( ... )`
2. Unary `-` `+` `!` `~`
3. `*` `/` `%`
4. `+` `-` (when both operands are strings, `+` means concatenation)
5. `..` (string concatenation, formats any value)
6. `&` (bitwise AND)
7. `^` `|` (same precedence, left-associative)
8. Comparison `==` `!=` `<` `<=` `>` `>=` (supports chained comparisons such as `1 < x < 10`; evaluated pairwise and yields `1` when all hold)
9. `&&` (short-circuit)
10. `||` (short-circuit)
11. Ternary `cond ? a : b` (right-associative)
12. Assignment `:=` `=` `+=` `-=` `*=` `/=` `%=` `&=` `|=` `^=`

### Evaluation Semantics

- Numeric model: `ScriptValue::{Int(i64), Double(f64), String(String)}`. Integer arithmetic overflow (`+`/`-`/`*`/unary `-`/`%`) returns an evaluation error; `/` always produces `Double` (IEEE floating-point division; division by zero yields `inf`/`nan`).
- Numeric string coercion: `+ - * / %` and comparisons attempt to parse a string operand as a number in its entirety (`'42' + 1` → `43`, `'2.5' + 1` → `3.5`, `'3' == 3` → `1`; `' 42'`, `'42abc'`, and `'true'` fail to parse and report errors). Using `+` on two strings always concatenates; `'3' * '4'` multiplies numerically.
- Bitwise operators `& | ^` and unary bitwise NOT `~` accept only `Int` (both strings and floats error; upstream allows NOT on integer-valued floats, while this implementation strictly rejects by type).
- Comparisons: when both sides can be converted to numbers, compare numerically (integer vs integer is exact; when floats are involved, `==`/`!=` use an `f32::EPSILON` tolerance, consistent with upstream `IsSame`); otherwise, when both sides are strings, compare lexicographically; when types are incompatible, `==`/`!=` return `0`/`1`, while ordering comparisons error. Chained comparison `a < b <= c` is equivalent to all adjacent pairs holding simultaneously; if any pair fails, it returns `0`.
- Truthiness: non-zero integers, non-zero floats, and non-empty strings are true; `&&`/`||` short-circuit and return `Int(0/1)`; `!` returns `Int(0/1)`.
- `..` formatting: integers in decimal; floats use the shortest round-trip representation (when the exponent is outside `[-4, 16)`, scientific notation is used with at least two exponent digits, e.g. `1e-05`, `2.5e+16`; otherwise decimal form is used, with integral values not written with `.0`), `-0.0` outputs `0`, `NaN`/infinity output `nan`/`inf`/`-inf`; strings are output as-is.
- Complexity limits: nesting depth limit **128** (parentheses/unary prefix/ternary/assignment chain), operator count limit **256** (binary/ternary/assignment). Exceeding them returns a parse error to avoid stack overflow.
  - Note: the upstream depth limit is 256; the recursive-descent parser here uses more stack frames with deeply nested parentheses, so it is lowered to 128 to stay safe on the default Windows stack and in debug builds.

## Rust API

```rust
use playact2::{Blackboard, Key};
use playact2_script::{BlackboardEnv, Script, ScriptValue};

let mut bb = Blackboard::new();
bb.set(&Key::<i32>::new("count"), 10)?;

let script = Script::parse("count += 5; label := 'n=' .. count")?;
let mut env = BlackboardEnv::new(&mut bb);
assert_eq!(script.eval(&mut env)?, ScriptValue::String("n=15".into()));
```

- `Script::parse(source)` / `parse_script(source)`: compiles a script (can be evaluated repeatedly).
- `validate_script(source)`: validates syntax only.
- `Script::eval(&mut dyn ScriptEnv)` / `eval_script(source, env)`: evaluates.
- `ScriptEnv` trait: `get(name) -> Result<Option<ScriptValue>, ScriptError>`, `set(name, &ScriptValue) -> Result<(), ScriptError>`, `get_enum(name) -> Option<i64>` and `call_function(name, args)` which return `None` by default; supports integration with arbitrary custom containers and function extensions.
- `BlackboardEnv::new(&mut Blackboard)`:
  - Reading: `bool` → `Int(0/1)`, all integer widths → `Int(i64)` (`u64` values outside the `i64` range error), `f32`/`f64` → `Double`, `String` → `String`; custom types report an "unsupported type" error.
  - Writing: preserves the native type of existing entries (range checks for integers; floats accept `Int`/`Double`; `bool` accepts only `Int(0)`/`Int(1)`; `String` accepts only `String`); new variables are created as `Int` → `i64`, `Double` → `f64`, `String` → `String`; incompatible types error without overwriting.
  - Each successful write records a `BlackboardChange::Written`, retrievable and cleared via `take_changes()`; after evaluation, `Script`/`ScriptCondition`/`Precondition`/`TestNode` nodes and condition script Guards/Hooks notify observers of recorded changes as `ObserverEvent::BlackboardChanged` (including writes that occurred before a mid-script error).
- `ScriptEnums`: script enum constant table (`new()`, `with_enum(name, value)`, `insert`, `get`, `contains`, `len`, `is_empty`, `iter`).
  - After using `BlackboardEnv::with_enums(&mut Blackboard, &ScriptEnums)` or implementing `get_enum` on any `ScriptEnv`, identifiers not bound as variables fall back to enum constant lookup and evaluate to `Int(value)`; variables take precedence over enums (a variable of the same name shadows the enum).
  - Unknown identifiers (neither variable nor enum) still report an evaluation error.
- `ScriptValue`: `truthy()`, `type_name()`, `as_i64()`, `as_f64()`, `as_str()`.
- `ScriptError::{Parse(String), Eval(String)}`, implementing `Display` / `std::error::Error`.

Enum example:

```rust
use std::sync::Arc;
use playact2::{Blackboard, Key};
use playact2_script::{BlackboardEnv, Script, ScriptEnums};

let enums = ScriptEnums::new().with_enum("RED", 1).with_enum("BLUE", 3);
let mut bb = Blackboard::new();
bb.set(&Key::<i32>::new("color"), 0)?;
let mut env = BlackboardEnv::with_enums(&mut bb, &enums);
let script = Script::parse("color = BLUE")?;
script.eval(&mut env)?;
assert_eq!(bb.get(&Key::<i32>::new("color"))?, Some(3));
```

## Nodes

The three nodes implement the core `Node` / `NodeManifest` / `FromPortValues`:

| Node | Type | Ports | Behavior |
|---|---|---|---|
| `ScriptNode` (`Script`) | Action | `code: String` (required) | Executes the script, returns `Success` on success; evaluation errors return `NodeError` (`script error: ...`) |
| `ScriptConditionNode` (`ScriptCondition`) | Condition | `code: String` (required) | Executes the script, returns `Success`/`Failure` according to the result's truthiness; evaluation errors return `NodeError` |
| `PreconditionNode` (`Precondition`) | Decorator | `if: String` (required), `else: String` (default `FAILURE`) | Evaluates the condition once only when the child is not being resumed; if false, returns the `else` status (`SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED`); if true, ticks the child |

`Precondition` details:
- Once the child returns `Running`, it enters the resume state: subsequent ticks directly tick the child without re-evaluating `if`; only the tick after the child completes re-evaluates the condition.
- `halt` clears the resume state and halts the child.
- The `if` script is evaluated through the blackboard environment, so expressions with side effects are allowed (e.g. `counter += 1; counter > 1`); evaluation errors return `NodeError`.
- `else` accepts only `SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED` (`IDLE` and other strings report `PortError::ParseFailed` at build time).

Enum table binding:
- All three nodes provide a `.with_enums(Arc<ScriptEnums>)` builder method; during ticks the nodes then evaluate using `BlackboardEnv::with_enums`.
- `ScriptConditionCompilerWithEnums::new(Arc<ScriptEnums>)` provides an enum table for the pre/postcondition script compiler (`ScriptConditionCompiler` remains enum-less).

Registration and XML usage:

```rust
use playact2::Factory;
use playact2_script::{PreconditionNode, ScriptConditionNode, ScriptNode};

let mut factory = Factory::new();
factory.register_ports::<ScriptNode>()?;
factory.register_ports::<ScriptConditionNode>()?;
factory.register_ports::<PreconditionNode>()?;

// XML nodes (can be instantiated through a loader once registered in the factory):
// <Script code="count += 1" />
// <ScriptCondition code="count &gt; 3" />
// <Precondition if="A == B" else="FAILURE"><Child/></Precondition>
```

`Script` does not implement `Default` (the source code must come from a port), so use `register_ports`, not `register`.
XML pre/postcondition attributes (`_failureIf`, `_successIf`, `_skipIf`, `_while`, `_onlyIf`, `_onStart`, `_onSuccess`, `_onFailure`, `_onHalted`, `_post`)
are compiled by `ScriptConditionCompiler` into `Guard`/`Hook`: inject it via `Factory::set_condition_compiler(Arc::new(ScriptConditionCompiler))`,
and enable loading with `XmlLoader::new().with_script_conditions()` (still rejected by default for backward compatibility); see [Pre/postconditions](conditions.md).

### Convenience Factory Extension: `ScriptFactoryExt`

```rust
use std::sync::Arc;
use playact2::Factory;
use playact2_script::{ScriptEnums, ScriptFactoryExt};

let enums = Arc::new(ScriptEnums::new().with_enum("BLUE", 3).with_enum("DANGER", 2));
let mut factory = Factory::new();
factory.register_builtins()?;
factory.register_script_nodes(Some(Arc::clone(&enums)))?;      // register Script/ScriptCondition/Precondition/TestNode and share enums
factory.set_script_condition_compiler(Some(Arc::clone(&enums))); // XML condition scripts use the same enum table
```

- `register_script_nodes(enums: Option<Arc<ScriptEnums>>)`: registers the four nodes through `register_ports_builder` (duplicate names error by default); when `enums` is provided, all nodes share the same enum table via `.with_enums`.
- `register_script_nodes_with_functions(enums, functions)`: same as above, and can additionally share `ScriptFunctions` via `.with_functions`.
- `set_script_condition_compiler(enums: Option<Arc<ScriptEnums>>)`: `Some` uses `ScriptConditionCompilerWithEnums`; `None` uses the enum-less `ScriptConditionCompiler`.
- `set_script_condition_compiler_with_functions(enums, functions)`: can also bind a shared `ScriptFunctions`; when there are functions but no enums, uses a `ScriptConditionCompilerWithEnums` with an empty enum table.
- `load_test_node_substitutions_with_functions(json, enums, functions)`: when loading JSON substitution rules, shares both the enum table and custom function table with the generated `TestNode` (`load_test_node_substitutions_with_enums` is equivalent to providing only enums).
- Applies to `<Script>`, `<ScriptCondition>`, `<Precondition>`, and `<TestNode>` loaded from XML/config, and to condition attribute scripts, letting them all resolve against the same enum constants/custom functions.
- Whenever these helpers receive an enum table (`register_script_nodes*`, `set_script_condition_compiler*`, `load_test_node_substitutions*`), it is also stored via `Factory::set_enum_table`, so `Switch2`..`Switch6` resolve enum names (`ScriptEnums` implements `playact2::EnumTable`).

## Differences from Upstream BehaviorTree.CPP Scripts

- Booleans are always represented as `Int(0/1)`, with no separate `Any` type-erasure layer.
- Supports built-in function calls (`abs`/`min`/`max`/`int`/`double`/`string`) and host custom functions via `ScriptEnv::call_function`; does not support advanced syntax such as function declarations or type declarations within scripts, only the expression subset above (including `//` and `/* ... */` comments).
- Identifiers match upstream: the first character may be a letter, underscore, or `@` (subsequent characters are letters/digits/underscores), and the identifier text includes `@` (e.g. `@value` is looked up/written to the blackboard as the complete variable name).
- The enum constant table is provided through `ScriptEnums` / `ScriptEnv::get_enum` (variables take precedence over enums); note that enum values return `Int(i64)`, and when written to existing `i32`/`bool` blackboard entries they are written back as the existing entry type, while new entries are created as `i64` (unlike upstream C++ `int`).
- Strings support common backslash escape sequences (`\\ \' \" \n \r \t \0`, `\xNN`, and `\u{...}`) and can still embed the other quote type (consistent with upstream test usage).
- The string rules for `+` are narrowed to: concatenate when both sides are strings, otherwise convert numerically (including numeric strings).
- Variable type immutability is enforced by the environment rather than relying on upstream `Any` conversion details; when writing to the blackboard, the native Rust type of existing entries is preserved.
- Precedence: the binding of bitwise `&` / `^` / `|` relative to comparisons and the same-precedence, left-associative `^` and `|` are consistent with upstream; `..` remains one level lower than `+`/`-` (same level upstream), preserving the existing contract test `'v' .. 1 + 1 == 'v2'`.
- Complexity limits: depth 128, operators 256 (both approximately 256 upstream).
- Not automatically registered in the core `Factory::register_builtins`; register on demand in the standalone crate.

## Tests

```bash
cargo test -p playact2-script
```

Coverage includes literals/invalid literals, string escapes (including `\xNN` / `\u{...}`), assignment and type immutability, `//`/`/* ... */` comments and `%=`/`&=`/`|=`/`^=` compound assignment, built-in functions (`abs`/`min`/`max`/`int`/`double`/`string` and their errors/parse errors), and `ScriptEnv::call_function` / `ScriptFunctions` custom function extensions (environment, script nodes, TestNode, condition compiler, `ScriptFactoryExt` registration and TestNode JSON substitution rules), arithmetic/precedence (including bitwise operations and comparisons, logical/arithmetic associativity)/overflow/numeric string coercion, bitwise operations, comparisons (including float tolerance and chained comparisons),
logical short-circuiting, ternary, bitwise NOT `~`, `..` formatting (including scientific notation), depth and operator limits, upstream compatibility regressions (associativity, negative number comparisons, newlines, lexical boundaries, large inputs not crashing),
top-level API, `BlackboardEnv` type mapping and errors, execution and error propagation of `Script`/`ScriptCondition` nodes in a tree,
and `Precondition` manifest/port validation, `else` status, not recomputing the condition during resume, recomputing after completion, halt cleanup, and blackboard side effects;
`blackboard_events.rs` (4 tests): writes from `Script`/`ScriptCondition`/`Precondition`/`TestNode` scripts emit `BlackboardChanged` events (including preserving existing entry types) and `BlackboardEnv::take_changes`;
`at_identifiers.rs` (2 tests): `@`-prefixed identifier parsing and evaluation/blackboard writes using the full name, returning an evaluation error when not found;
`ScriptEnums` enum constant evaluation/assignment type preservation/variable shadowing/unknown identifiers, `.with_enums` on script nodes and `Precondition`, the condition compiler with an enum table,
`ScriptFactoryExt` batch registration and condition compiler switching (`playact2-xml` also has an end-to-end test `tests/xml_enums.rs` for XML nodes/conditions sharing enums).
