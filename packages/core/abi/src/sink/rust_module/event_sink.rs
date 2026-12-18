//! Process-wide zero-alloc push-event sink for `impl = "rust"` modules (EXT-3).

use core::ffi::c_void;
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

use crate::sink::direct::{NvDirectEventSink, NvDirectEventSinkFn};
#[cfg(target_arch = "wasm32")]
use crate::sink::SurfaceToken;

static RUST_MODULE_EVENT_SINK_CTX: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static RUST_MODULE_EVENT_SINK_FN: AtomicUsize = AtomicUsize::new(0);

/// Installs the active [`NvDirectEventSink`] used by [`rust_module_event_sink`] for `impl = "rust"`
/// push events (lock-free, zero allocations).
///
/// Called automatically by [`crate::export_rust_module_runtime!`] when a per-module `cdylib` loads
/// against `libnv_runtime` and by `DirectEventHub::global()` for in-process Rust runtimes.
#[inline]
pub fn set_rust_module_event_sink(sink: NvDirectEventSink) {
    RUST_MODULE_EVENT_SINK_CTX.store(sink.sink_ctx, Ordering::Relaxed);
    let addr = sink.emit_fn.map_or(0usize, |f| f as usize);
    RUST_MODULE_EVENT_SINK_FN.store(addr, Ordering::Release);
}

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "nv_direct")]
unsafe extern "C" {
    fn nv_wasm_direct_event_emit(
        service_id: u32,
        event_id: u32,
        flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32;
}

#[cfg(target_arch = "wasm32")]
unsafe extern "C" fn wasm_direct_event_trampoline(
    _sink_ctx: *mut c_void,
    _target: SurfaceToken,
    service_id: crate::host::HostServiceId,
    event_id: u32,
    flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    // SAFETY: Imported `nv_direct.nv_wasm_direct_event_emit` synchronously reads `ptr..len`
    // directly out of WASM linear memory without taking ownership.
    unsafe { nv_wasm_direct_event_emit(service_id.0, event_id, flags, ptr, len) }
}

/// Returns the active [`NvDirectEventSink`] for `impl = "rust"` push events (two atomic loads,
/// zero locks, zero allocations).
///
/// On native targets this points to `libnv_runtime`'s `nv_runtime_direct_event_emit` (installed at
/// module load or by `DirectEventHub::global()`). On `wasm32` it defaults to the `nv_direct`
/// `nv_wasm_direct_event_emit` host import unless overridden via [`set_rust_module_event_sink`].
#[inline]
#[must_use]
pub fn rust_module_event_sink() -> NvDirectEventSink {
    let addr = RUST_MODULE_EVENT_SINK_FN.load(Ordering::Acquire);
    if addr != 0 {
        let sink_ctx = RUST_MODULE_EVENT_SINK_CTX.load(Ordering::Relaxed);
        // SAFETY: `addr` was written by `set_rust_module_event_sink` from a valid `NvDirectEventSinkFn`.
        let emit_fn: NvDirectEventSinkFn = unsafe { core::mem::transmute(addr) };
        return NvDirectEventSink {
            sink_ctx,
            emit_fn: Some(emit_fn),
        };
    }
    #[cfg(target_arch = "wasm32")]
    {
        NvDirectEventSink {
            sink_ctx: core::ptr::null_mut(),
            emit_fn: Some(wasm_direct_event_trampoline),
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        NvDirectEventSink::EMPTY
    }
}
