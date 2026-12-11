//! Shared runtime host-environment override slots and guest timer-driver hooks.
//!
//! Hosted in `nativeview-abi` so `nativeview-engine` (`export_nv_wasm_app!`), `nativeview-interop`
//! (`PlatformOs::runtime`), `nativeview-style` (`PlatformKind::runtime` / `StyleEnv::default`),
//! and `nativeview-timer` (guest deadline wheel) coordinate through one single-sourced contract
//! without adding cross-layer crate dependencies.

use core::cell::Cell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::RwLock;

use crate::appearance::ColorScheme;

/// Sentinel indicating no runtime `PlatformOs` or `PlatformKind` override is installed.
pub const RUNTIME_ENV_UNSET: u8 = u8::MAX;

static RUNTIME_PLATFORM_OS: AtomicU8 = AtomicU8::new(RUNTIME_ENV_UNSET);
static RUNTIME_PLATFORM_KIND: AtomicU8 = AtomicU8::new(RUNTIME_ENV_UNSET);
static RUNTIME_COLOR_SCHEME: AtomicU8 = AtomicU8::new(0);
static RUNTIME_DPR_BITS: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static THREAD_PLATFORM_OS: Cell<u8> = const { Cell::new(RUNTIME_ENV_UNSET) };
    static THREAD_PLATFORM_KIND: Cell<u8> = const { Cell::new(RUNTIME_ENV_UNSET) };
}

/// Installs the process-wide runtime `PlatformOs` discriminant (seeded by `nv_guest_create`).
#[inline]
pub fn set_runtime_platform_os_raw(raw: u8) {
    RUNTIME_PLATFORM_OS.store(raw, Ordering::Release);
}

/// Clears the process-wide runtime `PlatformOs` override.
#[inline]
pub fn clear_runtime_platform_os_raw() {
    RUNTIME_PLATFORM_OS.store(RUNTIME_ENV_UNSET, Ordering::Release);
}

/// Replaces the calling thread's scoped `PlatformOs` override, returning the previous value.
#[inline]
pub fn replace_thread_platform_os_raw(raw: u8) -> u8 {
    THREAD_PLATFORM_OS.with(|cell| cell.replace(raw))
}

/// Sets the calling thread's scoped `PlatformOs` override.
#[inline]
pub fn set_thread_platform_os_raw(raw: u8) {
    THREAD_PLATFORM_OS.with(|cell| cell.set(raw));
}

/// Returns the active `PlatformOs` discriminant (checking the thread-local override first, then
/// the process-wide override, returning [`RUNTIME_ENV_UNSET`] when unset).
#[must_use]
#[inline]
pub fn runtime_platform_os_raw() -> u8 {
    let tls = THREAD_PLATFORM_OS.with(Cell::get);
    if tls != RUNTIME_ENV_UNSET {
        tls
    } else {
        RUNTIME_PLATFORM_OS.load(Ordering::Acquire)
    }
}

/// Installs the process-wide runtime `PlatformKind` discriminant (seeded by `nv_guest_create`).
#[inline]
pub fn set_runtime_platform_kind_raw(raw: u8) {
    RUNTIME_PLATFORM_KIND.store(raw, Ordering::Release);
}

/// Clears the process-wide runtime `PlatformKind` override.
#[inline]
pub fn clear_runtime_platform_kind_raw() {
    RUNTIME_PLATFORM_KIND.store(RUNTIME_ENV_UNSET, Ordering::Release);
}

/// Replaces the calling thread's scoped `PlatformKind` override, returning the previous value.
#[inline]
pub fn replace_thread_platform_kind_raw(raw: u8) -> u8 {
    THREAD_PLATFORM_KIND.with(|cell| cell.replace(raw))
}

/// Sets the calling thread's scoped `PlatformKind` override.
#[inline]
pub fn set_thread_platform_kind_raw(raw: u8) {
    THREAD_PLATFORM_KIND.with(|cell| cell.set(raw));
}

/// Returns the active `PlatformKind` discriminant (checking the thread-local override first, then
/// the process-wide override, returning [`RUNTIME_ENV_UNSET`] when unset).
#[must_use]
#[inline]
pub fn runtime_platform_kind_raw() -> u8 {
    let tls = THREAD_PLATFORM_KIND.with(Cell::get);
    if tls != RUNTIME_ENV_UNSET {
        tls
    } else {
        RUNTIME_PLATFORM_KIND.load(Ordering::Acquire)
    }
}

/// Seeds the process-wide runtime [`ColorScheme`] override (`None` clears).
#[inline]
pub fn set_runtime_color_scheme(scheme: Option<ColorScheme>) {
    RUNTIME_COLOR_SCHEME.store(ColorScheme::opt_to_u8(scheme), Ordering::Release);
}

/// Clears the process-wide runtime [`ColorScheme`] override.
#[inline]
pub fn clear_runtime_color_scheme() {
    RUNTIME_COLOR_SCHEME.store(0, Ordering::Release);
}

/// Returns the seeded runtime [`ColorScheme`], if any.
#[must_use]
#[inline]
pub fn runtime_color_scheme() -> Option<ColorScheme> {
    let raw = RUNTIME_COLOR_SCHEME.load(Ordering::Acquire);
    ColorScheme::opt_from_u8(raw).ok().flatten()
}

/// Seeds the process-wide runtime display scale factor (DPR). Non-finite or non-positive values
/// are ignored and leave the stored DPR unchanged.
#[inline]
pub fn set_runtime_dpr(dpr: f32) {
    if dpr.is_finite() && dpr > 0.0 {
        let clamped = dpr.clamp(0.25, 16.0);
        RUNTIME_DPR_BITS.store(clamped.to_bits(), Ordering::Release);
    }
}

/// Clears the process-wide runtime display scale factor override.
#[inline]
pub fn clear_runtime_dpr() {
    RUNTIME_DPR_BITS.store(0, Ordering::Release);
}

/// Returns the seeded runtime display scale factor (DPR), if any.
#[must_use]
#[inline]
pub fn runtime_dpr() -> Option<f32> {
    let bits = RUNTIME_DPR_BITS.load(Ordering::Acquire);
    if bits == 0 {
        None
    } else {
        let v = f32::from_bits(bits);
        (v.is_finite() && v > 0.0).then_some(v)
    }
}

/// Function-pointer driver registered lazily by `nativeview-timer`'s guest deadline wheel so
/// `export_nv_wasm_app!` polls pending timers inside `nv_guest_tick` without core depending on
/// `packages/framework/timer`.
#[derive(Debug, Clone, Copy)]
pub struct GuestTimerDriver {
    /// Advances the wheel to `now_ms`, wakes due futures, and returns remaining ms to next timer.
    pub poll: fn(u64) -> Option<u32>,
    /// Queries remaining ms to the earliest pending timer at `now_ms` without waking anything.
    pub next_delay: fn(u64) -> Option<u32>,
}

static GUEST_TIMER_DRIVER: RwLock<Option<GuestTimerDriver>> = RwLock::new(None);
static GUEST_TIMER_DRIVER_REGISTERED: AtomicBool = AtomicBool::new(false);

/// Returns `true` when a guest timer wheel driver is currently registered (lock-free fast path).
#[must_use]
#[inline]
pub fn is_guest_timer_driver_registered() -> bool {
    GUEST_TIMER_DRIVER_REGISTERED.load(Ordering::Acquire)
}

/// Registers the active guest timer wheel driver.
#[inline]
pub fn register_guest_timer_driver(driver: GuestTimerDriver) {
    let mut guard = GUEST_TIMER_DRIVER
        .write()
        .unwrap_or_else(|e| e.into_inner());
    *guard = Some(driver);
    GUEST_TIMER_DRIVER_REGISTERED.store(true, Ordering::Release);
}

/// Clears any registered guest timer wheel driver (primarily for deterministic tests).
#[inline]
pub fn clear_guest_timer_driver() {
    let mut guard = GUEST_TIMER_DRIVER
        .write()
        .unwrap_or_else(|e| e.into_inner());
    *guard = None;
    GUEST_TIMER_DRIVER_REGISTERED.store(false, Ordering::Release);
}

/// Advances the registered guest timer wheel to `now_ms` and returns the remaining delay (ms)
/// until the next pending timer, or `None` if no driver or no pending timers exist.
#[inline]
pub fn poll_registered_guest_timers(now_ms: u64) -> Option<u32> {
    if !GUEST_TIMER_DRIVER_REGISTERED.load(Ordering::Acquire) {
        return None;
    }
    let poll = GUEST_TIMER_DRIVER
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .map(|d| d.poll)?;
    poll(now_ms)
}

/// Queries the registered guest timer wheel's earliest remaining delay (ms) at `now_ms` without
/// advancing or waking timers.
#[inline]
pub fn next_registered_guest_timer_delay_ms(now_ms: u64) -> Option<u32> {
    if !GUEST_TIMER_DRIVER_REGISTERED.load(Ordering::Acquire) {
        return None;
    }
    let next_delay = GUEST_TIMER_DRIVER
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .map(|d| d.next_delay)?;
    next_delay(now_ms)
}
