# playact2

playact2 是面向 Rust 开发者的类型安全行为树引擎库，借鉴 BehaviorTree.CPP v4 的运行语义，并提供可选的 XML、配置、脚本、监控、日志、指标、可视化与测试 crate。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2.svg)](https://crates.io/crates/playact2)
[![docs.rs](https://docs.rs/playact2/badge.svg)](https://docs.rs/playact2)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

[English](README.md) | 简体中文

## 快速开始

前置条件：Rust 1.95 或更新版本（edition 2024）。

从 crates.io 引入核心 crate：

```bash
cargo add playact2
```

将以下程序保存为 `src/main.rs`：

```rust
use playact2::*;

#[derive(BTNode)]
#[node(name = "MoveTo", kind = "action")]
struct MoveTo {
    #[port(input)]
    target: Input<u32>,
    #[port(output)]
    done: Output<bool>,
}

impl Node for MoveTo {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let target = self.target.get(ctx)?;
        self.done.set(ctx, target > 0)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

fn main() -> Result<(), Error> {
    let mut tree = TreeBuilder::new().build(
        seq()
            .named("root")
            .child(node(MoveTo::default()).named("move"))
            .child(always_success().named("done")),
    )?;
    tree.blackboard_mut().set(&Key::<u32>::new("target"), 5)?;

    let state = tree.tick_once()?;
    println!("tick result: {state:?}");
    println!(
        "done = {:?}",
        tree.blackboard().get(&Key::<bool>::new("done"))?
    );
    Ok(())
}
```

运行 `cargo run`，预期输出：

```text
tick result: Success
done = Some(true)
```

同一程序也以 `quick_start` 示例随仓库提供；在仓库根目录可直接运行 `cargo run -p playact2 --example quick_start`。完整用法见[使用指南](docs/usage.zh-CN.md)。

## 特性

- **类型安全建模** — `Key<T>` 类型化黑板键、`Input<T>` / `Output<T>` / `InOut<T>` 强类型端口、带编译期端口校验的 `#[derive(BTNode)]`，以及返回结果 `Status` 与运行态 `NodeState` 分离。核心运行时默认无第三方依赖（除 `playact2-macros` 的 proc-macro 构建依赖外）；可选 `serde` 特性为状态与元数据枚举派生序列化。
- **完整的运行时与节点库** — 内置组合、装饰、循环、队列、黑板、异步与子树节点；可注入 `Clock`（`ManualClock`）、`Executor`（`ManualExecutor`）与 `Observer`；`BlackboardMut` 守卫在每次成功写入时恰好发出一次 `BlackboardChanged` 事件；支持运行期 Guard/Hook、订阅、快照与备份恢复、可中断 sleep/wakeup、闭包节点以及异步/`Future` 适配器。`AsyncNodeAdapter` 将决策与长时执行分离，支持协作式取消与抢占；[`playact2-tokio`](crates/playact2-tokio/README.zh-CN.md) 提供安全的 tokio 桥接节点。
- **BehaviorTree.CPP v4 互操作** — [`playact2-xml`](crates/playact2-xml/README.zh-CN.md) 读写 BT.CPP v4 兼容 XML（命名空间、`<include>`、子树端口重映射、`verify_xml`、XSD/Schematron 生成）；[`playact2-config`](crates/playact2-config/README.zh-CN.md) 加载 JSON、YAML、TOML 与 RON 树定义；[`playact2-script`](crates/playact2-script/README.zh-CN.md) 提供基于 Rhai 的脚本表达式、条件与动作节点。
- **实时监控与可视化** — [`playact2-monitor`](crates/playact2-monitor/README.zh-CN.md) 实现 WebSocket + JSON 协议（`protocol_version = 1`，不兼容 Groot2），支持树/黑板观测、断点、在线编辑、在线整树替换，以及事件/审计录制与回放，并提供可选 TLS/mTLS 与鉴权；[`playact2-visualizer`](crates/playact2-visualizer/README.zh-CN.md) 可将实时树渲染到终端、交互式 HTML 文件或浏览器（WebSocket）；[`playact2-visualizer-multi`](crates/playact2-visualizer-multi/README.zh-CN.md) 在单个浏览器页面中展示多个树实例并支持实例切换。
- **日志、指标与追踪** — [`playact2-logger`](crates/playact2-logger/README.zh-CN.md) 提供 JSON Lines 日志与离线回放、`StatisticsObserver`、`StdCoutLogger`、`MinitraceLogger`、`FileLogger2`（`.btlog`）以及 `sqlite` 特性下的 `SqliteLogger`；[`playact2-metrics`](crates/playact2-metrics/README.zh-CN.md) 导出 Prometheus 风格计数与 tick 耗时直方图；[`playact2-tracing`](crates/playact2-tracing/README.zh-CN.md) 发出 `tracing` span 与事件；[`playact2-graphviz`](crates/playact2-graphviz/README.zh-CN.md) 导出 DOT 图。
- **工具与测试** — [`playact2-lint`](crates/playact2-lint/README.zh-CN.md) 以规则 ID、严重级别、源码位置与 CLI 检查 XML；[`playact2-testkit`](crates/playact2-testkit/README.zh-CN.md) 提供确定性 `TestTree`（手动时钟/执行器、脚本化状态节点与断言）；[`playact2-watch`](crates/playact2-watch/README.zh-CN.md) 轮询 XML/配置文件以支持热重载；`playact2-config` 的 `schema` 特性可导出树配置与类型化黑板 JSON 的 Draft 2020-12 JSON Schema。

## Workspace crate

所有 workspace crate 均已发布到 crates.io。每个 crate 的 README 覆盖其安装、用法、配置与 API。

| Crate | 职责 |
|---|---|
| [`playact2`](crates/playact2/README.zh-CN.md) | 核心 `api` 契约、运行时、内置节点与 `BTNode` 宏重导出 |
| [`playact2-macros`](crates/playact2-macros/README.zh-CN.md) | `#[derive(BTNode)]` 过程宏 |
| [`playact2-xml`](crates/playact2-xml/README.zh-CN.md) | BT.CPP v4 兼容 XML 加载器与写出器 |
| [`playact2-config`](crates/playact2-config/README.zh-CN.md) | JSON / YAML / TOML / RON 树定义加载与写出（可选 `schema` JSON Schema 导出） |
| [`playact2-script`](crates/playact2-script/README.zh-CN.md) | 基于 Rhai 的脚本表达式引擎、脚本节点与前后置条件编译 |
| [`playact2-monitor`](crates/playact2-monitor/README.zh-CN.md) | WebSocket + JSON 监控协议（观测、交互控制、审计回放） |
| [`playact2-tokio`](crates/playact2-tokio/README.zh-CN.md) | 可选 tokio 桥接节点（显式 `Handle`、generation 防旧结果进度、取消） |
| [`playact2-runtime-xml`](crates/playact2-runtime-xml/README.zh-CN.md) | 运行时树实时 XML 观察者（`render_xml`）与可加载定义导出 |
| [`playact2-logger`](crates/playact2-logger/README.zh-CN.md) | 事件日志、审计、统计与离线回放 |
| [`playact2-tracing`](crates/playact2-tracing/README.zh-CN.md) | 基于 `tracing` 的 Observer（tick span 与结构化事件） |
| [`playact2-metrics`](crates/playact2-metrics/README.zh-CN.md) | Prometheus 风格指标观察者（tick 计数、耗时、状态切换与错误） |
| [`playact2-graphviz`](crates/playact2-graphviz/README.zh-CN.md) | Graphviz（DOT）导出 Observer |
| [`playact2-visualizer`](crates/playact2-visualizer/README.zh-CN.md) | 实时树可视化 Observer（终端 / 交互式 HTML 文件 / 浏览器 WebSocket，feature 控制） |
| [`playact2-visualizer-multi`](crates/playact2-visualizer-multi/README.zh-CN.md) | 多树/多实例浏览器可视化 Observer（单 WebSocket 服务 + 实例选择器） |
| [`playact2-lint`](crates/playact2-lint/README.zh-CN.md) | XML linter：规则 ID、严重级别、源码位置与 CLI |
| [`playact2-testkit`](crates/playact2-testkit/README.zh-CN.md) | 确定性测试工具（`TestTree`、手动时钟/执行器、脚本化节点与断言） |
| [`playact2-watch`](crates/playact2-watch/README.zh-CN.md) | 面向 XML/配置定义的轮询文件监听与热重载辅助 |

## 文档与示例

- [使用指南](docs/usage.zh-CN.md)：crate 选择、自定义节点、运行时、组合/装饰/Loop/子树、XML/配置、脚本、监控、日志审计、游戏战斗案例、决策与执行分离案例及常见问题。
- [内置节点参考](docs/builtin-nodes.zh-CN.md)：全部内置节点（组合、装饰、循环、动作/黑板、队列）的含义、端口、组合器与用法示例。
- [上游 v4.11.2 官方示例交叉验证](docs/design/upstream-examples-cross-validation.zh-CN.md)：11 个上游示例的行为对照、XML opt-in 选项与差异说明。
- 设计文档位于 [docs/design/](docs/design/)，各 crate README 列出相关设计文档；完整示例清单见使用指南与各 crate README。

常用示例（在仓库根目录运行）：

| 示例 | 命令 | 内容 |
|---|---|---|
| [入门](crates/playact2/examples/quick_start.rs) | `cargo run -p playact2 --example quick_start` | 派生自定义节点、黑板输入输出、`seq()` |
| [游戏战斗指挥](crates/playact2/examples/battle_commander.rs) | `cargo run -p playact2 --example battle_commander` | `ReactiveFallback` 优先级 AI、强类型端口与回合制战斗 |
| [决策与执行分离](crates/playact2/examples/decision_execution_split.rs) | `cargo run -p playact2 --example decision_execution_split` | `AsyncNodeAdapter` + `ThreadExecutor` 长时/延迟任务、抢占与协作式取消 |
| [简单异步决策](crates/playact2/examples/simple_async_decision.rs) | `cargo run -p playact2 --example simple_async_decision` | 最简非阻塞 tick 循环：后台执行任务与决策/执行分离 |
| [安全 tokio 决策/执行](crates/playact2/examples/tokio_decision_execution.rs) | `cargo run -p playact2 --example tokio_decision_execution` | 显式注入 tokio runtime `Handle`、generation 防旧结果、取消与 paused-time 测试 |
| [组合节点](crates/playact2/examples/composite_nodes.rs) | `cargo run -p playact2 --example composite_nodes` | Sequence/Fallback/ReactiveSequence/Parallel/ParallelAll/Switch2/IfThenElse/WhileDoElse |
| [装饰节点](crates/playact2/examples/decorator_nodes.rs) | `cargo run -p playact2 --example decorator_nodes` | Inverter/ForceSuccess/ForceFailure/Repeat/RetryUntilSuccessful/RunOnce/Timeout/Delay/Finally/ManualSelector |
| [子树](crates/playact2-xml/examples/subtree_usage.rs) | `cargo run -p playact2-xml --example subtree_usage` | 多树 XML、端口重映射、子树边界与报告 |
| [嵌套子树（XML）](crates/playact2-xml/examples/nested_subtree_usage.rs) | `cargo run -p playact2-xml --example nested_subtree_usage` | 三层嵌套 `<SubTree>`、模型默认端口、逐层复合重映射 |
| [嵌套子树（代码）](crates/playact2/examples/nested_subtree.rs) | `cargo run -p playact2 --example nested_subtree` | 纯 Rust `SubTreeRef` 三层嵌套、模型默认端口、逐层复合重映射 |
| [Graphviz 导出预览](crates/playact2-graphviz/examples/preview.rs) | `cargo run -p playact2-graphviz --example preview` | 写出并打印 27 节点战术展示树的 DOT 图，统一椭圆节点与实时状态填充色 |
| [可视化预览](crates/playact2-visualizer/examples/preview.rs) | `cargo run -p playact2-visualizer --features browser --example preview` | 通过 WebSocket 推送交互式深色图谱（另支持 terminal/file），持续 tick 同一棵 27 节点展示树 |
| [多树可视化预览](crates/playact2-visualizer-multi/examples/multi_agents.rs) | `cargo run -p playact2-visualizer-multi --example multi_agents` | 三个实时实例（27 节点 commander + 两个同定义不同相位的 scout）、实例切换与运行期实例移除 |

## 与上游的主要差异（有意改进）

- **`Status` 与 `NodeState` 分离** — `Status { Success, Failure, Running, Skipped }` 与运行态 `NodeState { Idle, Running, Success, Failure, Skipped }` 分离：节点不返回 `Idle`，控制节点可传播 `Skipped`。
- **前置/后置条件** — 可使用 Rust 原生 `Guard`/`Hook`，或由 `playact2-script::ScriptConditionCompiler` 编译 XML 脚本属性；`XmlLoader` 默认拒绝脚本属性，需 `with_script_conditions()` 显式启用。
- **子树** — 子树采用共享黑板模型与加载期端口重映射，`_autoremap` 视为恒等；子树内脚本（条件属性与 `Script`/`ScriptCondition`/`Precondition`）中的裸键在展开/运行期按 `{port}` 指针重写（字面量端口重映射不重写）；与上游每子树独立黑板的差异见交叉验证报告。
- **脚本** — 脚本使用原生 Rhai 语法（`let` 声明变量，黑板变量会预加载并写回），取代上游 BehaviorTree.CPP 脚本方言。上游 `@key` 根/全局标识符前缀可接受并在共享黑板上解析为 `key`；`{@key}` 端口指针、`Key::new("@key")` 与黑板 API 行为一致。
- **JSON 导出/导入** — 提供两种格式：类型信封（`BlackboardJsonCodec`：每条 `{"__type","value"}`，支持自定义转换器）与 BehaviorTree.CPP 兼容的普通 JSON（`export_blackboard_json_compat` / `import_blackboard_json_compat` / `export_tree_json_compat` / `import_tree_json_compat`）。由于 playact2 使用单一共享黑板，树 JSON 只有一个以树 ID 为键的条目，而非上游的每子树映射。
- **端口文本解析** — 支持上游 `json:` 字面量前缀（`parse_port_text` 路由至 `PortValue::from_port_json`，默认回退 `from_port_str`）。上游多态端口（`registerPolymorphicCast`）、`AnyTypeAllowed` 泛型端口与锁定端口内容（`getLockedPortContent`）在 Rust 类型模型下无等价物（请使用强类型端口、`PortValue`、`SimplePorts` 或 `InOut::modify`）。
- **`ManualSelector` 与 `StdCoutLogger`** — `ManualSelector` 使用 `selection` 端口替代上游 ncurses 交互界面；`StdCoutLogger` 保留 playact2 自有行文本格式（API/角色对齐，非逐字节一致）。
- **监控协议** — 不实现 Groot2 线协议，提供自有 WebSocket + JSON 监控协议；错误统一为 `Error` / `NodeError`。

## 开发

CI 在 Ubuntu、Windows 与 macOS 上以全特性运行 workspace 测试（stable 与 Rust 1.95.0 MSRV），并运行 Clippy（`-D warnings`）。

```bash
cargo check --workspace --examples
cargo test --workspace
cargo test -p playact2-logger --features sqlite
cargo clippy --workspace --lib -- -D warnings
cargo clippy --workspace --examples -- -D warnings
```

许可证与依赖合规检查（在 Linux/macOS 或 Git Bash 中运行；CI 使用 Ubuntu 与固定版本的 `cargo-deny`/`cargo-about`）：

```bash
cargo deny --all-features --locked --workspace check bans licenses sources
cargo deny --all-features --locked --workspace check advisories
CARGO_ABOUT_ARGS="--all-features --threshold 0.9" bash scripts/rust-license-files.sh generate
CARGO_ABOUT_ARGS="--all-features --threshold 0.9" bash scripts/rust-license-files.sh check
```

依赖变更后运行 `generate` 更新各 crate 的 `LICENSE` 与 `NOTICE`；CI 的 PR 检查会验证这些文件与 `Cargo.lock` 一致。

### 发布

发布由 `.github/workflows/release-plz.yml` 驱动（release-plz 0.4.3），并且必须经过 release PR 审核后才会发布：

- 推送到 `main` 后，`release-pr` 根据 conventional commits 更新版本与各 crate 的 `CHANGELOG.md` 并创建或更新 release PR；只有合并该 release PR 后，`release` 任务才会发布版本、创建 tag 与 GitHub Release（`release_always = false`）。
- release PR 必须使用 **Create a merge commit** 合并，不能使用 squash 或 rebase，否则无法识别 release PR 与提交的关联。
- release PR 由 `RELEASE_PLZ_TOKEN`（fine-grained PAT，需 Contents 与 Pull requests 读写权限）创建，因此会正常触发其他工作流（如 license 检查）。仅使用默认 `GITHUB_TOKEN` 时不会触发这些工作流。
- 所有 crate 共用 `[workspace.package].version` 并一起发布；`0.x` 下 `feat:` 默认只递增 patch，API 破坏由 `cargo-semver-checks` 检测，必要时可用 `release-plz set-version` 覆盖。
- 首次发布同样通过 GitHub Actions 完成：设置仓库 Variable `RELEASE_PLZ_FIRST_PUBLISH=true` 与 Secret `CARGO_REGISTRY_TOKEN`，release 任务在 release PR 合并后使用 registry token 发布所有新 crate（crates.io Trusted Publishing 不能创建全新 crate）。
- 首次发布完成后，将 `RELEASE_PLZ_FIRST_PUBLISH` 设为 `false` 或删除，并移除 `CARGO_REGISTRY_TOKEN`；后续发布使用 crates.io Trusted Publishing（OIDC，job 已声明 `id-token: write`）。需在 crates.io 为每个 crate 配置 Trusted Publishing，指向仓库 `hushink/playact2` 与工作流 `release-plz.yml`。
- 本地预览版本与 changelog 改动：`release-plz update --allow-dirty`（已发布版本需要安装 `cargo-semver-checks`）。

## 安全

请勿在公开 issue 中报告安全漏洞；请通过 [SECURITY.zh-CN.md](SECURITY.zh-CN.md) 中的 GitHub 私下漏洞报告渠道提交。

## 许可与归属

本项目采用 Apache-2.0 许可，详见 [LICENSE](LICENSE) 与 [NOTICE](NOTICE)。每个 crate 目录也各自携带 `LICENSE` 与包含该 crate 第三方依赖声明的 `NOTICE`，随 crate 一起打包。

接口与行为语义参考 [BehaviorTree.CPP](https://github.com/BehaviorTree/BehaviorTree.CPP) v4（MIT License）；未复制其 C++ 源码，测试与测试数据独立编写。
