//! Injectable clock abstraction (used by `Sleep` and future timeout nodes).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Time source abstraction; tests can inject a controllable fake clock.
pub trait Clock: Send + Sync {
    /// Current monotonic instant.
    fn now(&self) -> Instant;
}

/// System clock: reads `Instant::now()` directly.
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

/// Manually advanced test clock: `now()` returns the creation instant plus the elapsed offset; clones share the same state.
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

    /// Advances the clock by the given duration (saturating addition).
    pub fn advance(&self, duration: Duration) {
        let mut elapsed = self.elapsed.lock().unwrap_or_else(|err| err.into_inner());
        *elapsed = elapsed.saturating_add(duration);
    }

    /// Sets the elapsed offset directly (can be used to move backwards or reset).
    pub fn set_elapsed(&self, elapsed: Duration) {
        let mut current = self.elapsed.lock().unwrap_or_else(|err| err.into_inner());
        *current = elapsed;
    }

    /// Current elapsed offset.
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
