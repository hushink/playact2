# 脚本表达式引擎（`playact2-script`）

[English](scripting.md) | 简体中文

可选的独立 crate，提供类 BehaviorTree.CPP v4 脚本语言的解析/求值能力，以及 `Script` / `ScriptCondition` 节点。
除核心 `playact2` 外无额外第三方依赖；核心库与运行时保持零依赖。

## 支持语法

### 字面量与变量

- 整数：十进制（`42`）、`0x`/`0X` 十六进制（`0X100`）；超出 `i64` 范围报解析错误。
- 浮点：`3.14`、`1.5e-3`、`3e2`；小数点后必须有数字（`65.` 非法），数字后不能紧跟标识字符（`3foo`/`0X100g` 非法）。
- 布尔：`true` → `Int(1)`，`false` → `Int(0)`（与上游一致，布尔以整数表示）。
- 字符串：单引号或双引号，内部可包含另一种引号（`'say "hello"'`、`"it's ready"`）；支持转义序列 `\\`、`\'`、`\"`、`\n`、`\r`、`\t`、`\0`、`\xNN`（两位十六进制码点）与 `\u{...}`（1..=6 位十六进制 Unicode 标量），未知/非法转义或末尾孤立反斜杠报解析错误。
- 变量：`[A-Za-z_][A-Za-z0-9_]*`，按名称在当前 `ScriptEnv` 中动态读写。
- 注释：`//` 到行尾/文末的行注释，以及 `/* ... */` 块注释（可跨行）；未闭合块注释报解析错误；注释可出现在任意 token 之间（如 `1/**/+2`）。

### 语句与赋值

- 多条语句以 `;` 分隔，允许尾随 `;`；空脚本报解析错误；最后一条语句的值即整个脚本的返回值。
- `x := expr`：创建或更新变量（`Create`）。
- `x = expr`：仅当变量已存在时赋值（`Set`），否则求值错误并提示使用 `:=`。
- `x += expr`、`x -= expr`、`x *= expr`、`x /= expr`、`x %= expr`、`x &= expr`、`x |= expr`、`x ^= expr`：要求变量已存在，运算后写回（`%=` 除零/溢出按求值错误处理；位运算复合赋值只接受整数）。
- 赋值是表达式（右结合），左值必须是标识符；`3.0 = 2.0`、`'hello' = 'world'` 报解析错误。
- 变量类型不可变：由 `ScriptEnv::set` 强制（黑板适配器保留已有黑板块目的原生类型）。

### 内置函数

- 函数调用语法：`name(arg1, arg2, ...)`；参数按左到右求值，允许嵌套调用与算术组合（如 `max(abs(-3), 2)`、`min(1,2)+3`）。
- `abs(x)`：数值（或数值字符串）取绝对值；整数使用 `checked_abs`，`i64::MIN` 溢出报求值错误。
- `min(a, b)` / `max(a, b)`：返回较小/较大值；两者均为整数时返回整数，否则返回浮点；NaN 参与比较报求值错误。
- `int(x)`：`Int` 原样返回；`Double` 向零截断并要求有限且在 `i64` 范围内；`String` 先尝试解析整数，再尝试解析浮点后截断，失败报求值错误。
- `double(x)`：`Int` 转 `f64`；`Double` 原样返回；`String` 解析为 `f64`，失败报求值错误。
- `string(x)`：按 `..` 相同的格式化规则转换任意值为字符串。
- 未知函数、参数个数不符（除零个参数外均要求固定 arity）、非法参数类型在求值时返回 `ScriptError::Eval`；缺少闭合括号或空参数尾随逗号等语法错误在解析时报错。
- 环境自定义函数：`ScriptEnv::call_function(&mut self, name, args) -> Option<Result<ScriptValue, ScriptError>>`（默认返回 `None`）；未知函数名会回退调用该环境方法，内置函数名始终优先（环境不能覆盖 `abs`/`min`/`max`/`int`/`double`/`string`）。
- 共享函数表 `ScriptFunctions`：`new()`、`with_function(name, |&[ScriptValue]| ...)`、`contains`/`len`/`is_empty`/`call`（同名注册覆盖旧函数，闭包需 `Fn + Send + Sync + 'static`）；`BlackboardEnv::with_functions(Arc<ScriptFunctions>)`、`ScriptNode`/`ScriptConditionNode`/`PreconditionNode`/`TestNode` 的 `.with_functions(Arc<ScriptFunctions>)` 以及 `ScriptConditionCompilerWithEnums::with_functions(Arc<ScriptFunctions>)` 均可绑定该表（条件编译器基类 `ScriptConditionCompiler` 无可变配置仍使用无函数环境）。

### 运算符优先级（高 → 低）

1. 字面量、变量、括号 `( ... )`
2. 一元 `-` `+` `!` `~`
3. `*` `/` `%`
4. `+` `-`（两个字符串时 `+` 表示拼接）
5. `..`（字符串拼接，格式化任意值）
6. `&`（位与）
7. `^` `|`（同优先级，左结合）
8. 比较 `==` `!=` `<` `<=` `>` `>=`（支持链式比较，如 `1 < x < 10`，逐对求值且全部成立时为 `1`）
9. `&&`（短路）
10. `||`（短路）
11. 三元 `cond ? a : b`（右结合）
12. 赋值 `:=` `=` `+=` `-=` `*=` `/=` `%=` `&=` `|=` `^=`

### 求值语义

- 数值模型：`ScriptValue::{Int(i64), Double(f64), String(String)}`。整数运算溢出（`+`/`-`/`*`/一元 `-`/`%`）返回求值错误；`/` 始终产生 `Double`（IEEE 浮点除法，除零得到 `inf`/`nan`）。
- 数值字符串转换：`+ - * / %` 与比较在操作数为字符串时尝试整体解析为数字（`'42' + 1` → `43`，`'2.5' + 1` → `3.5`，`'3' == 3` → `1`；`' 42'`、`'42abc'`、`'true'` 无法解析而报错）。两个字符串使用 `+` 时始终拼接；`'3' * '4'` 则按数字相乘。
- 位运算 `& | ^` 与一元按位取反 `~` 只接受 `Int`（字符串和浮点均报错；上游允许对整数值浮点取反，本实现按类型严格拒绝）。
- 比较：双方均可转数字时按数值比较（整数对整数精确相等，涉及浮点时 `==`/`!=` 使用 `f32::EPSILON` 容差，与上游 `IsSame` 一致）；否则双方均为字符串时按字典序比较；类型不兼容时 `==`/`!=` 返回 `0`/`1`，顺序比较报错。链式比较 `a < b <= c` 等价于各相邻对同时成立，任一对不成立即返回 `0`。
- 真值：非零整数、非零浮点、非空字符串为真；`&&`/`||` 短路并返回 `Int(0/1)`；`!` 返回 `Int(0/1)`。
- `..` 格式化：整数十进制；浮点使用最短往返表示（指数超出 `[-4, 16)` 时使用科学计数法并至少两位指数，如 `1e-05`、`2.5e+16`；其余用小数形式，整数值不写 `.0`），`-0.0` 输出 `0`，`NaN`/无穷输出 `nan`/`inf`/`-inf`；字符串原样输出。
- 复杂度限制：嵌套深度上限 **128**（括号/一元前缀/三元/赋值链），运算符数上限 **256**（二元/三元/赋值）。超过时返回解析错误，避免栈溢出。
  - 说明：上游深度上限为 256；这里的递归下降解析在多层括号下栈帧较多，为保证 Windows 默认栈与 debug 构建安全下调为 128。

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

- `Script::parse(source)` / `parse_script(source)`：编译脚本（可重复求值）。
- `validate_script(source)`：仅校验语法。
- `Script::eval(&mut dyn ScriptEnv)` / `eval_script(source, env)`：求值。
- `ScriptEnv` trait：`get(name) -> Result<Option<ScriptValue>, ScriptError>`、`set(name, &ScriptValue) -> Result<(), ScriptError>`、默认返回 `None` 的 `get_enum(name) -> Option<i64>` 与 `call_function(name, args)`，可接入任意自定义容器与函数扩展。
- `BlackboardEnv::new(&mut Blackboard)`：
  - 读取：`bool` → `Int(0/1)`，所有整数宽度 → `Int(i64)`（`u64` 超出 `i64` 范围报错），`f32`/`f64` → `Double`，`String` → `String`；自定义类型报 “unsupported type” 错误。
  - 写入：保留已有条目原生类型（整数做范围检查；浮点接受 `Int`/`Double`；`bool` 仅接受 `Int(0)`/`Int(1)`；`String` 仅接受 `String`）；新变量按 `Int` → `i64`、`Double` → `f64`、`String` → `String` 创建；类型不兼容时报错且不覆盖。
  - 每次成功写入记录一条 `BlackboardChange::Written`，可通过 `take_changes()` 取出并清空；`Script`/`ScriptCondition`/`Precondition`/`TestNode` 节点与条件脚本 Guard/Hook 求值后会把记录到的变更以 `ObserverEvent::BlackboardChanged` 通知观察者（包括脚本中途报错前已发生的写入）。
- `ScriptEnums`：脚本枚举常量表（`new()`、`with_enum(name, value)`、`insert`、`get`、`contains`、`len`、`is_empty`、`iter`）。
  - `BlackboardEnv::with_enums(&mut Blackboard, &ScriptEnums)` 或任意 `ScriptEnv` 实现 `get_enum` 后，脚本中未绑定为变量的标识符会回退查找枚举常量并求值为 `Int(value)`；变量优先于枚举（同名变量遮蔽枚举）。
  - 未知标识符（既非变量也非枚举）仍报求值错误。
- `ScriptValue`：`truthy()`、`type_name()`、`as_i64()`、`as_f64()`、`as_str()`。
- `ScriptError::{Parse(String), Eval(String)}`，实现 `Display` / `std::error::Error`。

枚举示例：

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

## 节点

三个节点实现核心 `Node` / `NodeManifest` / `FromPortValues`：

| 节点 | 类型 | 端口 | 行为 |
|---|---|---|---|
| `ScriptNode`（`Script`） | Action | `code: String`（必填） | 执行脚本，成功返回 `Success`；求值错误返回 `NodeError`（`script error: ...`） |
| `ScriptConditionNode`（`ScriptCondition`） | Condition | `code: String`（必填） | 执行脚本，按结果真值返回 `Success`/`Failure`；求值错误返回 `NodeError` |
| `PreconditionNode`（`Precondition`） | Decorator | `if: String`（必填）、`else: String`（默认 `FAILURE`） | 只在子节点未续跑时求值一次条件；为假返回 `else` 状态（`SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED`），为真 tick 子节点 |

`Precondition` 细节：
- 子节点返回 `Running` 后进入续跑状态：后续 tick 直接 tick 子节点，不再重新求值 `if`；子节点完成后下一次 tick 才重新求值条件。
- `halt` 清除续跑状态并 halt 子节点。
- `if` 脚本通过黑板环境求值，因此允许带副作用的表达式（如 `counter += 1; counter > 1`）；求值错误返回 `NodeError`。
- `else` 仅接受 `SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED`（`IDLE` 与其他字符串在构建期报 `PortError::ParseFailed`）。

枚举表绑定：
- 三个节点均提供 `.with_enums(Arc<ScriptEnums>)` 构建方法，之后节点 tick 时使用 `BlackboardEnv::with_enums` 求值。
- `ScriptConditionCompilerWithEnums::new(Arc<ScriptEnums>)` 为前后置条件脚本编译器提供枚举表（`ScriptConditionCompiler` 保持无枚举）。

注册与 XML 使用：

```rust
use playact2::Factory;
use playact2_script::{PreconditionNode, ScriptConditionNode, ScriptNode};

let mut factory = Factory::new();
factory.register_ports::<ScriptNode>()?;
factory.register_ports::<ScriptConditionNode>()?;
factory.register_ports::<PreconditionNode>()?;

// XML 节点（工厂注册后即可通过加载器实例化）：
// <Script code="count += 1" />
// <ScriptCondition code="count &gt; 3" />
// <Precondition if="A == B" else="FAILURE"><Child/></Precondition>
```

`Script` 没有实现 `Default`（源码必须来自端口），因此使用 `register_ports`，不要使用 `register`。
XML 中的前置/后置条件属性（`_failureIf`、`_successIf`、`_skipIf`、`_while`、`_onlyIf`、`_onStart`、`_onSuccess`、`_onFailure`、`_onHalted`、`_post`）
由 `ScriptConditionCompiler` 编译为 `Guard`/`Hook`：通过 `Factory::set_condition_compiler(Arc::new(ScriptConditionCompiler))` 注入，
并使用 `XmlLoader::new().with_script_conditions()` 启用加载（默认仍拒绝以保持向后兼容）；详见 [前后置条件](conditions.zh-CN.md)。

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

- `register_script_nodes(enums: Option<Arc<ScriptEnums>>)`：通过 `register_ports_builder` 注册四个节点（重名默认报错）；
  提供 `enums` 时所有节点通过 `.with_enums` 共享同一枚举表。
- `register_script_nodes_with_functions(enums, functions)`：同上，并可同时通过 `.with_functions` 共享 `ScriptFunctions`。
- `set_script_condition_compiler(enums: Option<Arc<ScriptEnums>>)`：`Some` 使用 `ScriptConditionCompilerWithEnums`，
  `None` 使用无枚举的 `ScriptConditionCompiler`。
- `set_script_condition_compiler_with_functions(enums, functions)`：可同时绑定共享 `ScriptFunctions`；
  无枚举但有函数时使用空枚举表的 `ScriptConditionCompilerWithEnums`。
- `load_test_node_substitutions_with_functions(json, enums, functions)`：加载 JSON 替换规则时为生成的 `TestNode`
  同时共享枚举表与自定义函数表（`load_test_node_substitutions_with_enums` 等价于仅提供枚举）。
- 适用于从 XML/配置加载的 `<Script>`、`<ScriptCondition>`、`<Precondition>`、`<TestNode>` 与条件属性脚本检索同一批枚举常量/自定义函数。
- 以上辅助方法收到枚举表时（`register_script_nodes*`、`set_script_condition_compiler*`、`load_test_node_substitutions*`）也会通过
  `Factory::set_enum_table` 存入工厂，使 `Switch2`..`Switch6` 能解析枚举名（`ScriptEnums` 实现了 `playact2::EnumTable`）。

## 与上游 BehaviorTree.CPP 脚本的差异

- 布尔固定以 `Int(0/1)` 表示，没有独立的 `Any` 类型擦除层。
- 支持内置函数调用（`abs`/`min`/`max`/`int`/`double`/`string`）与通过 `ScriptEnv::call_function` 提供宿主自定义函数；不支持脚本内函数声明、类型声明等高级语法，只支持上述表达式子集（含 `//` 与 `/* ... */` 注释）。
- 标识符与上游一致：起始字符可为字母、下划线或 `@`（后续字符为字母/数字/下划线），标识符文本包含 `@`（如 `@value` 作为完整变量名查找/写入黑板）。
- 枚举常量表通过 `ScriptEnums` / `ScriptEnv::get_enum` 提供（变量优先于枚举）；注意枚举值返回 `Int(i64)`，写入已存在的 `i32`/`bool` 黑板条目时按现有条目类型写回，新条目按 `i64` 创建（与上游 C++ `int` 不同）。
- 字符串支持常见反斜杠转义序列（`\\ \' \" \n \r \t \0`、`\xNN` 与 `\u{...}`），也仍可用另一种引号嵌入（与上游测试用法一致）。
- `+` 的字符串规则收敛为：双方均为字符串时拼接，否则按数值转换（含数值字符串）。
- 变量类型不可变由环境强制，而不是依赖上游 `Any` 转换细节；写入黑板时保留已有条目的原生 Rust 类型。
- 优先级：位运算 `&` / `^` / `|` 与比较的绑定关系、`^` 与 `|` 同级左结合均与上游一致；`..` 仍比 `+`/`-` 低一级（上游同级），以保持既有契约测试 `'v' .. 1 + 1 == 'v2'`。
- 复杂度限制：深度 128、运算符 256（上游两者均约 256）。
- 不自动注册到核心 `Factory::register_builtins`；按需在独立 crate 中注册。

## 测试

```bash
cargo test -p playact2-script
```

覆盖字面量/非法字面量、字符串转义（含 `\xNN` / `\u{...}`）、赋值与类型不可变、`//`/`/* ... */` 注释与 `%=`/`&=`/`|=`/`^=` 复合赋值、内置函数（`abs`/`min`/`max`/`int`/`double`/`string` 与错误/解析错误）与 `ScriptEnv::call_function` / `ScriptFunctions` 自定义函数扩展（环境、脚本节点、TestNode、条件编译器、`ScriptFactoryExt` 注册与 TestNode JSON 替换规则）、算术/优先级（含位运算与比较、逻辑/算术结合性）/溢出/数值字符串转换、位运算、比较（含浮点容差与链式比较）、
逻辑短路、三元、按位取反 `~`、`..` 格式化（含科学计数法）、深度与运算符限制、上游兼容回归（结合性、负数比较、换行、词法边界、大输入不崩溃）、
顶层 API、`BlackboardEnv` 类型映射与错误，`Script`/`ScriptCondition` 节点在树中的执行与错误传播，
以及 `Precondition` 的 manifest/端口校验、`else` 状态、续跑期间不重算条件、完成后重算、halt 清理与黑板副作用；
`blackboard_events.rs`（4 个测试）：`Script`/`ScriptCondition`/`Precondition`/`TestNode` 脚本写入发出 `BlackboardChanged` 事件（含保留已有条目类型）与 `BlackboardEnv::take_changes`；
`at_identifiers.rs`（2 个测试）：`@` 前缀标识符解析、求值/黑板写入使用完整名称，未找到时返回求值错误；
`ScriptEnums` 枚举常量求值/赋值类型保留/变量遮蔽/未知标识符、脚本节点与 `Precondition` 的 `.with_enums`、带枚举表的条件编译器、
`ScriptFactoryExt` 批量注册与条件编译器切换（`playact2-xml` 侧另有 XML 节点/条件共享枚举的端到端测试 `tests/xml_enums.rs`）。
