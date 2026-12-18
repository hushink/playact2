# Loop Nodes (LoopInt / LoopBool / LoopDouble / LoopString)

English | [简体中文](loop-nodes.zh-CN.md)

A family of decorator nodes that tick a child element by element from a queue; implements `NodeManifest` / `FromPortValues` and is added to `Factory::register_builtins` (instantiable via XML).

| Node | Registered name | `value` type (Output port) |
|---|---|---|
| `LoopInt` | `LoopInt` | `i32` (corresponding to upstream `int`) |
| `LoopBool` | `LoopBool` | `bool` |
| `LoopDouble` | `LoopDouble` | `f64` |
| `LoopString` | `LoopString` | `String` |

## Ports

| Port | Direction | Type | Default | Description |
|---|---|---|---|---|
| `queue` | InOut | `String` (declared in the manifest; parsed at runtime as a raw string/pointer) | required | Semicolon-separated literal queue, or a `{key}` pointer to a dynamic queue in the blackboard |
| `value` | Output | Corresponding element type `T` | required (only accepts `{key}` / `=` pointers) | Blackboard entry written after popping each element |
| `if_empty` | Input | `String` | `SUCCESS` | Status returned when the queue is empty and the child is not running: `SUCCESS` / `FAILURE` / `SKIPPED` |

- Literal queue: `"1;2;3"`, `"true;false"`, `"1.5;2.5"`, `"hello;world"`; the empty string `""` denotes an empty queue (it does not parse into one empty element).
- Each element is parsed with the corresponding type's `PortValue::from_port_str`; parse failure returns `PortError::ParseFailed` at build time.
- `value` uses output port rules: a literal reports `PortError::LiteralNotAllowed`.

## Dynamic Queue (Blackboard Pointer)

When `queue="{key}"`, the blackboard entry is read at the start of each activation; three types are supported:

| Blackboard entry type | Behavior |
|---|---|
| `Vec<T>` | Copied into a local working queue for this activation; the original entry remains unchanged; on completion, the next activation re-reads and copies it again (if unmodified, iterates fully again) |
| `SharedQueue<T>` (`Arc<Mutex<VecDeque<T>>>`, re-exported by the core as `playact2::SharedQueue`) | `pop_front` directly on the shared queue (consumed in place); the next activation after completion re-reads the same queue |
| `String` | Parsed as semicolon-separated text into a local working queue for this activation |

- Missing entry is treated as an empty queue → returns `if_empty`.
- Other types (including parse failure) return `NodeError` without ticking the child.

## Tick Semantics

- At the start of each activation, resets the resume flag and prepares the working queue.
- When the child is not being resumed: pops one element from the queue, writes it to `value`, and ticks the child; if the queue is empty, ends this activation and returns `if_empty`.
- Child returns `Running`: records the resume state; subsequent ticks do not pop new elements (`value` keeps the current element) and directly continue ticking the child.
- Child returns `Success`: resets the child state, returns `Running`, and the next tick pops the next element.
- Child returns `Skipped`: does not abort the loop, returns `Running`, and the next tick pops the next element.
- Child returns `Failure`: stops the loop, resets the child and activation state, and returns `Failure`.
- Queue exhausted and child completed: returns `if_empty` (default `SUCCESS`) and ends this activation; static queues and `Vec<T>` dynamic queues iterate from the beginning on the next activation.
- `halt` resets the activation state and working queue and halts the child; the next tick starts a new activation from the beginning.

## Differences from Upstream

- No longer uses `BT::Any`/`SharedQueue` type erasure: blackboard entries must be strongly typed `Vec<T>`, `SharedQueue<T>`, or `String`; `SharedQueue<T>` is `Arc<Mutex<VecDeque<T>>>` (thread-safe).
- After child `Failure`/`halt`, this implementation explicitly resets the activation state and re-iterates from the beginning on the next tick; upstream's reuse of internal state after `Failure` is rather obscure.
- `LoopInt` uses `i32`, corresponding to upstream `int`; no `LoopAny` is provided (upstream does not register it in the default factory either).
- Upstream parses `if_empty` via `InputPort<NodeStatus>`; this implementation carries it in a `String` port (literals are parsed into `Status` at build time, accepting only `SUCCESS`/`FAILURE`/`SKIPPED`; a `{key}` pointer reads a blackboard `String` and parses it when the tick's queue is empty).

## Tests

`crates/playact2/tests/builtin_loop.rs` (11) covers: registration and manifest ports, static queue iteration and `tick_until_complete` for `LoopInt/Bool/Double/String`, empty queue and the three `if_empty` statuses, missing dynamic key, child failure stops, child Running resumes without popping again, child Skipped continues the loop,
restart after completion and after halt for static queues, `Vec<T>` dynamic queue copies per activation and preserves the original, `SharedQueue<T>` in-place pop and append, `String` dynamic queue, and errors for unsupported queue types.
