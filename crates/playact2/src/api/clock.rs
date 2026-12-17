//! 可注入时钟抽象（供 `Sleep` 与后续超时节点使用）。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 时间源抽象；测试可注入可控假时钟。
pub trait Clock: Send + Sync {
    /// 单调当前时刻。
    fn now(&self) -> Instant;
}

/// 系统时钟：直接读取 `Instant::now()`。
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl SystemClock {
    pub const fn new() -> Self {
        Self
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// 手动推进的测试时钟：`now()` 返回创建时刻 + 已推进偏移；Clone 共享同一状态。
#[derive(Debug, Clone)]
pub struct ManualClock {
    base: Instant,
    elapsed: Arc<Mutex<Duration>>,
}

impl ManualClock {
    pub fn new() -> Self {
        Self {
            base: Instant::now(),
            elapsed: Arc::new(Mutex::new(Duration::ZERO)),
        }
    }

    /// 向前推进指定时长（饱和累加）。
    pub fn advance(&self, duration: Duration) {
        let mut elapsed = self.elapsed.lock().unwrap_or_else(|err| err.into_inner());
        *elapsed = elapsed.saturating_add(duration);
    }

    /// 直接设置已推进偏移（可用于回退或重置）。
    pub fn set_elapsed(&self, elapsed: Duration) {
        let mut current = self.elapsed.lock().unwrap_or_else(|err| err.into_inner());
        *current = elapsed;
    }

    /// 当前已推进偏移。
    pub fn elapsed(&self) -> Duration {
        *self.elapsed.lock().unwrap_or_else(|err| err.into_inner())
    }
}

impl Default for ManualClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        self.base.checked_add(self.elapsed()).unwrap_or(self.base)
    }
}
