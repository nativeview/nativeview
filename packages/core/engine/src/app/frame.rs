//! `NvFrameApi` (`NV_IFACE_FRAME`): an app's frame-clock work across the `cdylib` C ABI.
//! [`write_tick_demand`] is the `export_nv_app!` side, [`read_tick_demand`] the runtime side.

use nativeview_abi::{NvAppHandle, NvFrameApi};

use crate::ext::frame::TickDemand;
use crate::NvApp;

/// Encodes `app`'s [`NvApp::tick_demand`] at `now_ms` as `NV_TICK_DEMAND_*`, writing the delay
/// of `AfterMs` into `out_next_ms`.
///
/// # Safety
/// `out_next_ms` must be NULL or writable.
pub unsafe fn write_tick_demand<A: NvApp>(app: &A, now_ms: u64, out_next_ms: *mut u32) -> u32 {
    let (demand, next_ms) = app.tick_demand(now_ms).to_abi();
    if !out_next_ms.is_null() {
        // SAFETY: The caller guarantees a non-null `out_next_ms` is writable.
        unsafe { out_next_ms.write(next_ms) };
    }
    demand
}

/// The demand of `api`'s app `handle` at `now_ms` (an unknown demand code reads as idle).
///
/// # Safety
/// `handle` must be the live app handle of the module `api` was resolved from.
pub unsafe fn read_tick_demand(api: NvFrameApi, handle: NvAppHandle, now_ms: u64) -> TickDemand {
    let mut next_ms = 0u32;
    // SAFETY: `next_ms` is writable; the caller guarantees `handle`.
    let demand = unsafe { (api.demand)(handle, now_ms, &mut next_ms) };
    TickDemand::from_abi(demand, next_ms).unwrap_or(TickDemand::Idle)
}
