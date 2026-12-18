# Runtime Guard/Hook Injection

English | [简体中文](runtime-injection.zh-CN.md)

After construction, the core `Tree` still supports appending/clearing pre-tick `Guard`s and post-tick `Hook`s on any node, covering the previous limitation where they could only be attached at build time via
`NodeBuilder::with_guard` / `with_hook` (debuggers/monitoring tools/dynamic policies can obtain a node ID via `tree.node_id(path)` or
`tree.tree_snapshot()` and inject as needed).

## API

```rust
let leaf = tree.node_id("Sequence/leaf").unwrap();
tree.add_guard(leaf, Box::new(MyGuard))?;   // Appends after the node's existing guards
let guard_id = tree.add_guard_with_id(leaf, Box::new(MyGuard))?; // Returns a removable handle
tree.add_hook(leaf, Box::new(MyHook))?;     // Appends after the node's existing hooks
let hook_id = tree.add_hook_with_id(leaf, Box::new(MyHook))?;    // Returns a removable handle
tree.remove_guard(leaf, guard_id)?;         // Removes the specified runtime guard (returns false if not found)
tree.remove_hook(leaf, hook_id)?;           // Removes the specified runtime hook (returns false if not found)
tree.clear_guards(leaf)?;                   // Clears all guards on the node (including those attached at build time)
tree.clear_hooks(leaf)?;                    // Clears all hooks on the node (including those attached at build time)
```

- `add_guard`/`add_hook` return `Result<(), Error>`; `add_guard_with_id`/`add_hook_with_id` return `Result<GuardId/HookId, Error>`:
  an out-of-range `NodeId` (e.g., a node ID that no longer exists) returns `Error::Build` with the node number in the message.
- Injected Guards/Hooks behave exactly like those attached at build time:
  - Guards still follow `Guard::scope()` (`Always` / `ActivationOnly`), are evaluated in order, and short-circuit on the first non-`Continue`;
  - Hooks still participate in `before_tick` / `after_tick(status)` / `after_halt`; when a guard short-circuits to `Success`/`Failure`, `after_tick` hooks still run;
  - Take effect immediately on the next tick; no longer run after `clear_*` / `remove_*`.
- `remove_guard`/`remove_hook` only remove the corresponding callback appended via `*_with_id`; duplicate removal/unknown ID returns `Ok(false)`;
  does not affect callbacks injected at build time or appended via the handle-less `add_*`; remaining callbacks keep their original relative order.
- `clear_guards`/`clear_hooks` clear all callbacks of that type on the node (no per-entry distinction).
- Closure adapters: `guard_fn(GuardScope, |ctx| -> Result<GuardOutcome, NodeError>)` returns `Box<dyn Guard>`; `before_tick_fn` / `after_tick_fn` / `after_tick_override_fn` / `after_halt_fn` return `Box<dyn Hook>`; `hook_fn()` composes multiple callbacks (`before_tick` / `after_tick` / `after_tick_override` / `after_halt`). Closures may capture mutable state with exactly the same execution rules. Observers also have closure adapters: `observer_fn(|event| ...)` / `observer_fn_with_meta(|event, meta| ...)` / `ObserverFn::new().on_event(...).on_event_with_meta(...).on_tree_snapshot(...).flush(...)`.

## Halting a Single Node at Runtime

```rust
let worker = tree.node_id("root/worker").unwrap();
tree.halt_node(worker)?; // Halts the specified node/subtree and resets it to Idle (Tree::halt is equivalent to halt_node(root))
```

- When a node is `Running`, calls its `halt` and executes `after_halt` hooks, then resets the state to `Idle` and emits `NodeStateChanged`;
  a control node's `halt` aborts its children; when the node is not `Running`, only ensures its state is `Idle` (no event emitted).
- Does not change ancestor node state; the next tick the parent re-ticks that child according to its own semantics.
- Out-of-range `NodeId` returns `Error::Build` (message includes the node number).

## Adding Observers at Runtime

```rust
let mut tree = TreeBuilder::new().build(root)?;
let handle = tree.add_observer(Box::new(my_observer)); // Synchronously receives observer events starting from the next event
assert!(tree.remove_observer(handle));                 // Stops further event dispatch (returns false if already removed)
```

- Equivalent to observers injected via `TreeBuilder::with_observer` at build time; once added, immediately participates in subsequent events (including blackboard/state/tick events).
- `add_observer` returns an `ObserverId` (unique per addition, incrementing from 1); `remove_observer` only removes the corresponding runtime observer,
  without affecting observers injected at build time; removing the same ID again returns `false`.

## Typical Uses

- Attaching debugging/tracing hooks at runtime (recording the state before/after a specific node ticks);
- Temporarily skipping or short-circuiting a node from the host control loop based on conditions;
- Providing the underlying capability for node-level observation in monitoring/testing tools (`playact2-monitor`'s `node_before_tick` breakpoint automatically mounts node-level pause hooks through this).

## Differences from Upstream

- Upstream `TreeNode::setPreTickFunction` / `setPostTickFunction` provide a single replaceable callback; this implementation reuses the unified
  `Guard`/`Hook` traits, maintains a Vec per node and supports append/clear-all, as well as removing individual runtime callbacks via `GuardId`/`HookId`.

## Tests

`crates/playact2/tests/runtime_injection.rs` (2): runtime append/clear guard short-circuit behavior and out-of-range `NodeId` error,
locating a child by path, appending a hook and verifying before/after/after_halt and that it no longer triggers after clearing.

`crates/playact2/tests/halt_node.rs` (2): `halt_node` halts a running node and emits state transitions, idempotence and restart on the next tick,
halting a control node's subtree, out-of-range `NodeId` error.

`crates/playact2/tests/observer_runtime.rs` (1): an observer added via `Tree::add_observer` after build receives subsequent tick, state, and blackboard events.

`crates/playact2/tests/runtime_callback_removal.rs` (2): `add_guard_with_id`/`add_hook_with_id` return handles and stop callbacks after removal via `remove_guard`/`remove_hook`, duplicate removal returns `false`, out-of-range `NodeId` error; removing a runtime hook preserves the order of build-time and other runtime hooks.

`crates/playact2/tests/observer_removal.rs` (2): `remove_observer` stops event dispatch to the corresponding observer, duplicate removal returns `false`, and removing a runtime observer does not affect observers injected at build time.
