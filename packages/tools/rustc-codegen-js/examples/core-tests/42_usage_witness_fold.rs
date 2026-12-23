//! End-to-end test for link-time write-never static boolean folding (`UsageWitness`):
//! 1. An `UnsafeCell<bool>` static initialized to `false` with zero writes folds `is_used()` to
//!    `false` and dead-strips `dead_subsystem_marker` (verified via `.absent`).
//! 2. A written `UnsafeCell<bool>` static stays live, returning `false` before `mark()` and
//!    `true` after `mark()`.
//! 3. A bitmask-guarded witness whose write branch is dead under constant-argument propagation
//!    also folds to `false` and dead-strips `mask_dead_subsystem_marker`.

#![no_main]

use core::cell::UnsafeCell;

#[allow(improper_ctypes)]
unsafe extern "C" {
    fn js_log_i32(x: i32);
    fn js_log_str(s: &str);
}

struct Witness(UnsafeCell<bool>);
unsafe impl Sync for Witness {}

impl Witness {
    const fn new() -> Self {
        Self(UnsafeCell::new(false))
    }
    #[inline(always)]
    fn mark(&self) {
        unsafe { self.0.get().write(true) };
    }
    #[inline(always)]
    fn is_used(&self) -> bool {
        unsafe { self.0.get().read() }
    }
}

static NEVER_WRITTEN: Witness = Witness::new();
static WRITTEN_LATER: Witness = Witness::new();
static MASK_DEAD: Witness = Witness::new();

#[inline(never)]
fn dead_subsystem_marker() {
    unsafe { js_log_str("SHOULD_BE_DEAD_SUBSYSTEM") };
}

#[inline(never)]
fn mask_dead_subsystem_marker() {
    unsafe { js_log_str("SHOULD_BE_MASK_DEAD") };
}

#[inline(never)]
fn live_subsystem_marker() {
    unsafe { js_log_str("live_subsystem_ran") };
}

#[inline(never)]
fn mark_events(mask: u32) {
    if (mask & 512) != 0 {
        MASK_DEAD.mark();
    }
    if (mask & 1) != 0 {
        WRITTEN_LATER.mark();
    }
}

#[no_mangle]
pub extern "C" fn rust_entry() {
    if NEVER_WRITTEN.is_used() {
        dead_subsystem_marker();
    }
    unsafe { js_log_i32(i32::from(WRITTEN_LATER.is_used())) };
    mark_events(1);
    unsafe { js_log_i32(i32::from(WRITTEN_LATER.is_used())) };
    if WRITTEN_LATER.is_used() {
        live_subsystem_marker();
    }
    if MASK_DEAD.is_used() {
        mask_dead_subsystem_marker();
    }
}
