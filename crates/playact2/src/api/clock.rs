//! 可注入时钟抽象（供 `Sleep` 与后续超时节点使用）。

use std::time::Instant;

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
