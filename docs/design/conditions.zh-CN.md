# 前后置条件（脚本属性 + Guard/Hook 编译）

[English](conditions.md) | 简体中文

在核心 `Guard`/`Hook` 抽象之上补齐上游 BehaviorTree.CPP v4 的 XML 前后置条件语义：
`_failureIf`、`_successIf`、`_skipIf`、`_while`、`_onlyIf`、`_onStart` 与
`_onSuccess`、`_onFailure`、`_onHalted`、`_post`。核心保持零脚本依赖，实际脚本求值由
`playact2-script::ScriptConditionCompiler` 注入。

## 核心抽象增强（`playact2`）

- **`GuardOutcome::Success`**：新增短路结果；守卫返回 `Success` 时节点不 tick，直接以 `Success` 完成。
- **`GuardScope`** 与 `Guard::scope()`（默认 `GuardScope::Always`）：
  - `Always`：每次 tick 求值（含节点处于 `Running` 时）；对应 `_while`。
  - `ActivationOnly`：仅当节点不处于 `Running` 时求值（每次激活一次）；对应 `_failureIf`/`_successIf`/`_skipIf`/`_onlyIf`/`_onStart`。
- **`ConditionCompiler`** trait（`Send + Sync`）：
  ```rust
  pub trait ConditionCompiler: Send + Sync {
      fn compile_precondition(&self, kind: PreconditionKind, script: &str) -> Result<Box<dyn Guard>, Error>;
      fn compile_postcondition(&self, kind: PostconditionKind, script: &str) -> Result<Box<dyn Hook>, Error>;
  }
  ```
- **`PreconditionKind`**（`FailureIf`, `SuccessIf`, `SkipIf`, `While`, `OnlyIf`, `OnStart`）与
  **`PostconditionKind`**（`OnSuccess`, `OnFailure`, `OnHalted`, `Post`）：提供 `ALL`（规范顺序）、
  `attribute_name()`（`_failureIf` 等）与 `from_attribute_name`；`is_condition_attribute(name)` 判断保留名。
- **保留属性在 `NodeDef` 中的表示**：不新增 `NodeDef` 字段以保持现有 IR 与测试兼容；
  脚本属性以 `PortValueDef { port: "_failureIf", value: "<script>" }` 形式存放于 `NodeDef.ports`。
- **`Factory::set_condition_compiler(Arc<dyn ConditionCompiler>)`** + `build_definition`：
  - 从节点 `ports` 中剥离所有保留属性（不传给节点 manifest 校验）；
  - 若存在保留属性但未设置编译器：返回 `LoaderError`（提示调用 `set_condition_compiler`）；
  - 按 `PreconditionKind::ALL` / `PostconditionKind::ALL` 规范顺序编译并依次附加 guard / hook；
  - 编译错误直接传播；普通端口仍按 manifest 校验。
- **引擎短路与后置 Hook**：
  - guard 返回 `Failure` / `Success` 时视为节点完成：先（若节点原本 `Running`，如 `_while` 触发）halt 节点并执行 `after_halt` hooks；随后执行 `after_tick` hooks（状态为对应 `Failure`/`Success`）；最后更新节点状态。
  - guard 返回 `Skip` 时不执行 `after_tick` hooks（对应上游 `_skipIf` 不触发 `_onSuccess`/`_onFailure`/`_post`）。
  - 正常 tick 路径不变：先 `before_tick`，再节点 `tick`，再 `after_tick`，最后更新状态。
  - halt 路径（含 `_while` 运行中触发）执行 `after_halt` hooks。

## 脚本条件编译器（`playact2-script`）

```rust
use std::sync::Arc;
use playact2::Factory;
use playact2_script::ScriptConditionCompiler;

let mut factory = Factory::new();
factory.register_builtins()?;
factory.set_condition_compiler(Arc::new(ScriptConditionCompiler));
```

脚本使用原生 Rhai 语法（见 [scripting.zh-CN.md](scripting.zh-CN.md)），在编译期解析（错误映射为 `PortError::ParseFailed { port: "_failureIf" 等, .. }`），求值时通过
`BlackboardEnv` 访问黑板并支持副作用。

| 属性 | GuardScope | 行为 |
|---|---|---|
| `_failureIf` | ActivationOnly | 脚本真值 → `Failure`，否则继续 |
| `_successIf` | ActivationOnly | 脚本真值 → `Success`，否则继续 |
| `_skipIf` | ActivationOnly | 脚本真值 → `Skip`，否则继续 |
| `_while` | Always | 脚本假值 → `Skip`（运行中触发引擎先 halt 节点并运行 `_onHalted`），否则继续 |
| `_onlyIf` | ActivationOnly | 脚本假值 → `Skip`，否则继续 |
| `_onStart` | ActivationOnly | 求值脚本（副作用）后继续；位于所有其他前置条件之后，只有未被短路时才执行 |

| 后置属性 | Hook 时机 | 行为 |
|---|---|---|
| `_onSuccess` | `after_tick` + `status == Success` | 执行脚本 |
| `_onFailure` | `after_tick` + `status == Failure` | 执行脚本 |
| `_onHalted` | `after_halt` | 执行脚本（含 `_while` 触发 halt） |
| `_post` | `after_tick` + `status == Success 或 Failure` | 在 `_onSuccess`/`_onFailure` 之后执行；halt 时不执行 |

求值错误返回 `NodeError`（`script error: ...`），由引擎附加节点路径并发出 `NodeError` 事件。
多个前置条件按规范顺序求值，首个短路结果生效；`_onSuccess`/`_onFailure` 先于 `_post`。

### 代码层生命周期钩子映射

核心有意保持 `Guard` / `Hook` 正交原语，不在 `Node` 或 `HookFn` 上为每个上游回调增加同名方法。等价写法如下：

- `onStart` → `guard_fn(GuardScope::ActivationOnly, ...)` 返回 `GuardOutcome::Continue`（每次激活在更早的 guard 通过后执行一次，位于 `before_tick`/`tick` 之前）。脚本：`_onStart`。
- `onRunning`（每 tick 返回 `Running` 后）→ `Hook::after_tick` 匹配 `status == Status::Running`。
- `onRunning`（每 tick 持续检查）→ `guard_fn(GuardScope::Always, ...)`。脚本：`_while`。
- 进入 `Running` 状态 → `Tree::subscribe_status_change` 或 `ObserverEvent::NodeStateChanged`。
- `onSuccess` / `onFailure` → `Hook::after_tick` 匹配 `Status::Success` / `Status::Failure`（包含 guard 短路）。脚本：`_onSuccess` / `_onFailure` / `_post`。
- `onHalted` → `Hook::after_halt`。脚本：`_onHalted`。

完整示例与执行顺序见[使用指南 5.3 节](../usage.zh-CN.md#53-运行期-guard--hook)。

### `<Precondition>` 装饰器

`playact2_script::PreconditionNode` 对齐上游 `ScriptPrecondition`（`script_precondition.h`）：

- 激活时（子节点未处于 `Running`）求值 `if` 脚本，为真则 tick 子节点，为假则返回 `else`
  状态（默认 `FAILURE`，支持 `SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED`）；
- 子节点返回 `Running` 后后续 tick 直接续跑子节点，不再重新求值 `if`；
- 子节点完成（`Success`/`Failure`/`Skipped`）或出错后复位激活状态，下一次 tick 重新求值条件；
  子节点完成时执行 `halt_child` 复位，对齐上游 `resetChild()`；
- `if` 与 `else` 端口支持 `{key}` 黑板指针：指针指向的脚本字符串/状态字符串每 tick 读取，
  脚本内容变化时重新解析并缓存；`else` 为字符串状态名（`SUCCESS` 等）；
- Rust 构建器提供 `with_condition_key(key)` / `with_else_key(key)`，与 XML 指针等价；
- 字面量 `if` 脚本在构建期解析（错误类型 `PortError::ParseFailed`）；动态脚本在 tick 期解析，
  解析/求值错误转为 `NodeError`；`halt` 清除运行中续跑状态。

XML vs Rust 对照示例（完整版见 [`docs/usage.md`](../usage.zh-CN.md) 第 12.4 节）：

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
            .with_guard(Box::new(BatteryGuard { threshold: 20 }))   // 对应 _while
            .with_hook(Box::new(RecordOnHalt::new("status", "interrupted")))), // 对应 _onHalted
)?;
```

### 与上游 v4.11.2 对齐核对

对照上游 `include/behaviortree_cpp/tree_node.h`、`src/tree_node.cpp`、
`include/behaviortree_cpp/decorators/script_precondition.h` 与
`tests/gtest_preconditions.cpp`、`tests/gtest_postconditions.cpp`：

| 项目 | 上游行为 | playact2 |
|---|---|---|
| 前置条件顺序 | `_failureIf` → `_successIf` → `_skipIf` → `_while` → `_onlyIf` → `_onStart` | 一致（`PreconditionKind::ALL`） |
| 激活型条件作用域 | `_failureIf`/`_successIf`/`_skipIf`/`_onlyIf`/`_onStart` 仅激活时一次 | 一致（`GuardScope::ActivationOnly`） |
| `_while` | IDLE/运行中均求值；运行中为假时 halt 并返回 `SKIPPED`，触发 `_onHalted` | 一致（`GuardScope::Always` + halt hooks） |
| 短路结果与后置 | `Failure`/`Success` 短路会执行 `_onFailure`/`_onSuccess` 与 `_post`；`Skipped` 不执行 | 一致 |
| `_onStart` | 位于所有前置条件之后，仅未被短路时执行副作用一次 | 一致 |
| 后置执行顺序 | 完成态先 `_onSuccess` 或 `_onFailure`，再 `_post`；halt 时仅 `_onHalted` | 一致 |
| `Precondition` 装饰器 | 运行中不重算条件；完成后 `resetChild()`；支持 `if`/`else` 端口 | 一致（含 `{key}` 黑板指针与子节点复位） |
| 跳过状态表示 | 跳过时保留节点内部 `IDLE`，向父节点返回 `SKIPPED` | playact2 引擎状态记录为 `NodeState::Skipped`（`Status`/`NodeState` 分离的有意改进） |
| 非 Running 重复 tick | 仅 `IDLE`/`SKIPPED` 重新求值条件 | playact2 对任意非 `Running` 状态的新一次 tick 视为新激活动作，重新求值激活型条件（既有测试约束） |
| 后置枚举声明顺序 | `PostCond`: `_onHalted`, `_onFailure`, `_onSuccess`, `_post` | `PostconditionKind::ALL`: `_onSuccess`, `_onFailure`, `_onHalted`, `_post`（XML/配置规范存储顺序，执行语义一致） |
| `ThreadedAction` | 绕过前后置条件 | 异步执行器节点同样统一执行 guard/hook（有意改进，见下） |
| XML 默认行为 | 默认识别条件属性 | 默认拒绝，需 `with_script_conditions()` 显式启用（向后兼容） |

上游文档 `docs/pre_postconditions.md` 表格把 `_post` 描述为“SUCCESS, FAILURE, or HALTED”，
但上游源码 `TreeNode::checkPostConditions` 仅在 `isStatusCompleted`（SUCCESS/FAILURE）时执行
`ALWAYS`（`_post`），halt 路径执行 `ON_HALTED`；playact2 与上游源码及 `gtest_postconditions.cpp`
（Issue601）保持一致。

## XML 接入（opt-in）

为避免破坏 v1 默认行为（现有测试要求默认拒绝 `_failureIf` 并报 `not supported`），`XmlLoader` 提供显式开关：

```rust
let def = XmlLoader::new().with_script_conditions().load(xml)?;
```

- **默认（未调用 `with_script_conditions`）**：所有 `_` 前缀保留属性（除 `_autoremap`）继续报错。
- **启用后**：
  - 允许已知条件属性并存入节点 `ports`（普通端口保持原顺序，条件属性按 `PreconditionKind::ALL` 后接 `PostconditionKind::ALL` 的规范顺序追加）；
  - 未知 `_` 前缀属性仍报 `not supported`；
  - `<SubTree>` 上的条件属性保留在展开后的 `SubTree` 包装节点 `ports`（`ID` 之后），不参与子树端口重映射；子树内部节点上的条件属性照常保存，其中的裸键按子树 `{port}` 指针重映射重写（字面量重映射不重写）；
  - `XmlWriter` 原样写出节点 `ports` 中的条件属性（属性值转义），并在 `<SubTree .../>` 上保留除 `ID` 外的附加属性（条件属性），往返加载可还原。

## 与上游差异

- 前后置条件脚本通过可插拔 `ConditionCompiler` 接入，核心库不依赖脚本引擎；不配置编译器时带条件属性的定义无法实例化。
- 条件属性以保留端口名存于 `NodeDef.ports`，未新增 `NodeDef` 字段（避免破坏现有 IR 构造代码）。
- XML 加载默认仍拒绝条件属性，需显式 `with_script_conditions()` 启用（保持向后兼容）。
- 上游 `ThreadedAction` 会绕过前后置条件；本引擎对所有节点统一执行 guard/hook（异步执行器节点同样受控）。
- `_description`/`_fullpath`/`_uid` 元数据属性由 XML 加载器接受并忽略（不进入条件/端口）；其他未知 `_` 属性仍报错；`<SubTree>` 上的条件脚本不进行子树端口名重映射（在共享黑板上按原脚本求值）。
- 上游守卫短路 `Success`/`Failure` 也执行后置脚本；本实现保持一致；`_skipIf`/`_onlyIf` 的 `Skipped` 不执行后置脚本。
- 跳过状态记录为 `NodeState::Skipped`（上游内部保留 `IDLE` 仅向父节点返回 `SKIPPED`）；行为树控制节点与观察者可见该状态。
- 非 `Running` 状态的新 tick 在 playact2 中视为新激活（含节点上一 tick 已返回 `Success`/`Failure` 后直接再次 tick），激活型条件会重新求值；控制节点在完成时会复位子节点，因此与上游常规树执行一致。
- `PostconditionKind::ALL` 的存储顺序为 `_onSuccess`, `_onFailure`, `_onHalted`, `_post`（与既有测试契约一致）；执行时仍在完成态先 `_onSuccess`/`_onFailure` 再 `_post`，halt 时仅 `_onHalted`。

## 测试

- `crates/playact2/tests/conditions_core.rs`（6 个）：条件种类与属性名映射、`GuardScope` 激活/每次求值语义与默认值、`GuardOutcome::Success`/`Failure`/`Skip` 的短路与 `after_tick` hook 行为、`Factory` 规范顺序编译提取保留属性、缺失编译器与编译错误传播、普通未知端口仍报错。
- `crates/playact2-script/tests/conditions.rs`（12 个）：`_failureIf`/`_successIf` 短路与 `_onFailure`/`_onSuccess`/`_post` 脚本、`_skipIf`/`_onlyIf` 不触发后置、规范求值顺序、`_onStart` 仅激活一次且被短路时跳过、激活型条件运行中不重算、`_while` 运行中 halt 并执行 `_onHalted`、空闲 `_while` 不触发 `_onHalted`、`_post` 不在 halt 执行、脚本解析/求值错误、编译器错误类型。
- `crates/playact2-script/tests/precondition_alignment.rs`（3 个）：`Precondition` 子节点完成后复位、`if` 黑板脚本指针（含脚本变化重解析）、`else` 黑板状态指针。
- `crates/playact2-xml/tests/xml_conditions.rs`（5 个）：默认拒绝与 opt-in 解析规范顺序、未知保留属性仍拒绝、`<SubTree>` 包装节点条件保留与端口重映射隔离、写出转义与往返、`XmlLoader + ScriptConditionCompiler + Factory` 端到端执行。
