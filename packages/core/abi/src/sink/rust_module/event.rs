//! Process-wide zero-alloc push-event sink for `impl = "rust"` modules (EXT-3).

use core::ffi::c_void;
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

use crate::sink::direct::{NvDirectEventSink, NvDirectEventSinkFn};
#[cfg(target_arch = "wasm32")]
use crate::sink::SurfaceToken;

static RUST_MODULE_EVENT_SINK_SEQ: AtomicUsize = AtomicUsize::new(0);
static RUST_MODULE_EVENT_SINK_CTX: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static RUST_MODULE_EVENT_SINK_FN: AtomicUsize = AtomicUsize::new(0);

/// Installs the active [`NvDirectEventSink`] used by [`rust_module_event_sink`] for `impl = "rust"`
/// push events (lock-free seqlock, zero allocations, tear-free `(emit_fn, sink_ctx)` snapshots).
///
/// Called automatically by [`crate::export_rust_module_runtime!`] when a per-module `cdylib` loads
/// against `libnv_runtime` and by `DirectEventHub::global()` for in-process Rust runtimes.
#[inline]
pub fn set_rust_module_event_sink(sink: NvDirectEventSink) {
    let seq = loop {
        let cur = RUST_MODULE_EVENT_SINK_SEQ.load(Ordering::Relaxed);
        if (cur & 1) == 0
            && RUST_MODULE_EVENT_SINK_SEQ
                .compare_exchange_weak(
                    cur,
                    cur.wrapping_add(1),
                    Ordering::Acquire,
                    Ordering::Relaxed,
                )
                .is_ok()
        {
            break cur;
        }
        core::hint::spin_loop();
    };
    let addr = sink.emit_fn.map_or(0usize, |f| f as usize);
    if addr == 0 {
        RUST_MODULE_EVENT_SINK_FN.store(0, Ordering::Release);
        RUST_MODULE_EVENT_SINK_CTX.store(sink.sink_ctx, Ordering::Release);
    } else {
        RUST_MODULE_EVENT_SINK_CTX.store(sink.sink_ctx, Ordering::Release);
        RUST_MODULE_EVENT_SINK_FN.store(addr, Ordering::Release);
    }
    RUST_MODULE_EVENT_SINK_SEQ.store(seq.wrapping_add(2), Ordering::Release);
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

/// Returns the active [`NvDirectEventSink`] for `impl = "rust"` push events (lock-free seqlock,
/// zero allocations, tear-free `(emit_fn, sink_ctx)` snapshot).
///
/// On native targets this points to `libnv_runtime`'s `nv_runtime_direct_event_emit` (installed at
/// module load or by `DirectEventHub::global()`). On `wasm32` it defaults to the `nv_direct`
/// `nv_wasm_direct_event_emit` host import unless overridden via [`set_rust_module_event_sink`].
#[inline]
#[must_use]
pub fn rust_module_event_sink() -> NvDirectEventSink {
    let (addr, sink_ctx) = loop {
        let s1 = RUST_MODULE_EVENT_SINK_SEQ.load(Ordering::Acquire);
        if (s1 & 1) != 0 {
            core::hint::spin_loop();
            continue;
        }
        let addr = RUST_MODULE_EVENT_SINK_FN.load(Ordering::Acquire);
        let sink_ctx = RUST_MODULE_EVENT_SINK_CTX.load(Ordering::Acquire);
        let s2 = RUST_MODULE_EVENT_SINK_SEQ.load(Ordering::Relaxed);
        if s1 == s2 {
            break (addr, sink_ctx);
        }
        core::hint::spin_loop();
    };
    if addr != 0 {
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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use core::sync::atomic::AtomicBool;
    use std::sync::Arc;

    use super::*;
    use crate::host::HostServiceId;
    use crate::sink::SurfaceToken;

    unsafe extern "C" fn sink_a(
        _ctx: *mut c_void,
        _target: SurfaceToken,
        _service: HostServiceId,
        _event_id: u32,
        _flags: u32,
        _ptr: *const u8,
        _len: usize,
    ) -> i32 {
        1
    }

    unsafe extern "C" fn sink_b(
        _ctx: *mut c_void,
        _target: SurfaceToken,
        _service: HostServiceId,
        _event_id: u32,
        _flags: u32,
        _ptr: *const u8,
        _len: usize,
    ) -> i32 {
        2
    }

    struct RestoreGuard(NvDirectEventSink);
    impl Drop for RestoreGuard {
        fn drop(&mut self) {
            set_rust_module_event_sink(self.0);
        }
    }

    #[test]
    fn rust_module_event_sink_swap_and_clear_never_tears_fn_and_ctx() {
        let _restore = RestoreGuard(rust_module_event_sink());
        const CTX_A_ADDR: usize = 0x1111;
        const CTX_B_ADDR: usize = 0x2222;
        let fn_a = sink_a as *const () as usize;
        let fn_b = sink_b as *const () as usize;
        let done = Arc::new(AtomicBool::new(false));
        let done_r = Arc::clone(&done);

        let reader = std::thread::spawn(move || {
            let mut reads = 0usize;
            while !done_r.load(Ordering::Relaxed) || reads < 10_000 {
                let s = rust_module_event_sink();
                let f = s.emit_fn.map_or(0usize, |p| p as usize);
                let c = s.sink_ctx as usize;
                if f == 0 {
                    assert_eq!(c, 0, "cleared sink had non-null ctx");
                } else if f == fn_a {
                    assert_eq!(c, CTX_A_ADDR, "sink_a paired with wrong ctx");
                } else if f == fn_b {
                    assert_eq!(c, CTX_B_ADDR, "sink_b paired with wrong ctx");
                }
                reads += 1;
            }
        });

        for _ in 0..25_000 {
            set_rust_module_event_sink(NvDirectEventSink {
                sink_ctx: CTX_A_ADDR as *mut c_void,
                emit_fn: Some(sink_a),
            });
            set_rust_module_event_sink(NvDirectEventSink {
                sink_ctx: CTX_B_ADDR as *mut c_void,
                emit_fn: Some(sink_b),
            });
            set_rust_module_event_sink(NvDirectEventSink::EMPTY);
        }
        done.store(true, Ordering::Relaxed);
        assert!(reader.join().is_ok());
    }
}
