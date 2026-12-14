//! Target-independent coalesced async wake scheduler and browser rAF vsync pacer for web hosts.

pub mod raf;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

pub use nativeview_app::wake_sched::{DirectPumpBlocked, PumpNext, ScheduleKind, WakeScheduler};
pub use raf::{RafDriverHooks, RafVsyncPacer};

/// Resolves the follow-up [`PumpNext`] action after draining events and polling async work,
/// ensuring queued DOM events are never stranded with [`PumpNext::Done`].
#[inline]
pub const fn next_pump_after(
    async_hit_cap: bool,
    event_hit_cap: bool,
    has_pending_events: bool,
) -> PumpNext {
    if async_hit_cap || (event_hit_cap && has_pending_events) {
        PumpNext::Macrotask
    } else if has_pending_events {
        PumpNext::Microtask
    } else {
        PumpNext::Done
    }
}
