//! Cross-boundary direct-FFI bridges shared by `wasm32` hosts and `dart:ffi` async listeners:
//! - On `wasm32`: imported `"nv_direct"` callback trampolines (`wasm_bytes_sink_trampoline`,
//!   `wasm_async_done_trampoline`) and 8-byte-aligned linear-memory allocator (`wasm_direct_alloc`,
//!   `wasm_direct_free`, `export_wasm_direct_alloc!`).
//! - On native targets: atomic single-shot owned-copy async bridge (`direct_async_copy_*`) that
//!   copies borrowed `(ptr, len)` slices synchronously on the completing OS thread before invoking
//!   an asynchronous listener (e.g. Dart `NativeCallable.listener`).

#[cfg(target_arch = "wasm32")]
mod wasm {
    use core::alloc::Layout;
    use core::ffi::c_void;

    #[link(wasm_import_module = "nv_direct")]
    unsafe extern "C" {
        fn nv_wasm_bytes_sink(cb_id: u32, ptr: *const u8, len: usize);
        fn nv_wasm_async_done(
            cb_id: u32,
            request_id: u64,
            status: i32,
            ptr: *const u8,
            len: usize,
        );
    }

    /// `NvBytesSink` trampoline forwarding `(user_ctx as u32, ptr, len)` to the imported
    /// `nv_direct::nv_wasm_bytes_sink` host function.
    ///
    /// # Safety
    /// `ptr` must be valid for `len` bytes when `len > 0`; `user_ctx` must carry the integer
    /// callback handle registered in the host's `DirectWasmHost`.
    pub unsafe extern "C" fn wasm_bytes_sink_trampoline(
        user_ctx: *mut c_void,
        ptr: *const u8,
        len: usize,
    ) {
        let cb_id = user_ctx as usize as u32;
        // SAFETY: Host provides `nv_direct::nv_wasm_bytes_sink` and consumes `(ptr, len)`
        // strictly synchronously during this call.
        unsafe { nv_wasm_bytes_sink(cb_id, ptr, len) };
    }

    /// `NvAsyncBytesDone` trampoline forwarding `(user_ctx as u32, request_id, status, ptr, len)`
    /// to the imported `nv_direct::nv_wasm_async_done` host function.
    ///
    /// # Safety
    /// `ptr` must be valid for `len` bytes when `len > 0`; `user_ctx` must carry the integer
    /// callback handle registered in the host's `DirectWasmHost`.
    pub unsafe extern "C" fn wasm_async_done_trampoline(
        user_ctx: *mut c_void,
        request_id: u64,
        status: i32,
        ptr: *const u8,
        len: usize,
    ) {
        let cb_id = user_ctx as usize as u32;
        // SAFETY: Host provides `nv_direct::nv_wasm_async_done` and copies `(ptr, len)`
        // strictly synchronously during this call.
        unsafe { nv_wasm_async_done(cb_id, request_id, status, ptr, len) };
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

/// Exports `nv_hybrid_alloc` and `nv_hybrid_free` on `wasm32` `cdylib` crates so JS/TS hosts
/// (`DirectWasmHost` scratch and spills) can allocate and release linear-memory argument/out buffers.
#[macro_export]
macro_rules! export_wasm_direct_alloc {
    () => {
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn nv_hybrid_alloc(len: usize) -> *mut u8 {
            $crate::wasm_direct_alloc(len)
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_hybrid_free(ptr: *mut u8, len: usize) {
            // SAFETY: Caller passes `(ptr, len)` allocated by `nv_hybrid_alloc`.
            unsafe { $crate::wasm_direct_free(ptr, len) };
        }
    };
}

#[cfg(not(target_arch = "wasm32"))]
mod async_copy {
    use core::cell::UnsafeCell;
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicU8, Ordering};

    use crate::host::{HostRequestId, NvOwnedBuf, NvSharedBytes};
    use crate::runtime::NvHostInvokeCompleteFn;

    use super::super::direct::NvModStatus;

    const BIT_CONSUMED: u8 = 1 << 0;
    const BIT_TRAMPOLINE_DONE: u8 = 1 << 1;
    const BIT_CALLER_DONE: u8 = 1 << 2;
    const BIT_CLOSED: u8 = 1 << 3;
    const BIT_IN_USE: u8 = 1 << 4;

    const POOL_CAP: usize = 16;
    const HEAP_SLOT: u8 = 0xFF;

    struct BridgeFields {
        listener: Option<NvHostInvokeCompleteFn>,
        listener_ctx: *mut c_void,
    }

    struct AsyncCopyBridge {
        fields: UnsafeCell<BridgeFields>,
        state: AtomicU8,
        pool_slot: u8,
    }

    // SAFETY: `fields` is written exclusively while holding `BIT_IN_USE` before publishing the
    // slot pointer, read only once before setting `BIT_TRAMPOLINE_DONE`, and cleared before
    // releasing `state` back to `0`.
    unsafe impl Sync for AsyncCopyBridge {}
    // SAFETY: `listener_ctx` is only handed back to `listener`, which the caller of
    // `direct_async_copy_create` allows to run on any thread; nothing else is tied to a thread.
    unsafe impl Send for AsyncCopyBridge {}

    impl AsyncCopyBridge {
        const fn empty_slot(idx: u8) -> Self {
            Self {
                fields: UnsafeCell::new(BridgeFields {
                    listener: None,
                    listener_ctx: core::ptr::null_mut(),
                }),
                state: AtomicU8::new(0),
                pool_slot: idx,
            }
        }
    }

    static INLINE_POOL: [AsyncCopyBridge; POOL_CAP] = [
        AsyncCopyBridge::empty_slot(0),
        AsyncCopyBridge::empty_slot(1),
        AsyncCopyBridge::empty_slot(2),
        AsyncCopyBridge::empty_slot(3),
        AsyncCopyBridge::empty_slot(4),
        AsyncCopyBridge::empty_slot(5),
        AsyncCopyBridge::empty_slot(6),
        AsyncCopyBridge::empty_slot(7),
        AsyncCopyBridge::empty_slot(8),
        AsyncCopyBridge::empty_slot(9),
        AsyncCopyBridge::empty_slot(10),
        AsyncCopyBridge::empty_slot(11),
        AsyncCopyBridge::empty_slot(12),
        AsyncCopyBridge::empty_slot(13),
        AsyncCopyBridge::empty_slot(14),
        AsyncCopyBridge::empty_slot(15),
    ];

    /// Releases an inline pool slot or heap-allocated bridge once both sides are finished.
    ///
    /// # Safety
    /// Caller must hold exclusive final ownership of `ptr`.
    #[inline]
    unsafe fn release_bridge(ptr: *mut AsyncCopyBridge) {
        // SAFETY: Exclusive final owner.
        let slot = unsafe { (*ptr).pool_slot };
        if slot == HEAP_SLOT {
            // SAFETY: Allocated via `Box::into_raw` when inline pool was full.
            drop(unsafe { Box::from_raw(ptr) });
        } else {
            // SAFETY: Exclusive owner clearing fields before releasing slot back to `0`.
            unsafe {
                (*(*ptr).fields.get()) = BridgeFields {
                    listener: None,
                    listener_ctx: core::ptr::null_mut(),
                };
                (*ptr).state.store(0, Ordering::Release);
            }
        }
    }

    /// Allocates an atomic single-shot async bridge forwarding to `listener(listener_ctx, …)`
    /// with an owned [`NvOwnedBuf`] payload (zero Rust heap allocations up to 16 concurrent calls).
    ///
    /// Returns `NULL` if `listener` is `None`.
    ///
    /// # Safety
    /// When `listener` is `Some`, `(listener, listener_ctx)` must remain valid to invoke once from
    /// any thread until either the listener runs or [`direct_async_copy_after_start`] reports that
    /// cancellation prevented invocation.
    pub unsafe extern "C" fn direct_async_copy_create(
        listener: Option<NvHostInvokeCompleteFn>,
        listener_ctx: *mut c_void,
    ) -> *mut c_void {
        let Some(listener) = listener else {
            return core::ptr::null_mut();
        };
        for slot in &INLINE_POOL {
            if slot
                .state
                .compare_exchange(0, BIT_IN_USE, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                // SAFETY: We hold exclusive ownership of this pool slot until publishing it.
                unsafe {
                    (*slot.fields.get()) = BridgeFields {
                        listener: Some(listener),
                        listener_ctx,
                    };
                }
                return (slot as *const AsyncCopyBridge).cast_mut().cast();
            }
        }
        let boxed = Box::new(AsyncCopyBridge {
            fields: UnsafeCell::new(BridgeFields {
                listener: Some(listener),
                listener_ctx,
            }),
            state: AtomicU8::new(BIT_IN_USE),
            pool_slot: HEAP_SLOT,
        });
        Box::into_raw(boxed).cast()
    }

    /// `NvAsyncBytesDone` trampoline that promotes `(ptr, len)` synchronously on the completing
    /// thread into a single-allocation [`NvOwnedBuf`] (`NvSharedBytes`, zero alloc on empty) and
    /// transfers ownership to the asynchronous listener (`NvHostInvokeCompleteFn`).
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
        let bridge_ptr = user_ctx.cast::<AsyncCopyBridge>();
        // SAFETY: `bridge_ptr` stays live until both `BIT_TRAMPOLINE_DONE` and `BIT_CALLER_DONE`.
        let bridge = unsafe { &*bridge_ptr };
        let prev = bridge.state.fetch_or(BIT_CONSUMED, Ordering::AcqRel);
        if (prev & BIT_CONSUMED) != 0 {
            return;
        }
        if (prev & BIT_CLOSED) == 0 {
            let (out_status, owned_buf) =
                if len > isize::MAX as usize || (len > 0 && ptr.is_null()) {
                    (NvModStatus::Codec.as_i32(), NvOwnedBuf::EMPTY)
                } else if len == 0 {
                    (status, NvOwnedBuf::EMPTY)
                } else {
                    // SAFETY: Caller guarantees `(ptr, len)` is readable for `len` bytes.
                    let slice = unsafe { core::slice::from_raw_parts(ptr, len) };
                    match NvSharedBytes::try_from_slice(slice) {
                        Some(shared) => (status, shared.into_owned_buf()),
                        None => (NvModStatus::InternalError.as_i32(), NvOwnedBuf::EMPTY),
                    }
                };
            // SAFETY: Fields are immutable while `BIT_TRAMPOLINE_DONE == 0`.
            let fields = unsafe { &*bridge.fields.get() };
            if let Some(listener) = fields.listener {
                let listener_ctx = fields.listener_ctx;
                // SAFETY: Ownership of `owned_buf` transfers to `listener`.
                unsafe { listener(listener_ctx, HostRequestId(request_id), out_status, owned_buf) };
            } else {
                // SAFETY: No listener; release owned buffer.
                unsafe { owned_buf.release_now() };
            }
        }
        let done_prev = bridge.state.fetch_or(BIT_TRAMPOLINE_DONE, Ordering::AcqRel);
        if (done_prev & BIT_CALLER_DONE) != 0 {
            // SAFETY: Both caller and trampoline finished using `bridge_ptr`.
            unsafe { release_bridge(bridge_ptr) };
        }
    }

    /// Completes the caller side of an async start call:
    /// - When `start_failed == 0`, releases the caller's ownership reference and returns `0`.
    /// - When `start_failed != 0`, attempts to cancel the bridge before the trampoline runs;
    ///   returns `0` if the listener was NOT invoked, or `1` if the trampoline already fired.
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
        let ptr = bridge_ptr.cast::<AsyncCopyBridge>();
        // SAFETY: Caller holds its reference until setting `BIT_CALLER_DONE`.
        let bridge = unsafe { &*ptr };
        if start_failed != 0
            && bridge
                .state
                .compare_exchange(
                    BIT_IN_USE,
                    BIT_IN_USE | BIT_CALLER_DONE | BIT_CLOSED,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok()
        {
            // SAFETY: Start failed before trampoline ran; C-ABI guarantees no later completion.
            unsafe { release_bridge(ptr) };
            return 0;
        }
        let prev = bridge.state.fetch_or(BIT_CALLER_DONE, Ordering::AcqRel);
        if (prev & BIT_TRAMPOLINE_DONE) != 0 {
            // SAFETY: Both caller and trampoline finished using `ptr`.
            unsafe { release_bridge(ptr) };
        }
        if start_failed != 0 && (prev & BIT_CONSUMED) != 0 {
            1
        } else {
            0
        }
    }

    /// Releases an [`NvOwnedBuf`] immediately if `buf.release` is non-null.
    ///
    /// # Safety
    /// `buf` must be released at most once.
    pub unsafe extern "C" fn direct_async_release_buf(buf: NvOwnedBuf) {
        // SAFETY: Forwarded single-release contract.
        unsafe { buf.release_now() };
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use async_copy::{
    direct_async_copy_after_start, direct_async_copy_create, direct_async_copy_trampoline,
    direct_async_release_buf,
};
