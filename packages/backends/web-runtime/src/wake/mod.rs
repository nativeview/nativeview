//! Target-independent coalesced async wake scheduler and browser rAF vsync pacer for web hosts.

pub mod raf;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

pub use nativeview_app::wake_sched::{DirectPumpBlocked, PumpNext, ScheduleKind, WakeScheduler};
pub use raf::{RafDriverHooks, RafVsyncPacer};
