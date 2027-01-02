//! Synchronous inline dispatch ([`DirectWireDispatcher::call_sync`]) with zero shared-sink
//! contention, zero extra reply copy, and UAF-proof TLS callback routing.

use core::cell::Cell;
use core::ffi::c_void;
use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::Ordering;

use nativeview_abi::{DirectWireBridgeRegistry, InterfaceId, NvModStatus, sink_bytes};

use super::{DirectWireDispatcher, Shared, invoke_cancel, next_internal_call_id};

/// Releases one reserved `Shared::in_flight` slot for synchronous calls on return or unwind.
struct SyncInFlightGuard<'a>(&'a Shared);

impl Drop for SyncInFlightGuard<'_> {
    fn drop(&mut self) {
        self.0.in_flight.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Clone, Copy)]
struct SyncReplySlot {
    internal_id: u64,
    max_reply_bytes: usize,
    ctx: *mut c_void,
    invoke: fn(*mut c_void, i32, &[u8]),
}

thread_local! {
    /// Active inline sync call on the current thread. Using a TLS slot instead of passing a stack
    /// pointer via `done_ctx` guarantees a rogue async bridge that fires `on_done` on another
    /// thread or after `call_sync` returns can never cause a use-after-free.
    static ACTIVE_SYNC_CALL: Cell<Option<SyncReplySlot>> = const { Cell::new(None) };
}

struct ActiveSyncGuard {
    prev: Option<SyncReplySlot>,
}

impl ActiveSyncGuard {
    fn install(slot: SyncReplySlot) -> Self {
        let prev = ACTIVE_SYNC_CALL.with(|cell| cell.replace(Some(slot)));
        Self { prev }
    }
}

impl Drop for ActiveSyncGuard {
    fn drop(&mut self) {
        let prev = self.prev.take();
        ACTIVE_SYNC_CALL.with(|cell| cell.set(prev));
    }
}

unsafe extern "C" fn on_sync_call_done(
    _user_ctx: *mut c_void,
    internal_id: u64,
    status: i32,
    ptr: *const u8,
    len: usize,
) {
    // Never unwind across an `extern "C"` boundary into host/bridge code.
    let _ = nativeview_abi::catch_unwind_contained(|| {
        let Some(slot) = ACTIVE_SYNC_CALL.with(Cell::take) else {
            return;
        };
        if slot.internal_id != internal_id {
            ACTIVE_SYNC_CALL.with(|cell| cell.set(Some(slot)));
            return;
        }
        // SAFETY: Direct-FFI callee guarantees `(ptr, len)` is valid for reads during this call.
        match unsafe { sink_bytes(ptr, len) } {
            Some(bytes) if bytes.len() <= slot.max_reply_bytes => {
                (slot.invoke)(slot.ctx, status, bytes);
            }
            Some(_) => (slot.invoke)(slot.ctx, NvModStatus::InvalidArg.as_i32(), &[]),
            None => (slot.invoke)(slot.ctx, NvModStatus::Codec.as_i32(), &[]),
        }
    });
}

impl DirectWireDispatcher {
    /// Synchronously dispatches `method_id` of `interface_id` and invokes `on_reply` inline
    /// with `(status, payload)` — zero shared-sink contention and zero extra reply copy.
    ///
    /// Rejects (and immediately cancels) any bridge that tries to complete asynchronously on a
    /// sync call with [`NvModStatus::Unsupported`], and rejects calls on a stopped dispatcher
    /// with [`NvModStatus::Cancelled`] without consulting policy or touching the host registry.
    pub fn call_sync<F, R>(
        &self,
        interface_id: InterfaceId,
        expected_schema_hash: Option<u64>,
        method_id: u32,
        req: &[u8],
        on_reply: F,
    ) -> R
    where
        F: FnOnce(i32, &[u8]) -> R,
    {
        if self.is_stopped() {
            return on_reply(NvModStatus::Cancelled.as_i32(), &[]);
        }
        let shared = &self.shared;
        let (ops, schema_hash, keep_alive) =
            match self.resolve_target(interface_id, expected_schema_hash, method_id, req) {
                Ok(target) => target,
                Err(status) => return on_reply(status.as_i32(), &[]),
            };

        // Reserve an in-flight slot atomically so sync calls honor `max_in_flight` without
        // touching `state` or `in_flight_map()`.
        loop {
            if self.is_stopped() {
                return on_reply(NvModStatus::Cancelled.as_i32(), &[]);
            }
            let cur = shared.in_flight.load(Ordering::Acquire);
            if cur >= shared.config.max_in_flight {
                return on_reply(NvModStatus::IoError.as_i32(), &[]);
            }
            if shared
                .in_flight
                .compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                break;
            }
        }
        let in_flight_guard = SyncInFlightGuard(shared);
        if self.is_stopped() {
            drop(in_flight_guard);
            drop(keep_alive);
            return on_reply(NvModStatus::Cancelled.as_i32(), &[]);
        }

        struct SyncState<F, R> {
            on_reply: Option<F>,
            result: Option<R>,
            panic: Option<Box<dyn Any + Send>>,
        }
        fn trampoline<F: FnOnce(i32, &[u8]) -> R, R>(ctx: *mut c_void, status: i32, bytes: &[u8]) {
            // SAFETY: `ctx` points to `sync_state` on the current thread's stack while
            // `ActiveSyncGuard` is live; `on_sync_call_done` takes the slot before invoking.
            let state = unsafe { &mut *ctx.cast::<SyncState<F, R>>() };
            if let Some(cb) = state.on_reply.take() {
                match catch_unwind(AssertUnwindSafe(|| cb(status, bytes))) {
                    Ok(r) => state.result = Some(r),
                    Err(p) => state.panic = Some(p),
                }
            }
        }

        let internal_id = next_internal_call_id();
        let mut sync_state = SyncState {
            on_reply: Some(on_reply),
            result: None,
            panic: None,
        };
        let slot = SyncReplySlot {
            internal_id,
            max_reply_bytes: shared.config.max_reply_bytes,
            ctx: core::ptr::from_mut(&mut sync_state).cast(),
            invoke: trampoline::<F, R>,
        };
        let active_guard = ActiveSyncGuard::install(slot);

        // SAFETY: `keep_alive` pins `ops` and its `host_ctx` for the synchronous dispatch;
        // `done_ctx` is null so no stack pointer ever crosses the C boundary.
        let rc = unsafe {
            DirectWireBridgeRegistry::global().invoke_with_call_id(
                internal_id,
                interface_id,
                schema_hash,
                ops,
                shared.surface,
                method_id,
                req,
                on_sync_call_done,
                core::ptr::null_mut(),
            )
        };
        drop(active_guard);

        if let Some(payload) = sync_state.panic.take() {
            drop(in_flight_guard);
            drop(keep_alive);
            resume_unwind(payload);
        }
        if let Some(result) = sync_state.result.take() {
            drop(in_flight_guard);
            drop(keep_alive);
            return result;
        }
        let status = if rc == 0 {
            // Bridge attempted to complete asynchronously on a sync call: cancel immediately
            // while `keep_alive` is still held and reject.
            invoke_cancel(internal_id, interface_id, schema_hash, ops, shared.surface);
            NvModStatus::Unsupported.as_i32()
        } else {
            rc
        };
        drop(in_flight_guard);
        drop(keep_alive);
        sync_state
            .on_reply
            .take()
            .expect("sync reply callback unused")(status, &[])
    }
}
