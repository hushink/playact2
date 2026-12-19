# Blackboard Actions and Update Detection Nodes

English | [简体中文](blackboard-actions.zh-CN.md)

Supplements BehaviorTree.CPP v4's blackboard read/write and entry update tracking capabilities; all are added to `Factory::register_builtins`:

| Node | Registered name | Type | Ports |
|---|---|---|---|
| `SetBlackboard` | `SetBlackboard` | Action | `value: String` (required), `output_key: String` (InOut, required) |
| `UnsetBlackboard` | `UnsetBlackboard` | Action | `key: String` (required) |
| `WasEntryUpdated` | `WasEntryUpdated` | Action | `entry: String` (required) |
| `SkipUnlessUpdated` | `SkipUnlessUpdated` | Decorator | `entry: String` (required) |
| `WaitValueUpdate` | `WaitValueUpdate` | Decorator | `entry: String` (required) |

## Core Blackboard Enhancements (`playact2::Blackboard`)

- **Write sequence number**: the blackboard records a `sequence_id: u64` for each entry; every successful write via `Blackboard::set` increments the global sequence
  (unchanged when a write fails due to a type mismatch). `Blackboard::sequence_id(&str) -> Option<u64>` queries the current sequence number; returns `None` if the entry does not exist.
- **Copy entry**: `Blackboard::copy_entry(source, target) -> Result<bool, BlackboardError>`:
  - returns `Ok(false)` when the source does not exist;
  - returns `TypeMismatch` if the target exists with a different type, leaving the target unchanged;
  - on success, preserves the source entry's full Rust type and value (the value view is internally immutable, so sharing `Arc` is safe), and assigns a new `sequence_id`.
- **Delete any entry**: `Blackboard::unset(key) -> bool`, regardless of type; returns whether the entry previously existed.
- `Blackboard` now implements `Clone` (entry values are immutable; clones advance their sequence numbers independently).
- Existing `get`/`set`/`remove`/`snapshot` behavior is unchanged; `snapshot` does not expose sequence numbers.
- **Root/global prefix `@`**: every API key starting with `@` (`Key::new("@key")`, `set`/`get`/`unset`/`copy_entry`/`subscribe_key`, `SetBlackboard`/`UnsetBlackboard`, and `{@key}` port pointers) is equivalent to `key` on the shared blackboard.
- **Subscription lifetime**: `subscribe_key` (and `Input::subscribe`/`InOut::subscribe`) is bound to the entry: `unset`/`remove`/`clear` notifies `None` and then drops that key's subscription, so a re-created entry is not observed; `subscribe_entry` (blackboard-wide listener) is unaffected by removals.

## Node Semantics

### SetBlackboard

- `output_key` accepts a literal entry name or a `{key}` pointer (the pointer refers to a string blackboard entry holding the "target entry name").
- `value`:
  - `{source_key}`: copies the source entry, including its type, to the target (any custom type works); a missing source returns `NodeError`;
    a target type conflict returns `NodeError` (source `BlackboardError::TypeMismatch`).
  - Literal:
    - target does not exist: creates a `String` entry and writes the literal;
    - target already exists: parses the literal according to the target's current type (supporting `bool`, integers of each width, `f32`/`f64`, and `String` per `PortValue` conversion rules);
      a parse failure or a custom-typed target returns `NodeError` without modifying the target.
- Emits `ObserverEvent::BlackboardChanged(BlackboardChangeKind::Written)` after a successful write.
- Combinator: `set_blackboard(output_key, value)`.

### UnsetBlackboard

- `key` accepts a literal entry name or a `{key_var}` pointer.
- Deletes the entry if it exists and emits `BlackboardChanged(Removed)`; if it does not exist, still returns `Success` (no event).
- Combinator: `unset_blackboard(key)`.

### WasEntryUpdated

- `entry` is the entry name (`{key}` / `=` pointers have their wrapper stripped and are parsed as the entry name, consistent with upstream `entry_str` handling).
- Tick behavior:
  - entry does not exist → `Failure` (keeps the last sequence number);
  - entry exists and current sequence != last recorded sequence → updates the record and returns `Success`;
  - same sequence → `Failure`.
- The initial recorded sequence is 0, so if the entry already exists before the first tick, the first tick returns `Success` (consistent with upstream `sequence_id` semantics).
- Combinator: `was_entry_updated(entry)`.

### SkipUnlessUpdated / WaitValueUpdate

Both share `EntryUpdatedDecorator` logic; the only difference is the return value when the entry is not updated / does not exist:

| Node | Return when not updated |
|---|---|
| `SkipUnlessUpdated` | `Skipped` |
| `WaitValueUpdate` | `Running` |

- When the entry is updated, ticks the child and returns its result, also recording the current sequence.
- If the child returns `Running`, subsequent ticks directly resume the child (`still_executing_child`) without rechecking the entry;
  after the child completes, the next tick checks for entry updates again (updates that occurred during execution are consumed then).
- `halt` clears the resume flag and halts the child.
- Combinators: `skip_unless_updated(entry)`, `wait_value_update(entry)`.

## Differences from Upstream

- In the typed model, `SetBlackboard`'s `value`/`output_key` are parsed as strings; literals support only built-in `PortValue` types.
  For custom types, use a `{source_key}` pointer copy.
- No dynamic conversion via `BT::Any`; writes are still subject to blackboard type locks.
- `sequence_id` is a blackboard-wide globally incrementing counter (no underlying per-entry information is exposed beyond the API).
- This implementation additionally sends `BlackboardChanged` events to observers (upstream has no corresponding observer event model); both nodes write through the guarded `BlackboardMut` path.

## Tests

- `crates/playact2/tests/blackboard_dynamic.rs` (5): sequence increments / no increment on type error, custom type copy, missing source / type conflict, self-copy refreshes the sequence, unset of any type.
- `crates/playact2/tests/builtin_blackboard_actions.rs` (14): registration and manifest, SetBlackboard pointer copy / missing / type conflict / literal creation and type conversion / parse errors / custom types / pointer output_key / observer events,
  UnsetBlackboard literal and pointer deletion / events, WasEntryUpdated first update and subsequent changes / delete-and-recreate / pointer entry, SkipUnlessUpdated skip / update / resume / consuming updates during execution / halt, WaitValueUpdate wait / update / resume.
