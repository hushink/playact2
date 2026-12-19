# 脚本表达式引擎（`playact2-script`）

[English](scripting.md) | 简体中文

可选独立 crate，基于 [Rhai](https://rhai.rs) 提供脚本引擎、黑板适配，以及 `Script` / `ScriptCondition` / `Precondition` / `TestNode` 节点。本 crate 依赖 `rhai`（启用 `sync` 与 `internals` feature）；核心 `playact2` 库与运行时仍保持零第三方依赖。

## 支持语法

脚本使用**原生 Rhai 语法**（原先的 BehaviorTree.CPP 风格脚本方言已被替换，见下文“与上游差异”）。

### 字面量与变量

- 整数：十进制（`42`）、`0x` 十六进制；浮点（`3.14`、`1.5e-3`、`3e2`）；布尔 `true`/`false`（Rhai `bool`，在求值边界映射为 `ScriptValue::Int(1)`/`Int(0)`）。
- 字符串：双引号（`"hello"`、`"it's ready"`、`"say \"hello\""`）；支持 Rhai 转义 `\\`、`\"`、`\'`、`\n`、`\r`、`\t`、`\xNN`、`\uNNNN`、`\UNNNNNNNN`。单引号表示 Rhai 字符字面量（如 `'a'`，在 `ScriptValue` 中映射为单字符字符串）。
- 变量：Rhai 标识符；使用 `let x = ...;` / `const x = ...;` 声明，`x = ...` 赋值。
- 注释：`//` 行注释与 `/* ... */` 块注释；未闭合块注释报解析错误。
- 支持 Rhai 标准语句/表达式，包括 `if`/`else` 表达式、`while`/`loop`/`for` 循环、`fn` 函数声明、数组、对象映射、字符串/数值及其标准方法。

### 语句与赋值

- 多条语句以 `;` 分隔；最后一条表达式/语句的值即脚本结果；空脚本/仅空白脚本报解析错误。
- `let x = expr` 创建变量；`x = expr`、`x += expr`、`x -= expr`、`x *= expr`、`x /= expr`、`x %= expr`、`x &= expr`、`x |= expr`、`x ^= expr` 更新已有变量（对未定义变量赋值报求值错误）。
- 脚本引用的已有变量（含黑板条目）会从 `ScriptEnv` 预加载；结果通过 `ScriptEnv::set` 写回（见“环境集成”）。
- 变量类型由环境强制：已有黑板条目保留原生 Rust 类型；不兼容写入报错且不覆盖。

### 内置函数

- Rhai 标准库可用（字符串/数组/映射方法、`print`、`debug`、`type_of` 等）。
- playact2 注册/保留以下带类型转换与检查的辅助函数：
  - `abs(x)`：对数值或数值字符串取绝对值；整数使用 `checked_abs`，`i64::MIN` 报溢出求值错误。
  - `min(a, b)` / `max(a, b)`：返回较小/较大值；两者均为整数时返回整数，否则返回浮点；NaN 参与比较报求值错误。
  - `int(x)`：`Int` 原样返回；`Double` 向零截断（必须有限且在 `i64` 范围内）；`String` 先解析整数，再尝试解析浮点后截断；失败报求值错误。
  - `double(x)`：`Int` 转 `f64`；`Double` 原样返回；`String` 解析为 `f64`；失败报求值错误。
  - `string(x)`：按最短通用浮点格式把任意 `ScriptValue` 转为字符串（`1e-05`、`0.0001`、`0`、`nan`、`inf`、`-inf`）。
- 未知函数名回退到环境：
  - `ScriptEnv::call_function(&mut self, name, args) -> Option<Result<ScriptValue, ScriptError>>`（默认返回 `None`）；内置函数名优先。
  - 共享函数表 `ScriptFunctions`：`new()`、`with_function(name, |&[ScriptValue]| ...)`、`contains`/`len`/`is_empty`/`call`（闭包需 `Fn + Send + Sync + 'static`；同名覆盖）；可通过 `BlackboardEnv::with_functions`、`ScriptNode`/`ScriptConditionNode`/`PreconditionNode`/`TestNode` 的 `.with_functions` 以及 `ScriptConditionCompilerWithEnums::with_functions` 绑定。
  - 未解析的函数调用返回带 Rhai “function not found” 消息的 `ScriptError::Eval`；环境函数返回的错误会作为 `ScriptError::Eval` 传播。

### Rhai 语义说明

- API 边界的数值模型为 `ScriptValue::{Int(i64), Double(f64), String(String)}`。Rhai 结果转换规则：`int` → `Int`、`float` → `Double`、`string` → `String`、`bool` → `Int(0/1)`、`char` → 单字符 `String`、`()`（例如末尾是赋值语句时的 unit）→ `Int(0)`；数组、映射及其他自定义值会以 `unsupported script value type` 拒绝。
- 算术遵循 Rhai 原生语义：整数 `/` 截断（`7 / 2 == 3`）；与浮点混算得到浮点；整数溢出与整数除零/取模零报求值错误；浮点运算遵循 IEEE（除零得到 `inf`/`nan`）。
- 字符串 `+` 执行拼接并格式化另一操作数（如 `"v" + 1.5` → `"v1.5"`）；算术/比较不做数值字符串转换（`"42" + 1` → `"421"`，`"3" * "4"` 报错）。
- 比较、逻辑运算（`&&`/`||` 短路且要求 `bool` 操作数）与优先级遵循 Rhai（`if cond { a } else { b }` 替代三元运算符；`..` 是 Rhai 的区间运算符）。黑板 `bool` 条目暴露为 `Int(0/1)`，因此在 Rhai 脚本中应与 `0`/`1` 比较（如 `if flag != 0 { ... }`）；`ScriptValue::truthy()` 仍将非零数值与非空字符串视为真。

## 环境集成

- `ScriptEnv` trait：`get(name) -> Result<Option<ScriptValue>, ScriptError>`、`set(name, &ScriptValue) -> Result<(), ScriptError>`，以及默认返回 `None` 的 `get_enum(name) -> Option<i64>` 与 `call_function(name, args)`。
- `Script::eval` 执行过程：
  1. 源码中引用的标识符会预加载到 Rhai `Scope`：优先使用 `env.get(name)` 的值，否则使用 `env.get_enum(name)` 提供的整数枚举常量；预加载集合之外的变量读取会通过同一环境惰性解析。
  2. 编译后的 Rhai AST 在该作用域上运行；未知函数回退到 `env.call_function`。
  3. 将最终作用域值与预加载值比较；新增或变化的变量按顺序通过 `env.set` 写回（包含用 `let` 声明的变量）。未变化的预加载值（含未被修改的枚举常量）不会写入。脚本求值中途出错时，错误前已完成的写入仍会尽力写回。
- `BlackboardEnv::new(&mut Blackboard)`：
  - 读取：`bool` → `Int(0/1)`，所有整数宽度 → `Int(i64)`（`u64` 超出 `i64` 范围报错），`f32`/`f64` → `Double`，`String` → `String`；自定义类型在被访问时报 `unsupported type` 错误。
  - 写入：保留已有条目原生类型（整数做范围检查；浮点接受 `Int`/`Double`；`bool` 仅接受 `Int(0)`/`Int(1)`；`String` 仅接受 `String`）；新条目按 `Int` → `i64`、`Double` → `f64`、`String` → `String` 创建；类型不兼容时报错且不覆盖。
  - 独立使用的 `BlackboardEnv::new(&mut Blackboard)` / `with_enums(&mut Blackboard, &ScriptEnums)` 会将每次成功写入记录为 `BlackboardChange::Written`，可通过 `take_changes()` 取出并清空（不发观察者事件）。脚本节点与条件 Guard/Hook 则通过 `BlackboardEnv::from_guard` / `with_enums_from_guard` 包装受控的 `BlackboardMut` 守卫；每次成功赋值都会按赋值顺序立即通过守卫发出 `ObserverEvent::BlackboardChanged`（不再求值后批量通知）。
- `ScriptEnums`：枚举常量表（`new()`、`with_enum(name, value)`、`insert`、`get`、`contains`、`len`、`is_empty`、`iter`）。`BlackboardEnv::with_enums(&mut Blackboard, &ScriptEnums)` 将常量作为整数脚本变量暴露；同名变量优先于枚举常量；未知标识符报求值错误。

## 限制与安全

- 源码静态上限：256 KiB；拒绝空脚本与未闭合块注释。
- Rhai 引擎限制：表达式深度 64/32（全局/函数）、调用层级 32、单次求值操作数 10,000、字符串长度 64 KiB、数组/映射条目 4,096、变量 256、脚本函数 64、模块导入 0。
- Rhai 解析器自身会检查字面量/转义/语法；深层嵌套、超大字符串字面量、超过操作上限的循环脚本分别返回 `ScriptError::Parse` 或 `ScriptError::Eval`，不会挂起或导致栈溢出。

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

- `Script::parse(source)` / `parse_script(source)`：编译脚本（可重复求值；保留 `Clone`/`Debug`）。
- `validate_script(source)`：仅编译不执行。
- `Script::eval(&mut dyn ScriptEnv)` / `eval_script(source, env)`：求值。
- `ScriptValue`：`truthy()`、`type_name()`、`as_i64()`、`as_f64()`、`as_str()`。
- `ScriptError::{Parse(String), Eval(String)}`，实现 `Display` / `std::error::Error`。

枚举示例：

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

## 节点

节点实现核心 `Node` / `NodeManifest` / `FromPortValues`：

| 节点 | 类型 | 端口 | 行为 |
|---|---|---|---|
| `ScriptNode`（`Script`） | Action | `code: String`（必填） | 执行脚本并返回 `Success`；错误转为 `NodeError`（`script error: ...`） |
| `ScriptConditionNode`（`ScriptCondition`） | Condition | `code: String`（必填） | 执行脚本并按 `ScriptValue::truthy()` 返回 `Success`/`Failure`；错误转为 `NodeError` |
| `PreconditionNode`（`Precondition`） | Decorator | `if: String`（必填）、`else: String`（默认 `FAILURE`） | 非续跑状态下只求值一次条件；为假返回 `else` 状态（`SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED`），为真 tick 子节点 |

`Precondition` 细节：
- 子节点返回 `Running` 后进入续跑状态：后续 tick 直接 tick 子节点，不再重新求值 `if`；子节点完成后下一次 tick 重新求值条件。
- `halt` 清除续跑状态并 halt 子节点。
- `if` 通过黑板环境求值，允许副作用（如 `counter += 1; counter > 1`）；求值错误返回 `NodeError`。
- `else` 仅接受 `SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED`（`IDLE` 与其他字符串在构建期报 `PortError::ParseFailed`）。

枚举表绑定：
- 三个节点均提供 `.with_enums(Arc<ScriptEnums>)`，tick 时使用受控守卫版本 `BlackboardEnv::with_enums_from_guard` 求值。
- `ScriptConditionCompilerWithEnums::new(Arc<ScriptEnums>)` 为前后置条件编译器提供枚举表（`ScriptConditionCompiler` 保持无枚举）。

注册与 XML 使用：

```rust
use playact2::Factory;
use playact2_script::{PreconditionNode, ScriptConditionNode, ScriptNode};

let mut factory = Factory::new();
factory.register_ports::<ScriptNode>()?;
factory.register_ports::<ScriptConditionNode>()?;
factory.register_ports::<PreconditionNode>()?;

// XML 节点（注册后即可使用；脚本使用 Rhai 语法）：
// <Script code="count += 1" />
// <ScriptCondition code="count &gt; 3" />
// <Precondition if="A == B" else="FAILURE"><Child/></Precondition>
```

`Script` 没有实现 `Default`（源码必须来自端口），因此使用 `register_ports`，不要使用 `register`。
XML 中的前置/后置条件属性（`_failureIf`、`_successIf`、`_skipIf`、`_while`、`_onlyIf`、`_onStart`、`_onSuccess`、`_onFailure`、`_onHalted`、`_post`）由 `ScriptConditionCompiler` 编译为 `Guard`/`Hook`：通过 `Factory::set_condition_compiler(Arc::new(ScriptConditionCompiler))` 注入，并使用 `XmlLoader::new().with_script_conditions()` 启用加载（默认仍拒绝以保持向后兼容）；详见 [前后置条件](conditions.zh-CN.md)。

### 便捷工厂扩展：`ScriptFactoryExt`

```rust
use std::sync::Arc;
use playact2::Factory;
use playact2_script::{ScriptEnums, ScriptFactoryExt};

let enums = Arc::new(ScriptEnums::new().with_enum("BLUE", 3).with_enum("DANGER", 2));
let mut factory = Factory::new();
factory.register_builtins()?;
factory.register_script_nodes(Some(Arc::clone(&enums)))?;      // 注册 Script/ScriptCondition/Precondition/TestNode 并共享枚举
factory.set_script_condition_compiler(Some(Arc::clone(&enums))); // XML 条件脚本使用同一枚举表
```

- `register_script_nodes(enums: Option<Arc<ScriptEnums>>)`：通过 `register_ports_builder` 注册四个节点（重名默认报错）；提供 `enums` 时所有节点通过 `.with_enums` 共享同一枚举表。
- `register_script_nodes_with_functions(enums, functions)`：同上，并可同时通过 `.with_functions` 共享 `ScriptFunctions`。
- `set_script_condition_compiler(enums: Option<Arc<ScriptEnums>>)`：`Some` 使用 `ScriptConditionCompilerWithEnums`，`None` 使用无枚举的 `ScriptConditionCompiler`。
- `set_script_condition_compiler_with_functions(enums, functions)`：可同时绑定共享 `ScriptFunctions`；无枚举但有函数时使用空枚举表。
- `load_test_node_substitutions_with_functions(json, enums, functions)`：加载 JSON 替换规则时为生成的 `TestNode` 同时共享枚举表与自定义函数表（`load_test_node_substitutions_with_enums` 等价于仅提供枚举）。
- 适用于从 XML/配置加载的 `<Script>`、`<ScriptCondition>`、`<Precondition>`、`<TestNode>` 与条件属性脚本。
- 以上辅助方法收到枚举表时（`register_script_nodes*`、`set_script_condition_compiler*`、`load_test_node_substitutions*`）也会通过 `Factory::set_enum_table` 存入工厂，使 `Switch2`..`Switch6` 能解析枚举名（`ScriptEnums` 实现了 `playact2::EnumTable`）。配合 `ScriptEnums` 使用 `Switch2`..`Switch6` 的 Rust/XML 示例见 [extra-control-nodes.zh-CN.md](extra-control-nodes.zh-CN.md#switch2--switch6)。

## 与上游 BehaviorTree.CPP 脚本的差异

- 脚本方言为 **Rhai**，而非上游 BehaviorTree.CPP 脚本语言：`let` 声明变量（无 `:=`）、字符串使用双引号、字符串拼接使用 `+`（无 `..`）、`if` 表达式替代 `?:`、链式比较使用 `&&`、`~` 按位取反不是合法 Rhai 语法，同时可通过 Rhai 使用循环、函数、数组/映射等能力。上游的 `@key` 根黑板标识符前缀可接受，在 playact2 单一共享（根）黑板上解析为普通键 `key`（字符串/字符字面量与注释内的 `@` 不改写）。
- `ScriptValue` 仍只暴露 `Int(i64)`/`Double(f64)`/`String(String)`；Rhai 布尔值与 `()` 映射为 `Int(0/1)`；没有 `Any` 类型擦除层。
- 内置辅助函数 `abs`/`min`/`max`/`int`/`double`/`string` 保留原有转换/格式化行为（含数值字符串参数），其余运算符与函数遵循 Rhai 语义。
- 脚本引用的变量会从环境预加载，求值后写回新增/变化的变量；`BlackboardEnv::set` 保留已有黑板条目类型。
- 枚举常量通过 `ScriptEnums` / `ScriptEnv::get_enum` 提供（变量优先）；枚举值为 `Int(i64)`，写入已有黑板条目时按现有条目类型写回，新条目按 `i64` 创建。
- 其余标识符遵循 Rhai 规则；`@key` 标识符在 Rhai 编译前改写为 `key`（`@` 后不是合法标识符时仍按 Rhai 规则报解析错误）。
- 本 crate 依赖 `rhai`；核心 `playact2` crate 仍不引入第三方依赖。脚本节点仍不自动注册到核心 `Factory::register_builtins`。

## 测试

```bash
cargo test -p playact2-script
```

覆盖 Rhai 字面量/语法/转义、`let` 声明与赋值、Rhai 语义（整数除法、溢出、字符串/数值运算、`if` 表达式、短路）、黑板环境预加载/写回与原生类型保留、枚举常量与变量遮蔽、内置辅助函数、`ScriptEnv::call_function` / `ScriptFunctions` 自定义函数扩展（环境、脚本节点、TestNode、条件编译器、`ScriptFactoryExt` 注册与 TestNode JSON 替换规则）、Rhai 表达式深度/字符串/操作数限制与栈安全、`Script`/`ScriptCondition` 节点执行与错误传播、`Precondition` manifest/端口校验/状态转换/副作用、`blackboard_events.rs` 观察者通知，以及 XML 枚举/条件端到端集成。
