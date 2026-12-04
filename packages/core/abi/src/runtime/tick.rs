//! Per-frame tick outcome record and demand constants ([`super::NvRuntimeApi::tick_ex`]).

use core::mem::{align_of, offset_of, size_of};

use nativeview_abi_macros::NvAbi;

nativeview_abi_macros::abi_consts! {
    pub(super) const TICK_CONSTS;

    /// `NvTickOutcome::demand`: all hooks, animations, scroll physics, and pending work are idle;
    /// hosts should sleep at 0% CPU until woken by input or the wake callback.
    pub const NV_TICK_DEMAND_IDLE: u32 = 0;
    /// `NvTickOutcome::demand`: at least one participant needs the next vsync frame.
    pub const NV_TICK_DEMAND_NEXT_FRAME: u32 = 1;
    /// `NvTickOutcome::demand`: no participant needs the next vsync frame, but at least one timed
    /// participant has a deadline after `NvTickOutcome::next_tick_ms` milliseconds.
    pub const NV_TICK_DEMAND_AFTER_MS: u32 = 2;
}

/// 16-byte outcome returned by [`super::NvRuntimeApi::tick_ex`].
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, NvAbi)]
#[nativeview_abi(size = 16)]
pub struct NvTickOutcome {
    /// Non-zero when a new scene frame was published on this tick.
    #[nativeview_abi(offset = 0)]
    pub changed: u32,
    /// Aggregate pacing demand (`NV_TICK_DEMAND_{IDLE, NEXT_FRAME, AFTER_MS}`).
    #[nativeview_abi(offset = 4)]
    pub demand: u32,
    /// Milliseconds until the earliest timed deadline when `demand == NV_TICK_DEMAND_AFTER_MS`
    /// (`0` otherwise).
    #[nativeview_abi(offset = 8)]
    pub next_tick_ms: u32,
    /// Reserved for future flags (`0`).
    #[nativeview_abi(offset = 12)]
    pub flags: u32,
}

const _: () = {
    assert!(size_of::<NvTickOutcome>() == 16);
    assert!(align_of::<NvTickOutcome>() == 4);
    assert!(offset_of!(NvTickOutcome, changed) == 0);
    assert!(offset_of!(NvTickOutcome, demand) == 4);
    assert!(offset_of!(NvTickOutcome, next_tick_ms) == 8);
    assert!(offset_of!(NvTickOutcome, flags) == 12);
};
