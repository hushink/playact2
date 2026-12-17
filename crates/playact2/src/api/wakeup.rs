//! 可中断 sleep 的唤醒信号（供 `Tree::sleep` / `emit_wake_up_signal` 使用）。

use std::fmt;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
pub struct WakeUpSignal {
    inner: Arc<(Mutex<bool>, Condvar)>,
}

impl fmt::Debug for WakeUpSignal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WakeUpSignal").finish_non_exhaustive()
    }
}

impl WakeUpSignal {
    pub fn new() -> Self {
        Self::default()
    }

    /// 发出唤醒信号；若当前无人等待，下一次 `wait_timeout` 会立即返回 `true`。
    pub fn emit(&self) {
        let (lock, condvar) = &*self.inner;
        let mut ready = lock.lock().unwrap_or_else(|err| err.into_inner());
        *ready = true;
        condvar.notify_all();
    }

    /// 等待信号或超时；返回 `true` 表示收到信号（消耗该信号），`false` 表示超时。
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        let (lock, condvar) = &*self.inner;
        let mut ready = lock.lock().unwrap_or_else(|err| err.into_inner());
        let deadline = Instant::now() + timeout;
        loop {
            if *ready {
                *ready = false;
                return true;
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            if remaining.is_zero() {
                return false;
            }
            let (guard, _) = condvar
                .wait_timeout(ready, remaining)
                .unwrap_or_else(|err| err.into_inner());
            ready = guard;
        }
    }
}
