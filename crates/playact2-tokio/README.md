# playact2-tokio

Optional tokio bridge node for `playact2`. The core crate stays synchronous with no tokio dependency; this crate packages the safe task-spawning pattern for hosts that own a tokio runtime.

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io version](https://img.shields.io/crates/v/playact2-tokio.svg)](https://crates.io/crates/playact2-tokio)
[![docs.rs](https://docs.rs/playact2-tokio/badge.svg)](https://docs.rs/playact2-tokio)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

English | [简体中文](https://github.com/hushink/playact2/blob/main/crates/playact2-tokio/README.zh-CN.md)

[Repository Overview](https://github.com/hushink/playact2/blob/main/README.md) · [Core Crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.md) · [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md)

## Installation and quick start

Prerequisites: Rust 1.95 or newer (edition 2024).

Add the crates from crates.io (the `time` feature is used by the example below):

```bash
cargo add playact2 playact2-tokio
cargo add tokio --features rt,sync,time
```

The host owns the runtime and injects its `Handle`; the tree tick stays synchronous and non-blocking:

```rust
use std::time::Duration;

use playact2::*;
use playact2_tokio::tokio_task;

let runtime = tokio::runtime::Builder::new_current_thread()
    .enable_time()
    .build()?;
let handle = runtime.handle().clone();
let mut tree = TreeBuilder::new().build(node(tokio_task::<u32, _, _, _>(
    handle,
    |reporter, mut cancel| async move {
        for step in 1..=3u32 {
            tokio::select! {
                _ = &mut cancel => return Ok(Status::Failure),
                _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
            if !reporter.report(step * 10).await {
                return Ok(Status::Failure);
            }
        }
        Ok(Status::Success)
    },
    |ctx, progress| {
        ctx.blackboard_mut()
            .set(&Key::<u32>::new("progress"), progress)?;
        Ok(())
    },
)))?;

runtime.block_on(async {
    loop {
        let state = tree.tick_once()?; // fast, never awaits or blocks
        if state != NodeState::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Ok::<(), Error>(())
})?;
```

For tasks without progress messages, use `tokio_action(handle, |cancel_receiver| async move { ... })`.

## Capabilities overview

- **Explicit runtime injection**: nodes own a `tokio::runtime::Handle` and spawn each activation on it; the tick thread never relies on implicit runtime context.
- **No blackboard crossing tasks**: background tasks send typed progress values through `TokioTaskReporter::report`; `on_message` runs on the tick thread and writes the blackboard there.
- **Generation-guarded channels**: every activation gets a fresh bounded channel and generation; `poll` drains messages with `try_recv` and ignores stale generations.
- **Cancellation**: `halt`/`cancel`/`Drop` send the cancellation oneshot signal and call `JoinHandle::abort()` without awaiting; task futures can `tokio::select!` on the cancellation receiver.
- **Adapter integration**: `TokioTaskNode<T>` implements `playact2::AsyncActionNode`; `tokio_task` / `tokio_action` wrap it in `AsyncNodeAdapter` ready for `node(...)`.

## Related documentation and license

See the [Usage Guide](https://github.com/hushink/playact2/blob/main/docs/usage.md) §16.4 for the underlying safety rules and the synchronous-decision approach, and the [decision/execution example](https://github.com/hushink/playact2/blob/main/crates/playact2/examples/tokio_decision_execution.rs).

Apache-2.0 licensed; see [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) and [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE).
