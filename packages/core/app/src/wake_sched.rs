//! Target-independent coalesced async wake scheduler for cooperative event-loop hosts.
//!
//! Absorbs wakes fired during an active pump pass into a single deferred follow-up decision and
//! guarantees that a bounded macrotask paint yield always wins over microtasks, invalidating any
//! earlier stale microtask token.

/// Scheduling tier for the next async pump tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleKind {
    /// Run at the end of the current turn before painting.
    Microtask,
    /// Yield to the host event loop and paint before resuming work.
    Macrotask,
}

/// Reason a synchronous direct pump window could not be entered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectPumpBlocked {
    /// Another pump pass is currently executing on the stack.
    AlreadyPumping,
    /// The scheduler has been shut down and ignores further pumps.
    Shutdown,
}

/// Action requested by an async/direct pump pass upon exiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PumpNext {
    /// All ready tasks completed; no follow-up tick is needed.
    Done,
    /// Early error or unwind exit: clear `pumping` without cancelling an already-armed
    /// pending token, promoting a mid-pump wake only when no token is already pending.
    KeepPending,
    /// Schedule a follow-up microtask tick immediately.
    Microtask,
    /// Yield via a macrotask tick to prevent starving paints or input.
    Macrotask,
}

impl PumpNext {
    /// Maps a pump pass's `hit_cap` flag to [`Self::Macrotask`] (yield) or [`Self::Done`].
    #[inline]
    pub const fn from_hit_cap(hit_cap: bool) -> Self {
        if hit_cap {
            Self::Macrotask
        } else {
            Self::Done
        }
    }
}

/// Pure deterministic state machine coordinating `Waker::wake`, direct event/boot pumps, and
/// cooperative microtask/macrotask ticks without re-entrancy or paint starvation.
///
/// # Examples
///
/// ```rust
/// use nativeview_app::wake_sched::{PumpNext, ScheduleKind, WakeScheduler};
///
/// let mut sched = WakeScheduler::new();
/// let (kind, token) = sched.on_wake().expect("first wake schedules a microtask");
/// assert_eq!(kind, ScheduleKind::Microtask);
/// // Coalesces duplicate wakes before the scheduled tick runs.
/// assert!(sched.on_wake().is_none());
/// assert!(sched.on_scheduled_tick_enter(token));
/// assert!(sched.on_pump_exit(PumpNext::Done).is_none());
/// ```
#[derive(Debug)]
pub struct WakeScheduler {
    alive: bool,
    pumping: bool,
    woken_during_pump: bool,
    pending: Option<(ScheduleKind, u64)>,
    next_token: u64,
}

impl Default for WakeScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl WakeScheduler {
    /// Creates an active, idle [`WakeScheduler`].
    pub fn new() -> Self {
        Self {
            alive: true,
            pumping: false,
            woken_during_pump: false,
            pending: None,
            next_token: 1,
        }
    }

    /// Shuts down the scheduler, dropping any pending token and rejecting future wakes/pumps.
    pub fn shutdown(&mut self) {
        self.alive = false;
        self.pending = None;
    }

    fn alloc_token(&mut self) -> u64 {
        let token = self.next_token;
        self.next_token = self.next_token.wrapping_add(1).max(1);
        token
    }

    /// Handles a `Waker::wake` / `wake_by_ref` notification.
    pub fn on_wake(&mut self) -> Option<(ScheduleKind, u64)> {
        if !self.alive {
            return None;
        }
        if self.pumping {
            self.woken_during_pump = true;
            return None;
        }
        if self.pending.is_some() {
            return None;
        }
        let token = self.alloc_token();
        self.pending = Some((ScheduleKind::Microtask, token));
        Some((ScheduleKind::Microtask, token))
    }

    /// Returns `true` while a direct or scheduled pump pass is actively executing.
    pub fn is_pumping(&self) -> bool {
        self.pumping
    }

    /// Clears `woken_during_pump` immediately before a `poll_work` pass that is about to drain all
    /// ready tasks, avoiding a redundant trailing microtask once the pump settles cleanly.
    #[inline]
    pub fn clear_mid_pump_wake(&mut self) {
        self.woken_during_pump = false;
    }

    /// Enters a scheduled microtask or macrotask callback.
    pub fn on_scheduled_tick_enter(&mut self, token: u64) -> bool {
        if !self.alive {
            return false;
        }
        if self.pending.map(|(_, t)| t) != Some(token) {
            return false;
        }
        self.pending = None;
        if self.pumping {
            self.woken_during_pump = true;
            return false;
        }
        self.pumping = true;
        self.woken_during_pump = false;
        true
    }

    /// Enters a synchronous direct pump (initial boot or input event callback).
    pub fn on_direct_pump_enter(&mut self) -> Result<(), DirectPumpBlocked> {
        if !self.alive {
            return Err(DirectPumpBlocked::Shutdown);
        }
        if self.pumping {
            return Err(DirectPumpBlocked::AlreadyPumping);
        }
        self.pumping = true;
        self.woken_during_pump = false;
        Ok(())
    }

    /// Exits an active pump pass and returns the single follow-up schedule to dispatch, if any.
    pub fn on_pump_exit(&mut self, next: PumpNext) -> Option<(ScheduleKind, u64)> {
        self.pumping = false;
        let woken = core::mem::take(&mut self.woken_during_pump);
        if !self.alive {
            return None;
        }
        let desired = match next {
            PumpNext::Macrotask => Some(ScheduleKind::Macrotask),
            PumpNext::Microtask => Some(ScheduleKind::Microtask),
            PumpNext::Done => woken.then_some(ScheduleKind::Microtask),
            PumpNext::KeepPending => {
                if self.pending.is_some() {
                    return None;
                }
                return woken.then(|| {
                    let token = self.alloc_token();
                    self.pending = Some((ScheduleKind::Microtask, token));
                    (ScheduleKind::Microtask, token)
                });
            }
        };
        match desired {
            None => {
                self.pending = None;
                None
            }
            Some(ScheduleKind::Macrotask) => {
                if matches!(self.pending, Some((ScheduleKind::Macrotask, _))) {
                    return None;
                }
                let token = self.alloc_token();
                self.pending = Some((ScheduleKind::Macrotask, token));
                Some((ScheduleKind::Macrotask, token))
            }
            Some(ScheduleKind::Microtask) => {
                if self.pending.is_some() {
                    return None;
                }
                let token = self.alloc_token();
                self.pending = Some((ScheduleKind::Microtask, token));
                Some((ScheduleKind::Microtask, token))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PumpNext, ScheduleKind, WakeScheduler};

    #[test]
    fn keep_pending_preserves_preempted_microtask_and_macrotask_tokens_on_error_abort() {
        // 1. Preempted microtask token survives a direct-pump error abort.
        let mut s = WakeScheduler::new();
        let (kind, tok) = s.on_wake().expect("microtask scheduled");
        assert_eq!(kind, ScheduleKind::Microtask);

        s.on_direct_pump_enter().expect("direct pump enters");
        assert!(s.is_pumping());
        assert_eq!(s.on_pump_exit(PumpNext::KeepPending), None);
        assert!(!s.is_pumping());
        assert!(
            s.on_scheduled_tick_enter(tok),
            "preempted microtask token must survive KeepPending abort"
        );
        assert_eq!(s.on_pump_exit(PumpNext::Done), None);

        // 2. Preempted macrotask token survives KeepPending even if a mid-pump wake fired.
        s.on_direct_pump_enter().expect("direct pump enters");
        let (mk, mtok) = s.on_pump_exit(PumpNext::Macrotask).expect("macrotask armed");
        assert_eq!(mk, ScheduleKind::Macrotask);

        s.on_direct_pump_enter().expect("preempting direct pump");
        assert_eq!(s.on_wake(), None, "mid-pump wake absorbed");
        assert_eq!(s.on_pump_exit(PumpNext::KeepPending), None);
        assert!(!s.is_pumping());
        assert!(
            s.on_scheduled_tick_enter(mtok),
            "preempted macrotask token must survive KeepPending abort"
        );
        assert_eq!(s.on_pump_exit(PumpNext::Done), None);

        // 3. With no pending token, KeepPending promotes a mid-pump wake to a microtask.
        s.on_direct_pump_enter().expect("direct pump enters");
        assert_eq!(s.on_wake(), None);
        let (wk, wtok) = s
            .on_pump_exit(PumpNext::KeepPending)
            .expect("mid-pump wake promoted when no token pending");
        assert_eq!(wk, ScheduleKind::Microtask);
        assert!(s.on_scheduled_tick_enter(wtok));
        assert_eq!(s.on_pump_exit(PumpNext::KeepPending), None);
        assert!(!s.is_pumping());
    }
}
