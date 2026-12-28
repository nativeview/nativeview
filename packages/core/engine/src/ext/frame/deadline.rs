//! [`FrameDeadline`]: when an app's own frame-clock work ([`crate::RuntimeApp::tick`] /
//! [`crate::NvApp::tick`], a surface-local gesture engine's long-press and double-tap
//! deadlines) is due, shared by every host session that drives an app.
//!
//! A session asks the app for its demand after every dispatched batch and after every tick, and
//! ticks it only on the frame it asked for: an idle app costs one demand query per batch and
//! nothing per frame. The relative demand becomes an absolute deadline against the session's
//! latest clock time, so it stays exact between frames.

use nativeview_abi::TimestampMs;

use super::TickDemand;

/// See the module docs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameDeadline {
    /// Clock time the app's next tick is due (`None`: idle).
    due_ms: Option<TimestampMs>,
    /// The session's latest clock time (the time the app was last asked at).
    now_ms: TimestampMs,
}

impl FrameDeadline {
    /// The latest clock time given to [`Self::set_now`] or [`Self::run_due`].
    #[inline]
    pub fn now_ms(&self) -> u64 {
        self.now_ms.raw()
    }

    /// Advances the clock to `now_ms` (never backwards).
    #[inline]
    pub fn set_now(&mut self, now_ms: u64) {
        self.now_ms = TimestampMs(self.now_ms.raw().max(now_ms));
    }

    /// Records the app's `demand` at the current clock time. Returns `true` when the deadline
    /// moved to a scheduled time it did not have before, so the host must ask for a frame.
    pub fn schedule(&mut self, demand: TickDemand) -> bool {
        let due = match demand.normalize() {
            TickDemand::Idle => None,
            TickDemand::NextFrame => Some(self.now_ms),
            TickDemand::AfterMs(ms) => Some(TimestampMs(self.now_ms.raw().saturating_add(u64::from(ms)))),
        };
        let changed = due.is_some() && due != self.due_ms;
        self.due_ms = due;
        changed
    }

    /// Asks the app for its demand at the current clock time (`demand_at`: its `tick_demand`)
    /// after a dispatched batch; see [`Self::schedule`].
    #[inline]
    pub fn ask(&mut self, demand_at: impl FnOnce(u64) -> TickDemand) -> bool {
        let demand = demand_at(self.now_ms.raw());
        self.schedule(demand)
    }

    /// Nothing is scheduled (the app was detached or replaced).
    #[inline]
    pub fn clear(&mut self) {
        self.due_ms = None;
    }

    /// Whether the app's tick is due at `now_ms`.
    #[inline]
    pub fn is_due(&self, now_ms: u64) -> bool {
        self.due_ms.is_some_and(|due| now_ms >= due.raw())
    }

    /// Whether any tick is scheduled.
    #[inline]
    pub fn is_scheduled(&self) -> bool {
        self.due_ms.is_some()
    }

    /// The app's share of the demand at `now_ms`.
    pub fn demand(&self, now_ms: u64) -> TickDemand {
        match self.due_ms {
            None => TickDemand::Idle,
            Some(due) => {
                TickDemand::AfterMs(due.raw().saturating_sub(now_ms).min(u64::from(u32::MAX)) as u32).normalize()
            }
        }
    }

    /// A frame at `now_ms`: when the app is due, runs `tick` (the app's `tick` then its
    /// `tick_demand`, both at the given time) and schedules the demand it returns. Returns
    /// whether the app asked for a render.
    pub fn run_due(&mut self, now_ms: u64, tick: impl FnOnce(u64) -> (bool, TickDemand)) -> bool {
        self.set_now(now_ms);
        if !self.is_due(now_ms) {
            return false;
        }
        let (dirty, demand) = tick(now_ms);
        let _ = self.schedule(demand);
        dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_until_scheduled_then_exact_between_frames() {
        let mut d = FrameDeadline::default();
        assert_eq!(d.demand(0), TickDemand::Idle);
        assert!(!d.run_due(10, |_| unreachable!("an idle app is never ticked")));
        // Asked at the latest frame time (10): due at 310 whatever time the host looks again.
        assert!(d.schedule(TickDemand::AfterMs(300)));
        assert!(!d.schedule(TickDemand::AfterMs(300)), "an unchanged deadline needs no new frame");
        assert_eq!(d.demand(100), TickDemand::AfterMs(210));
        assert_eq!(d.demand(309), TickDemand::AfterMs(1));
        assert_eq!(d.demand(310), TickDemand::NextFrame);
        assert!(!d.run_due(309, |_| unreachable!("not due yet")));
        let mut ran = None;
        assert!(d.run_due(310, |now| {
            ran = Some(now);
            (true, TickDemand::Idle)
        }));
        assert_eq!((ran, d.demand(311), d.is_scheduled()), (Some(310), TickDemand::Idle, false));
    }

    #[test]
    fn next_frame_is_due_now_and_the_clock_never_runs_backwards() {
        let mut d = FrameDeadline::default();
        d.set_now(50);
        d.set_now(20);
        assert_eq!(d.now_ms(), 50);
        assert!(d.schedule(TickDemand::NextFrame));
        assert!(d.is_due(50));
        // The app re-arms from inside its tick: the new deadline is relative to the tick time.
        assert!(!d.run_due(66, |_| (false, TickDemand::AfterMs(100))));
        assert_eq!(d.demand(66), TickDemand::AfterMs(100));
        assert_eq!(d.demand(u64::MAX), TickDemand::NextFrame);
        d.clear();
        assert_eq!(d.demand(0), TickDemand::Idle);
    }
}
