//! Wake-up signal for interruptible sleep (used by `Tree::sleep` / `emit_wake_up_signal`).

use std::fmt;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct WakeState {
    generation: u64,
    pending: bool,
}

#[derive(Clone, Default)]
pub struct WakeUpSignal {
    inner: Arc<(Mutex<WakeState>, Condvar)>,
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

    /// Emits a wake-up signal; if nobody is waiting, the next `wait_timeout` returns `true` immediately.
    pub fn emit(&self) {
        let (lock, condvar) = &*self.inner;
        let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
        state.generation = state.generation.wrapping_add(1);
        state.pending = true;
        condvar.notify_all();
    }

    /// Waits for a signal or timeout; returns `true` if a signal was received, `false` on timeout.
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        let (lock, condvar) = &*self.inner;
        let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
        let start_generation = state.generation;
        if state.pending {
            state.pending = false;
            return true;
        }
        let deadline = Instant::now().checked_add(timeout);
        loop {
            if state.generation != start_generation {
                state.pending = false;
                return true;
            }
            match deadline {
                Some(deadline) => {
                    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                        return false;
                    };
                    if remaining.is_zero() {
                        return false;
                    }
                    let (guard, wait_result) = condvar
                        .wait_timeout(state, remaining)
                        .unwrap_or_else(|err| err.into_inner());
                    state = guard;
                    if wait_result.timed_out() && state.generation == start_generation {
                        return false;
                    }
                }
                None => {
                    state = condvar.wait(state).unwrap_or_else(|err| err.into_inner());
                }
            }
        }
    }
}
