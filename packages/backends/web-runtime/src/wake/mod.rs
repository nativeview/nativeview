//! Target-independent coalesced async wake scheduler for web hosts (re-exported from
//! [`nativeview_app::wake_sched`]).

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

pub use nativeview_app::wake_sched::{DirectPumpBlocked, PumpNext, ScheduleKind, WakeScheduler};
