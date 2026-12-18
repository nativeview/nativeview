//! Host-side service invocation, async completion delivery, `owner_tag`-isolated cancellation,
//! DirectWireBridge fallback, and host event observer plumbing for [`super::RuntimeHostRouter`].

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    DirectHostRegistry, DirectWireBridgeRegistry, HostOpsKeepAlive, HostRequestId, HostServiceId,
    InterfaceId, NvBufferSlice, NvHostInvokeCompleteFn, NvHostStatus, NvModStatus, SurfaceToken,
};
use nativeview_host_services::{CompletionSink, InvokeResult};

use super::host_events::{direct_bridge_on_done, mod_status_to_host_status, write_reply_to_out_buf};
use super::{AcquiredBackend, HostRouterShared};

/// Bit 62 distinguishes host-side caller request IDs from app-side unscoped IDs (bit 63 = 0,
/// bit 62 = 0) and app-side owner-scoped IDs (bit 63 = 1).
pub(super) const HOST_CALLER_ID_BIT: u64 = 1u64 << 62;
const HOST_CALLER_SEQ_MASK: u64 = (1u64 << 62) - 1;

/// Number of inline in-flight host-caller slots kept without heap allocation.
const INLINE_CALLER_SLOTS: usize = 16;

/// Host-side async completion target `(cb, ctx)`.
#[derive(Clone, Copy)]
pub(super) struct HostCompletionTarget {
    pub(super) cb: NvHostInvokeCompleteFn,
    pub(super) ctx: *mut c_void,
}

// SAFETY: Host guarantees `cb(ctx, ...)` is thread-safe and valid until completion or cancellation.
unsafe impl Send for HostCompletionTarget {}
// SAFETY: Host guarantees `cb(ctx, ...)` is thread-safe and valid until completion or cancellation.
unsafe impl Sync for HostCompletionTarget {}

/// Stack buffer descriptor temporarily attached to a `CallerEntry` while a DirectWireBridge call
/// is executing inline, allowing synchronous bridge completions to copy straight into the caller's
/// `out_buf` with zero heap allocations.
struct SyncOutBuf {
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
    status: i32,
    completed: bool,
}

// SAFETY: Only accessed while holding `HostCallerSlots::inner` mutex, and cleared by `SyncOutGuard`
// under that same mutex before `SyncOutBuf` leaves the caller's stack frame.
unsafe impl Send for SyncOutBuf {}

struct DirectBridgeCancel {
    interface_id: InterfaceId,
    schema_hash: u64,
    ops: *const c_void,
    surface: SurfaceToken,
    _keep_alive: HostOpsKeepAlive,
}

// SAFETY: `ops` is an immutable C function-pointer table kept alive by `_keep_alive`.
unsafe impl Send for DirectBridgeCancel {}

struct CallerEntry {
    request_id: u64,
    owner_tag: u64,
    target: Option<HostCompletionTarget>,
    sync_out: Option<*mut SyncOutBuf>,
    direct_cancel: Option<DirectBridgeCancel>,
    provider_sink: Option<CompletionSink>,
}

// SAFETY: `sync_out` is only dereferenced while holding `HostCallerSlots::inner` mutex and cleared
// by `SyncOutGuard` before the stack frame exits; all other fields are `Send`.
unsafe impl Send for CallerEntry {}

struct CallerSlotsInner {
    inline: [Option<CallerEntry>; INLINE_CALLER_SLOTS],
    overflow: Vec<CallerEntry>,
}

/// Inline-first table of in-flight host-side service requests (0 heap allocations up to 16
/// concurrent async host-side calls).
pub(super) struct HostCallerSlots {
    inner: Mutex<CallerSlotsInner>,
    in_flight: AtomicUsize,
    next_id: AtomicU64,
}

impl HostCallerSlots {
    pub(super) fn new() -> Self {
        let inner = Mutex::new(CallerSlotsInner {
            inline: [const { None }; INLINE_CALLER_SLOTS],
            overflow: Vec::new(),
        });
        // Prime OS mutex storage eagerly so even the first hot-path call allocates 0 bytes.
        drop(inner.lock());
        Self {
            inner,
            in_flight: AtomicUsize::new(0),
            next_id: AtomicU64::new(1),
        }
    }

    #[inline]
    pub(super) fn alloc_id(&self) -> u64 {
        loop {
            let seq = self.next_id.fetch_add(1, Ordering::Relaxed) & HOST_CALLER_SEQ_MASK;
            if seq != 0 {
                return seq | HOST_CALLER_ID_BIT;
            }
        }
    }

    #[inline]
    pub(super) fn in_flight_count(&self) -> usize {
        self.in_flight.load(Ordering::Acquire)
    }

    fn insert(&self, entry: CallerEntry) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = guard.inline.iter_mut().find(|s| s.is_none()) {
            *slot = Some(entry);
        } else {
            guard.overflow.push(entry);
        }
        self.in_flight.fetch_add(1, Ordering::AcqRel);
    }

    fn remove(&self, request_id: u64) -> Option<CallerEntry> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        for slot in &mut guard.inline {
            if let Some(ref entry) = *slot
                && entry.request_id == request_id
            {
                self.in_flight.fetch_sub(1, Ordering::AcqRel);
                return slot.take();
            }
        }
        if let Some(pos) = guard.overflow.iter().position(|e| e.request_id == request_id) {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            return Some(guard.overflow.swap_remove(pos));
        }
        None
    }

    fn clear_sync_out(&self, request_id: u64) -> bool {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        for slot in &mut guard.inline {
            if let Some(ref mut entry) = *slot
                && entry.request_id == request_id
            {
                entry.sync_out = None;
                return true;
            }
        }
        if let Some(entry) = guard.overflow.iter_mut().find(|e| e.request_id == request_id) {
            entry.sync_out = None;
            return true;
        }
        false
    }

    /// Completes `request_id` if it is a live host-side caller request.
    ///
    /// Returns `true` when resolved, or `false` when unknown/already completed.
    /// For synchronous DirectWireBridge completions (when `sync_out` is armed), copies bytes into
    /// the caller's stack buffer under the mutex and marks `sync_out.completed = true`.
    /// For asynchronous completions, drops the mutex FIRST and invokes `on_complete` with zero
    /// heap allocations.
    pub(super) fn complete(&self, request_id: u64, status: NvHostStatus, payload: &[u8]) -> bool {
        let async_entry = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let mut taken: Option<CallerEntry> = None;
            for slot in &mut guard.inline {
                if let Some(ref entry) = *slot
                    && entry.request_id == request_id
                {
                    taken = slot.take();
                    break;
                }
            }
            if taken.is_none()
                && let Some(pos) = guard.overflow.iter().position(|e| e.request_id == request_id)
            {
                taken = Some(guard.overflow.swap_remove(pos));
            }
            let Some(mut entry) = taken else {
                return false;
            };
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            if let Some(sync_ptr) = entry.sync_out.take() {
                // SAFETY: Holding `self.inner` mutex guarantees `SyncOutGuard` has not yet
                // cleared `sync_out` or exited the caller's stack frame.
                let sync = unsafe { &mut *sync_ptr };
                sync.status = write_reply_to_out_buf(
                    status,
                    payload,
                    sync.out_buf,
                    sync.out_cap,
                    sync.out_len,
                );
                sync.completed = true;
                return true;
            }
            entry
        };
        deliver_completion(async_entry, status.as_i32(), payload);
        true
    }

    /// Cancels either a single request (`request_id != 0`, matching `owner_tag`) or every in-flight
    /// request belonging to `owner_tag` (`request_id == 0`, `owner_tag != 0`), invoking bridge
    /// cancel sentinels and `on_complete(..., NV_HOST_CANCELLED, empty)` strictly outside locks.
    pub(super) fn cancel(&self, owner_tag: u64, request_id: u64) -> u32 {
        if request_id == 0 && owner_tag == 0 {
            return 0;
        }
        let mut inline_batch: [Option<CallerEntry>; INLINE_CALLER_SLOTS] =
            [const { None }; INLINE_CALLER_SLOTS];
        let mut inline_len = 0usize;
        let mut overflow_batch: Vec<CallerEntry> = Vec::new();
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let matches = |e: &CallerEntry| {
                if request_id != 0 {
                    e.request_id == request_id && e.owner_tag == owner_tag
                } else {
                    e.owner_tag == owner_tag
                }
            };
            for slot in &mut guard.inline {
                if slot.as_ref().is_some_and(matches) {
                    let entry = slot.take().expect("checked is_some");
                    self.in_flight.fetch_sub(1, Ordering::AcqRel);
                    inline_batch[inline_len] = Some(entry);
                    inline_len += 1;
                    if request_id != 0 {
                        break;
                    }
                }
            }
            if request_id == 0 || inline_len == 0 {
                let mut i = 0;
                while i < guard.overflow.len() {
                    if matches(&guard.overflow[i]) {
                        let entry = guard.overflow.swap_remove(i);
                        self.in_flight.fetch_sub(1, Ordering::AcqRel);
                        if inline_len < INLINE_CALLER_SLOTS {
                            inline_batch[inline_len] = Some(entry);
                            inline_len += 1;
                        } else {
                            overflow_batch.push(entry);
                        }
                        if request_id != 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
        }
        let total = (inline_len + overflow_batch.len()) as u32;
        for slot in &mut inline_batch[..inline_len] {
            if let Some(entry) = slot.take() {
                cancel_entry_unlocked(entry);
            }
        }
        for entry in overflow_batch {
            cancel_entry_unlocked(entry);
        }
        total
    }

    /// Cancels every remaining in-flight host-side request (used during `RuntimeHostRouter::shutdown`).
    pub(super) fn cancel_all(&self) -> u32 {
        let mut inline_batch: [Option<CallerEntry>; INLINE_CALLER_SLOTS] =
            [const { None }; INLINE_CALLER_SLOTS];
        let mut inline_len = 0usize;
        let overflow_batch: Vec<CallerEntry>;
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            for slot in &mut guard.inline {
                if let Some(entry) = slot.take() {
                    self.in_flight.fetch_sub(1, Ordering::AcqRel);
                    inline_batch[inline_len] = Some(entry);
                    inline_len += 1;
                }
            }
            let n = guard.overflow.len();
            if n > 0 {
                self.in_flight.fetch_sub(n, Ordering::AcqRel);
            }
            overflow_batch = std::mem::take(&mut guard.overflow);
        }
        let total = (inline_len + overflow_batch.len()) as u32;
        for slot in &mut inline_batch[..inline_len] {
            if let Some(entry) = slot.take() {
                cancel_entry_unlocked(entry);
            }
        }
        for entry in overflow_batch {
            cancel_entry_unlocked(entry);
        }
        total
    }
}

/// Guard removing a pre-registered `HostCallerSlots` entry unless disarmed on `Pending`.
struct HostCallerGuard<'a> {
    slots: &'a HostCallerSlots,
    request_id: u64,
    armed: bool,
}

impl<'a> HostCallerGuard<'a> {
    #[inline]
    fn new(slots: &'a HostCallerSlots, request_id: u64) -> Self {
        Self {
            slots,
            request_id,
            armed: true,
        }
    }

    #[inline]
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for HostCallerGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.slots.remove(self.request_id);
        }
    }
}

/// Guard ensuring `CallerEntry::sync_out` is always cleared before the stack `SyncOutBuf` drops.
struct SyncOutGuard<'a> {
    slots: &'a HostCallerSlots,
    request_id: u64,
    disarmed: bool,
}

impl Drop for SyncOutGuard<'_> {
    fn drop(&mut self) {
        if !self.disarmed {
            let _ = self.slots.clear_sync_out(self.request_id);
        }
    }
}

fn deliver_completion(entry: CallerEntry, status: i32, payload: &[u8]) {
    if let Some(ref sink) = entry.provider_sink {
        sink.finish_sync(entry.request_id);
    }
    if let Some(target) = entry.target {
        let slice = NvBufferSlice::from_slice(payload);
        let _ = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: Host guarantees `target.cb(target.ctx, ...)` is valid until completion or
            // cancellation; `slice` is borrowed strictly for the duration of this call.
            unsafe { (target.cb)(target.ctx, HostRequestId(entry.request_id), status, slice) };
        }));
    }
    // `entry` (including any `direct_cancel._keep_alive`) drops after callback delivery.
}

unsafe extern "C" fn ignore_direct_done(
    _: *mut c_void,
    _: u64,
    _: i32,
    _: *const u8,
    _: usize,
) {
}

fn cancel_entry_unlocked(mut entry: CallerEntry) {
    if let Some(ref dc) = entry.direct_cancel {
        let cancel_bytes = entry.request_id.to_le_bytes();
        // SAFETY: `dc._keep_alive` pins `dc.ops` for the duration of this call.
        let _ = unsafe {
            DirectWireBridgeRegistry::global().invoke_with_call_id(
                entry.request_id,
                dc.interface_id,
                dc.schema_hash,
                dc.ops,
                dc.surface,
                0,
                &cancel_bytes,
                ignore_direct_done,
                std::ptr::null_mut(),
            )
        };
    }
    // Never dereference a stale `sync_out` pointer during cancellation.
    entry.sync_out = None;
    deliver_completion(entry, NvHostStatus::Cancelled.as_i32(), &[]);
}

/// Core implementation of host-side `invoke_host_service` on [`HostRouterShared`].
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn invoke_from_host(
    shared: &Arc<HostRouterShared>,
    owner_tag: u64,
    service_id: HostServiceId,
    method_id: u32,
    request: NvBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
    out_request_id: *mut HostRequestId,
    on_complete: Option<NvHostInvokeCompleteFn>,
    complete_ctx: *mut c_void,
    surface_token: SurfaceToken,
) -> i32 {
    // SAFETY: Caller guarantees `request` is readable for `request.len` bytes when valid.
    let Some(req_bytes) = (unsafe { request.try_as_slice() }) else {
        if !out_len.is_null() {
            // SAFETY: Caller supplied a writable `out_len` pointer.
            unsafe { *out_len = 0 };
        }
        return NvHostStatus::InvalidArg.as_i32();
    };
    if !out_request_id.is_null() {
        // SAFETY: Caller supplied a writable `out_request_id` pointer.
        unsafe { *out_request_id = HostRequestId(0) };
    }
    let target = on_complete.map(|cb| HostCompletionTarget {
        cb,
        ctx: complete_ctx,
    });

    // 1. Try installed `RuntimeHostRouter` backend (`Callbacks` or `Provider`).
    let backend_rc = match shared.acquire_backend() {
        AcquiredBackend::None => NvHostStatus::Unsupported.as_i32(),
        AcquiredBackend::Callbacks(slot_guard) => {
            let cb = slot_guard.callbacks();
            if let Some(invoke_fn) = cb.invoke {
                let host_req_id = shared.host_caller_slots.alloc_id();
                shared.host_caller_slots.insert(CallerEntry {
                    request_id: host_req_id,
                    owner_tag,
                    target,
                    sync_out: None,
                    direct_cancel: None,
                    provider_sink: None,
                });
                let mut guard = HostCallerGuard::new(&shared.host_caller_slots, host_req_id);
                // SAFETY: `slot_guard` drains cross-thread clear/replace until this call returns.
                let rc = unsafe {
                    invoke_fn(
                        cb.host_ctx,
                        service_id.raw(),
                        method_id,
                        host_req_id,
                        request,
                        out_buf,
                        out_cap,
                        out_len,
                    )
                };
                if NvHostStatus::from_i32(rc) == NvHostStatus::Pending {
                    guard.disarm();
                    if !out_request_id.is_null() {
                        // SAFETY: Caller supplied a writable `out_request_id` pointer.
                        unsafe { *out_request_id = HostRequestId(host_req_id) };
                    }
                }
                rc
            } else {
                NvHostStatus::Unsupported.as_i32()
            }
        }
        AcquiredBackend::Provider(provider) => {
            let host_req_id = shared.host_caller_slots.alloc_id();
            shared.host_caller_slots.insert(CallerEntry {
                request_id: host_req_id,
                owner_tag,
                target,
                sync_out: None,
                direct_cancel: None,
                provider_sink: provider.host_completion_sink().cloned(),
            });
            let mut guard = HostCallerGuard::new(&shared.host_caller_slots, host_req_id);
            match provider.invoke_raw_with_id(service_id.raw(), method_id, host_req_id, req_bytes) {
                Ok(InvokeResult::Ready(bytes)) => {
                    drop(guard);
                    write_reply_to_out_buf(NvHostStatus::Ok, bytes.as_slice(), out_buf, out_cap, out_len)
                }
                Ok(InvokeResult::Pending { .. }) => {
                    guard.disarm();
                    if !out_len.is_null() {
                        // SAFETY: Caller supplied a writable `out_len` pointer.
                        unsafe { *out_len = 0 };
                    }
                    if !out_request_id.is_null() {
                        // SAFETY: Caller supplied a writable `out_request_id` pointer.
                        unsafe { *out_request_id = HostRequestId(host_req_id) };
                    }
                    NvHostStatus::Pending.as_i32()
                }
                Err(err) => {
                    if !out_len.is_null() {
                        // SAFETY: Caller supplied a writable `out_len` pointer.
                        unsafe { *out_len = 0 };
                    }
                    err.to_status().as_i32()
                }
            }
        }
    };

    if backend_rc != NvHostStatus::Unsupported.as_i32() {
        return backend_rc;
    }

    // 2. Fallback to Direct-FFI wire bridge when registered in `DirectHostRegistry`.
    if method_id == 0 {
        return NvHostStatus::InvalidArg.as_i32();
    }
    let iface = InterfaceId(service_id.raw());
    let Some((ops, schema_hash, keep_alive)) =
        DirectHostRegistry::global().acquire_by_interface_id(iface)
    else {
        return NvHostStatus::Unsupported.as_i32();
    };
    if DirectWireBridgeRegistry::global().get(iface, schema_hash).is_none() {
        return NvHostStatus::Unsupported.as_i32();
    }
    let router_token = shared.router_token();
    if router_token == 0 {
        return NvHostStatus::Cancelled.as_i32();
    }
    let host_req_id = shared.host_caller_slots.alloc_id();
    let mut sync_buf = SyncOutBuf {
        out_buf,
        out_cap,
        out_len,
        status: NvHostStatus::InternalError.as_i32(),
        completed: false,
    };
    shared.host_caller_slots.insert(CallerEntry {
        request_id: host_req_id,
        owner_tag,
        target,
        sync_out: Some(&mut sync_buf as *mut SyncOutBuf),
        direct_cancel: Some(DirectBridgeCancel {
            interface_id: iface,
            schema_hash,
            ops,
            surface: surface_token.canonicalize(),
            _keep_alive: keep_alive,
        }),
        provider_sink: None,
    });
    let mut sync_guard = SyncOutGuard {
        slots: &shared.host_caller_slots,
        request_id: host_req_id,
        disarmed: false,
    };
    // SAFETY: `ops` is pinned by `CallerEntry::direct_cancel._keep_alive` until completion or
    // cancellation; `router_token` is a non-dereferenced generational handle.
    let start_rc = unsafe {
        DirectWireBridgeRegistry::global().invoke_with_call_id(
            host_req_id,
            iface,
            schema_hash,
            ops,
            surface_token.canonicalize(),
            method_id,
            req_bytes,
            direct_bridge_on_done,
            std::ptr::without_provenance_mut(router_token),
        )
    };
    let still_pending = shared.host_caller_slots.clear_sync_out(host_req_id);
    sync_guard.disarmed = true;

    if sync_buf.completed {
        return sync_buf.status;
    }
    if start_rc != NvModStatus::Ok.as_i32() {
        // Bridge failed synchronously without invoking `on_done`: remove slot and return error.
        let _ = shared.host_caller_slots.remove(host_req_id);
        if !out_len.is_null() {
            // SAFETY: Caller supplied a writable `out_len` pointer.
            unsafe { *out_len = 0 };
        }
        return mod_status_to_host_status(start_rc).as_i32();
    }
    // Bridge accepted asynchronously (either still in flight or already completed via `on_complete`
    // on another thread right after `clear_sync_out`).
    let _ = still_pending;
    if !out_len.is_null() {
        // SAFETY: Caller supplied a writable `out_len` pointer.
        unsafe { *out_len = 0 };
    }
    if !out_request_id.is_null() {
        // SAFETY: Caller supplied a writable `out_request_id` pointer.
        unsafe { *out_request_id = HostRequestId(host_req_id) };
    }
    NvHostStatus::Pending.as_i32()
}
