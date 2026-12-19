[English](README.md) | 简体中文

# playact2-graphviz

`playact2` 的 Graphviz（DOT）导出观察者。

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)

## 用法

```rust
use playact2::TreeBuilder;
use playact2_graphviz::GraphvizObserver;

let mut tree = TreeBuilder::new()
    .with_observer(Box::new(GraphvizObserver::to_file("tree.dot")))
    .build(my_root)?;
tree.tick_once()?;
```

或直接从快照渲染：

```rust
let dot: String = GraphvizObserver::to_dot(&tree.tree_snapshot());
```

## 预览示例

```bash
cargo run -p playact2-graphviz --example preview
```

会在系统临时目录写入 DOT 文件并打印路径与内容，可用 Graphviz（`dot -Tsvg tree.dot -O`）转换或粘贴到在线 Graphviz 查看器预览。

## 能力概览

- `GraphvizObserver::to_file(path)` 实现 `Observer`：建树快照时写出 DOT 文件，节点状态变化时重写（每 tick 结束 flush）。
- `GraphvizObserver::to_dot(&TreeSnapshot)` 纯函数渲染快照：节点标签包含 name / kind / state；`NodeKind` 映射 shape（action=box、condition=diamond、decorator=trapezium、control=ellipse）；`NodeState` 映射填充色（idle=white、running=yellow、success=green、failure=red、skipped=gray）；标签会转义引号、反斜杠与换行。
- `last_error()` 记录写文件失败（观察者回调无法返回错误）。

## 相关文档与许可

观察者事件说明见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)，黑板契约见[设计文档](https://github.com/hushink/playact2/blob/main/docs/design/milestone-1-abstractions.zh-CN.md)。

Apache-2.0 许可，详见 [LICENSE](LICENSE) 与 [NOTICE](NOTICE)。
