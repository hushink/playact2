# Async Adapter: `AsyncNodeAdapter`

English | [简体中文](async-adapter.zh-CN.md)

Public adapter that wraps `AsyncActionNode` (the `start` / `poll` / `cancel` model) as an ordinary `Node`,
fulfilling the "wrapped as an ordinary Node by the engine adapter layer" contract in the abstraction-layer document (previously only test-local implementations existed in tests).

## Usage

```rust
use playact2::{AsyncActionNode, AsyncNodeAdapter, TreeBuilder, node};

let adapter = AsyncNodeAdapter::new(MyAsyncAction::new());
let mut tree = TreeBuilder::new().build(node(adapter))?;
```

`AsyncNodeAdapter<N>` implements `Node`, with `kind()` returning `NodeKind::Action` (a leaf node; the default `validate_children` requires 0 children).
`start` / `poll` / `cancel` receive the `NodeContext` passed in by the engine directly, so they can dispatch background tasks via `ctx.executor()`
and read/write blackboard state via `ctx.blackboard()`.

Closure form (no struct needed):

```rust
use playact2::{AsyncNodeAdapter, async_action_fn};

let node = async_action_fn(
    |ctx| { /* start: usually spawn via ctx.executor().spawn(...) */ Ok(()) },
    |_ctx| Ok(playact2::Status::Running), // poll
    |_ctx| Ok(()),                       // cancel
);
let adapter = AsyncNodeAdapter::from_fns(
    |_ctx| Ok(()),
    |_ctx| Ok(playact2::Status::Success),
    |_ctx| Ok(()),
);
```

`FnAsyncAction<S, P, C>` is the underlying closure implementation; `AsyncNodeAdapter::from_fns` and `async_action_fn` both return `AsyncNodeAdapter<FnAsyncAction<...>>` with identical activation/reset/error/halt semantics.

`Future` adapters: `future_action(factory)` / `AsyncNodeAdapter::from_future(factory)` (`factory: FnMut(&mut dyn NodeContext) -> Fut`, `Fut: Future<Output = Result<Status, NodeError>> + Send + 'static`; underlying type `FutureAction<F, Fut>`) create and poll a fresh future per activation, return `Running` while `Pending`, forward future waker wakeups to the tree `WakeUpSignal`, and drop the in-flight future on `halt` (cancellation by drop).

## Lifecycle

| State | Trigger | Behavior |
|---|---|---|
| Not started | First tick (or a new tick after the previous completion/error) | Calls `start(ctx)`; on success marks the startup state as started and calls `poll(ctx)`; if `start` errors, returns the error directly and remains not started (the next tick retries `start`) |
| Started | Subsequent ticks | Calls `poll(ctx)` directly |
| Completed | `poll` returns `Success` / `Failure` / `Skipped` | Clears the startup state and returns that status; the next tick is treated as a new activation and calls `start` again |
| Error | `poll` returns `NodeError` | Clears the startup state and returns the error; the next tick is treated as a new activation and calls `start` again |
| Running | `poll` returns `Running` | Keeps the startup state; subsequent ticks continue `poll` without repeating `start` |
| halt | Engine calls `halt` while the node is `Running` | Clears the startup state first, then calls `cancel(ctx)`; `cancel` errors are returned as-is (the engine still resets the node state to `Idle`, and the next tick will `start` again) |

## Differences from Upstream

- Upstream `AsyncActionNode`/`ThreadedAction` is implemented via a dedicated thread running a blocking `tick()`; this implementation follows the approved interface abstraction,
  using the cooperative `start` / `poll` / `cancel` model + injectable `Executor`, without blocking the engine tick thread.
- When `poll` returns an error, this implementation clears the startup state so the next activation calls `start` again; whether the asynchronous task needs explicit cancellation is left to the node implementation
  (the engine does not automatically call `cancel` on the `poll` error path).
- The adapter does not implement `NodeManifest` / `Default` / `FromPortValues`; use it through the Rust builder `node(AsyncNodeAdapter::new(..))`.
  For Factory/XML registration, use `register_builder` to provide a custom manifest.

## Tests

`crates/playact2/tests/async_adapter.rs` (6): `start` on the first tick then continuous `poll`, new activation calls `start` again after completion,
`Failure`/`Skipped` likewise reset the startup state, `halt` triggers `cancel` and resets, `cancel` errors propagate and state resets so it can restart,
`start` error retry, `poll` error resets the startup state.
