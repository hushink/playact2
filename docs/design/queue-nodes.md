# Queue Consumption Nodes (PopFromQueue / QueueSize / ConsumeQueue)

English | [简体中文](queue-nodes.zh-CN.md)

Generic queue nodes corresponding to upstream `pop_from_queue.hpp` / `consume_queue.h`, using the core re-exported
`SharedQueue<T> = Arc<Mutex<VecDeque<T>>>` as the blackboard queue type.

| Node | Type | Ports | Behavior |
|---|---|---|---|
| `PopFromQueue<T>` | Action | `queue` (Input, `{key}` pointing to `SharedQueue<T>`), `popped_item` (Output, `{key}`) | When non-empty, pops the front element, writes it to `popped_item`, and returns `Success`; returns `Failure` if the queue is missing or empty |
| `QueueSize<T>` | Action | `queue` (Input), `size` (Output `i32`) | When non-empty, writes the queue length to `size` and returns `Success`; returns `Failure` if missing or empty |
| `ConsumeQueue<T>` | Decorator | `queue` (Input), `popped_item` (Output) | Loops popping elements, writing them to `popped_item`, and ticking the child; returns `Running` while the child is `Running` and resumes on subsequent ticks; returns `Failure` immediately if the child returns `Failure`; returns `Success` (or the child's last completed status) when the queue is exhausted |

## Registration

Consistent with upstream template nodes, these three nodes are **not added** to `Factory::register_builtins`; register different instantiations of the same type under custom names as needed:

```rust
use playact2::{ConsumeQueue, Factory, PopFromQueue, QueueSize};

let mut factory = Factory::new();
factory.register_ports_as::<PopFromQueue<i32>>("PopIntQueue")?;
factory.register_ports_as::<PopFromQueue<f64>>("PopDoubleQueue")?;
factory.register_ports_as::<QueueSize<i32>>("SizeIntQueue")?;
factory.register_ports_as::<ConsumeQueue<String>>("ConsumeStrings")?;
```

`Factory::register_ports_as::<T>(name)` uses the port declarations from `T::MANIFEST` and replaces the registered name (`&'static str`), so multiple non-conflicting names
can be registered for different `T`. `register_ports_builder_with` can also be used to manually construct a `NodeManifestInfo` with a custom name.

`NodeManifest` default names are `PopFromQueue` / `QueueSize` / `ConsumeQueue` respectively; ports:
- `queue`: `PortManifest::new::<SharedQueue<T>>` (Input); the port value must be a `{key}` pointer; a literal reports `LiteralNotAllowed`.
- `popped_item`: `PortManifest::new::<T>` (Output); must be a `{key}` pointer.
- `size` (`QueueSize` only): `PortManifest::convertible::<i32>` (Output); must be a `{key}` pointer.
- Missing ports report `MissingRequired` at build time; at runtime a missing queue blackboard entry is treated as `None` (returning `Failure` / `Success`), and a type mismatch reports `NodeError`.

## Behavioral Details

- Every node re-acquires the `Mutex` lock on each queue operation (`ConsumeQueue` releases the lock before ticking the child to avoid calling the child while holding the lock); a poisoned lock returns `NodeError`.
- `QueueSize` returns `NodeError` if the queue length exceeds `i32::MAX`.
- `ConsumeQueue`'s resume semantics align with upstream:
  - While the child is running, the next tick directly resumes the child without popping a new element; when the child completes (non-`Running`), `halt_child` it first, record its result as `status_to_return`, then continue within the same tick to pop the next element and tick the child (if the queue is non-empty).
  - If the child returns `Failure` within the loop, return `Failure` immediately and leave the remaining queue intact; if it returns `Skipped`/`Success`, update `status_to_return` and continue consuming subsequent elements.
  - If the queue is missing, return `status_to_return` directly (default `Success`) without ticking the child.
  - `halt` resets the resume flag and halts the child.
- `halt` for `PopFromQueue` / `QueueSize` has no additional state.

## Differences from Upstream

- The queue type uses `Arc<Mutex<VecDeque<T>>>` (`SharedQueue<T>`) instead of `shared_ptr<ProtectedQueue<T>>` (`std::list` + embedded mutex); semantics are the same, but the type aligns with Rust's ownership model.
- Upstream uses `BT::Any` ports to access `shared_ptr<ProtectedQueue<T>>`; this implementation declares ports as strongly typed `SharedQueue<T>` (`PortManifest::new::<SharedQueue<T>>`, no text converter, only accepts blackboard pointers).
- `QueueSize<T>`'s `size` output is fixed to `i32` (corresponding to upstream `int`).
- Upstream marks `ConsumeQueue` as deprecated (recommending `LoopNode`); it is retained here for compatibility with old trees, with behavior following upstream.

## Tests

`crates/playact2/tests/builtin_queue.rs` (6) covers: manifest/ports of the three nodes and multi-type custom-name registration with `register_ports_as`, build-time port validation (missing/literal),
`PopFromQueue` sequential popping and `Failure` on empty/missing, `QueueSize` length updates and `Failure` on empty/missing, `ConsumeQueue` draining the queue in a single tick, child `Running` pause and resume, child `Failure` interruption with queue preservation, and missing queue returning `Success` without ticking the child.
