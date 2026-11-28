//! Cross-boundary direct-FFI bridges shared by `wasm32` hosts and `dart:ffi` async listeners:
//! - On `wasm32`: imported `"nve_direct"` callback trampolines (`wasm_bytes_sink_trampoline`,
//!   `wasm_async_done_trampoline`) and 8-byte-aligned linear-memory allocator (`wasm_direct_alloc`,
//!   `wasm_direct_free`, `export_wasm_direct_alloc!`).
//! - On native targets: atomic single-shot owned-copy async bridge (`direct_async_copy_*`) that
//!   copies borrowed `(ptr, len)` slices synchronously on the completing OS thread before invoking
//!   an asynchronous listener (e.g. Dart `NativeCallable.listener`).

#[cfg(target_arch = "wasm32")]
mod wasm {
    use core::alloc::Layout;
    use core::ffi::c_void;

    #[link(wasm_import_module = "nve_direct")]
    unsafe extern "C" {
        fn nve_wasm_bytes_sink(cb_id: u32, ptr: *const u8, len: usize);
        fn nve_wasm_async_done(
            cb_id: u32,
            request_id: u64,
            status: i32,
            ptr: *const u8,
            len: usize,
        );
    }

    /// `NveBytesSink` trampoline forwarding `(user_ctx as u32, ptr, len)` to the imported
    /// `nve_direct::nve_wasm_bytes_sink` host function.
    ///
    /// # Safety
    /// `ptr` must be valid for `len` bytes when `len > 0`; `user_ctx` must carry the integer
    /// callback handle registered in the host's `DirectWasmSinkTable`.
    pub unsafe extern "C" fn wasm_bytes_sink_trampoline(
        user_ctx: *mut c_void,
        ptr: *const u8,
        len: usize,
    ) {
        let cb_id = user_ctx as usize as u32;
        // SAFETY: Host provides `nve_direct::nve_wasm_bytes_sink` and consumes `(ptr, len)`
        // strictly synchronously during this call.
        unsafe { nve_wasm_bytes_sink(cb_id, ptr, len) };
    }

    /// `NveAsyncBytesDone` trampoline forwarding `(user_ctx as u32, request_id, status, ptr, len)`
    /// to the imported `nve_direct::nve_wasm_async_done` host function.
    ///
    /// # Safety
    /// `ptr` must be valid for `len` bytes when `len > 0`; `user_ctx` must carry the integer
    /// callback handle registered in the host's `DirectWasmSinkTable`.
    pub unsafe extern "C" fn wasm_async_done_trampoline(
        user_ctx: *mut c_void,
        request_id: u64,
        status: i32,
        ptr: *const u8,
        len: usize,
    ) {
        let cb_id = user_ctx as usize as u32;
        // SAFETY: Host provides `nve_direct::nve_wasm_async_done` and copies `(ptr, len)`
        // strictly synchronously during this call.
        unsafe { nve_wasm_async_done(cb_id, request_id, status, ptr, len) };
    }

    /// Allocates `len` 8-byte-aligned bytes in WASM linear memory (`null` on `len == 0` or OOM).
    #[must_use]
    pub fn wasm_direct_alloc(len: usize) -> *mut u8 {
        if len == 0 || len > isize::MAX as usize {
            return core::ptr::null_mut();
        }
        let Ok(layout) = Layout::from_size_align(len, 8) else {
            return core::ptr::null_mut();
        };
        // SAFETY: `layout.size() > 0` and alignment is a valid power of two.
        unsafe { std::alloc::alloc(layout) }
    }

    /// Releases a buffer previously returned by [`wasm_direct_alloc`].
    ///
    /// # Safety
    /// When `ptr` is non-null and `len > 0`, `(ptr, len)` must match a live allocation from
    /// [`wasm_direct_alloc`].
    pub unsafe fn wasm_direct_free(ptr: *mut u8, len: usize) {
        if ptr.is_null() || len == 0 || len > isize::MAX as usize {
            return;
        }
        if let Ok(layout) = Layout::from_size_align(len, 8) {
            // SAFETY: Caller guarantees `(ptr, len)` came from `wasm_direct_alloc`.
            unsafe { std::alloc::dealloc(ptr, layout) };
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use wasm::{
    wasm_async_done_trampoline, wasm_bytes_sink_trampoline, wasm_direct_alloc, wasm_direct_free,
};

/// Exports `nve_hybrid_alloc` and `nve_hybrid_free` on `wasm32` `cdylib` crates so JS/TS hosts
/// (`DirectWasmClient`) can allocate and release linear-memory argument/out buffers.
#[macro_export]
macro_rules! export_wasm_direct_alloc {
    () => {
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn nve_hybrid_alloc(len: usize) -> *mut u8 {
            $crate::wasm_direct_alloc(len)
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nve_hybrid_free(ptr: *mut u8, len: usize) {
            // SAFETY: Caller passes `(ptr, len)` allocated by `nve_hybrid_alloc`.
            unsafe { $crate::wasm_direct_free(ptr, len) };
        }
    };
}

#[cfg(not(target_arch = "wasm32"))]
mod async_copy {
    use core::alloc::Layout;
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicU8, Ordering};

    use super::super::direct::{NveAsyncBytesDone, NveModStatus};

    const BIT_CONSUMED: u8 = 1 << 0;
    const BIT_TRAMPOLINE_DONE: u8 = 1 << 1;
    const BIT_CALLER_DONE: u8 = 1 << 2;
    const BIT_CLOSED: u8 = 1 << 3;

    struct AsyncCopyBridge {
        listener: NveAsyncBytesDone,
        listener_ctx: *mut c_void,
        state: AtomicU8,
    }

    /// Allocates an atomic single-shot async copy bridge forwarding to `listener(listener_ctx, …)`.
    ///
    /// Returns `NULL` if `listener` is `None`.
    ///
    /// # Safety
    /// When `listener` is `Some`, `(listener, listener_ctx)` must remain valid to invoke once from
    /// any thread until either the listener runs or [`direct_async_copy_after_start`] reports that
    /// cancellation prevented invocation.
    pub unsafe extern "C" fn direct_async_copy_create(
        listener: Option<NveAsyncBytesDone>,
        listener_ctx: *mut c_void,
    ) -> *mut c_void {
        let Some(listener) = listener else {
            return core::ptr::null_mut();
        };
        let boxed = Box::new(AsyncCopyBridge {
            listener,
            listener_ctx,
            state: AtomicU8::new(0),
        });
        Box::into_raw(boxed).cast()
    }

    /// `NveAsyncBytesDone` trampoline that copies `(ptr, len)` synchronously on the completing thread
    /// into an owned heap block (released by the listener via [`direct_async_copy_free_bytes`]) and
    /// forwards that owned pointer to the asynchronous listener.
    ///
    /// # Safety
    /// `user_ctx` must be a live bridge pointer returned by [`direct_async_copy_create`].
    pub unsafe extern "C" fn direct_async_copy_trampoline(
        user_ctx: *mut c_void,
        request_id: u64,
        status: i32,
        ptr: *const u8,
        len: usize,
    ) {
        if user_ctx.is_null() {
            return;
        }
        // SAFETY: `user_ctx` points to a live `AsyncCopyBridge` until both `BIT_TRAMPOLINE_DONE`
        // and `BIT_CALLER_DONE` are set.
        let bridge = unsafe { &*user_ctx.cast::<AsyncCopyBridge>() };
        let prev = bridge.state.fetch_or(BIT_CONSUMED, Ordering::AcqRel);
        if (prev & BIT_CONSUMED) != 0 {
            return;
        }
        if (prev & BIT_CLOSED) == 0 {
            let (out_status, copy_ptr, copy_len) =
                if len > isize::MAX as usize || (len > 0 && ptr.is_null()) {
                    (NveModStatus::Codec.as_i32(), core::ptr::null(), 0usize)
                } else if len == 0 {
                    (status, core::ptr::null(), 0usize)
                } else if let Ok(layout) = Layout::from_size_align(len, 1) {
                    // SAFETY: `layout.size() > 0` and valid alignment 1.
                    let dst = unsafe { std::alloc::alloc(layout) };
                    if dst.is_null() {
                        (NveModStatus::InternalError.as_i32(), core::ptr::null(), 0usize)
                    } else {
                        // SAFETY: Caller guarantees `(ptr, len)` is readable for `len` bytes.
                        unsafe { core::ptr::copy_nonoverlapping(ptr, dst, len) };
                        (status, dst.cast_const(), len)
                    }
                } else {
                    (NveModStatus::Codec.as_i32(), core::ptr::null(), 0usize)
                };
            let listener = bridge.listener;
            let listener_ctx = bridge.listener_ctx;
            // SAFETY: Listener remains live while `BIT_CLOSED == 0` and frees `(copy_ptr, copy_len)`.
            unsafe { listener(listener_ctx, request_id, out_status, copy_ptr, copy_len) };
        }
        let done_prev = bridge.state.fetch_or(BIT_TRAMPOLINE_DONE, Ordering::AcqRel);
        if (done_prev & BIT_CALLER_DONE) != 0 {
            // SAFETY: Both caller and trampoline finished using `bridge`.
            drop(unsafe { Box::from_raw(user_ctx.cast::<AsyncCopyBridge>()) });
        }
    }

    /// Completes the caller side of an async start call:
    /// - When `start_failed == 0`, releases the caller's ownership reference and returns `0`.
    /// - When `start_failed != 0`, attempts to cancel the bridge before the trampoline runs;
    ///   returns `0` if the listener was NOT invoked (safe for caller to close it immediately), or
    ///   `1` if the trampoline already fired synchronously (listener will deliver and close itself).
    ///
    /// # Safety
    /// `bridge_ptr` must be a live bridge pointer returned by [`direct_async_copy_create`] and
    /// called at most once.
    pub unsafe extern "C" fn direct_async_copy_after_start(
        bridge_ptr: *mut c_void,
        start_failed: u8,
    ) -> u8 {
        if bridge_ptr.is_null() {
            return 0;
        }
        // SAFETY: Caller holds its reference until setting `BIT_CALLER_DONE`.
        let bridge = unsafe { &*bridge_ptr.cast::<AsyncCopyBridge>() };
        if start_failed != 0
            && bridge
                .state
                .compare_exchange(
                    0,
                    BIT_CALLER_DONE | BIT_CLOSED,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok()
        {
            // SAFETY: Start failed before the trampoline ran; C-ABI contract guarantees no later
            // completion after a failed start.
            drop(unsafe { Box::from_raw(bridge_ptr.cast::<AsyncCopyBridge>()) });
            return 0;
        }
        let prev = bridge.state.fetch_or(BIT_CALLER_DONE, Ordering::AcqRel);
        if (prev & BIT_TRAMPOLINE_DONE) != 0 {
            // SAFETY: Both caller and trampoline finished using `bridge`.
            drop(unsafe { Box::from_raw(bridge_ptr.cast::<AsyncCopyBridge>()) });
        }
        if start_failed != 0 && (prev & BIT_CONSUMED) != 0 {
            1
        } else {
            0
        }
    }

    /// Releases an owned byte buffer allocated by [`direct_async_copy_trampoline`].
    ///
    /// # Safety
    /// When `ptr` is non-null and `len > 0`, `(ptr, len)` must come from
    /// [`direct_async_copy_trampoline`].
    pub unsafe extern "C" fn direct_async_copy_free_bytes(ptr: *const u8, len: usize) {
        if ptr.is_null() || len == 0 || len > isize::MAX as usize {
            return;
        }
        if let Ok(layout) = Layout::from_size_align(len, 1) {
            // SAFETY: `(ptr, len)` was allocated with `Layout::from_size_align(len, 1)`.
            unsafe { std::alloc::dealloc(ptr.cast_mut(), layout) };
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use async_copy::{
    direct_async_copy_after_start, direct_async_copy_create, direct_async_copy_free_bytes,
    direct_async_copy_trampoline,
};
