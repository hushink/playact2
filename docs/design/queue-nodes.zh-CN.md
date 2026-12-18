# 队列消费节点（PopFromQueue / QueueSize / ConsumeQueue）

[English](queue-nodes.md) | 简体中文

与上游 `pop_from_queue.hpp` / `consume_queue.h` 对应的泛型队列节点，使用核心 re-export 的
`SharedQueue<T> = Arc<Mutex<VecDeque<T>>>` 作为黑板队列类型。

| 节点 | 类型 | 端口 | 行为 |
|---|---|---|---|
| `PopFromQueue<T>` | Action | `queue`（Input，指向 `SharedQueue<T>` 的 `{key}`）、`popped_item`（Output，`{key}`） | 非空时弹出队首写入 `popped_item` 并返回 `Success`；队列缺失或为空返回 `Failure` |
| `QueueSize<T>` | Action | `queue`（Input）、`size`（Output `i32`） | 非空时把队列长度写入 `size` 并返回 `Success`；缺失或为空返回 `Failure` |
| `ConsumeQueue<T>` | Decorator | `queue`（Input）、`popped_item`（Output） | 循环弹出元素写入 `popped_item` 并 tick 子节点；子节点 `Running` 时返回 `Running` 并在后续 tick 续跑；子节点 `Failure` 立即返回 `Failure`；队列耗尽返回 `Success`（或子节点上次的完成状态） |

## 注册方式

与上游模板节点一致，这三个节点**不加入** `Factory::register_builtins`；按需以自定义名称注册同类型的不同实例化：

```rust
use playact2::{ConsumeQueue, Factory, PopFromQueue, QueueSize};

let mut factory = Factory::new();
factory.register_ports_as::<PopFromQueue<i32>>("PopIntQueue")?;
factory.register_ports_as::<PopFromQueue<f64>>("PopDoubleQueue")?;
factory.register_ports_as::<QueueSize<i32>>("SizeIntQueue")?;
factory.register_ports_as::<ConsumeQueue<String>>("ConsumeStrings")?;
```

`Factory::register_ports_as::<T>(name)` 使用 `T::MANIFEST` 的端口声明并替换注册名（`&'static str`），因此可为不同 `T`
注册多个互不冲突的名称。也可用 `register_ports_builder_with` 手工构造带自定义名称的 `NodeManifestInfo`。

`NodeManifest` 默认名称分别为 `PopFromQueue` / `QueueSize` / `ConsumeQueue`；端口：
- `queue`：`PortManifest::new::<SharedQueue<T>>`（Input）；端口值必须为 `{key}` 指针，字面量报 `LiteralNotAllowed`。
- `popped_item`：`PortManifest::new::<T>`（Output）；必须为 `{key}` 指针。
- `size`（仅 `QueueSize`）：`PortManifest::convertible::<i32>`（Output）；必须为 `{key}` 指针。
- 端口未提供时构建期报 `MissingRequired`；运行时队列黑板条目缺失视作 `None`（返回 `Failure` / `Success`），类型不匹配报 `NodeError`。

## 行为细节

- 所有节点每次操作队列时重新获取 `Mutex` 锁（`ConsumeQueue` 在 tick 子节点前释放锁，避免持锁调用子节点）；锁中毒返回 `NodeError`。
- `QueueSize` 的队列长度超过 `i32::MAX` 时返回 `NodeError`。
- `ConsumeQueue` 的续跑语义对齐上游：
  - 子节点运行中时，下次 tick 直接续跑子节点而不弹出新元素；若子节点完成（非 `Running`），先 `halt_child`，把结果记为 `status_to_return`，随后在同一 tick 内继续弹出下一元素并 tick 子节点（若队列非空）。
  - 循环中若子节点返回 `Failure`，立即返回 `Failure` 且保留剩余队列；若返回 `Skipped`/`Success`，更新 `status_to_return` 并继续消费后续元素。
  - 队列缺失时直接返回 `status_to_return`（默认 `Success`），不 tick 子节点。
  - `halt` 重置续跑标记并 halt 子节点。
- `PopFromQueue` / `QueueSize` 的 `halt` 无额外状态。

## 与上游差异

- 队列类型使用 `Arc<Mutex<VecDeque<T>>>`（`SharedQueue<T>`）而不是 `shared_ptr<ProtectedQueue<T>>`（`std::list` + 内嵌 mutex），语义相同但类型与 Rust 所有权模型对齐。
- 上游使用 `BT::Any` 端口访问 `shared_ptr<ProtectedQueue<T>>`；本实现端口按强类型 `SharedQueue<T>` 声明（`PortManifest::new::<SharedQueue<T>>`，无文本转换器，仅接受黑板指针）。
- `QueueSize<T>` 的 `size` 输出固定为 `i32`（对应上游 `int`）。
- 上游 `ConsumeQueue` 标记为 deprecated（推荐 `LoopNode`）；这里保留以兼容旧树，行为按上游实现。

## 测试

`crates/playact2/tests/builtin_queue.rs`（6 个）覆盖：三节点 manifest/端口与 `register_ports_as` 多类型自定义名称注册、构建期端口校验（缺失/字面量）、
`PopFromQueue` 顺序弹出与空/缺失返回 `Failure`、`QueueSize` 长度更新与空/缺失返回 `Failure`、`ConsumeQueue` 单 tick 耗尽队列、子节点 `Running` 暂停与续跑、子节点 `Failure` 中断并保留队列以及缺失队列返回 `Success` 不 tick 子节点。
