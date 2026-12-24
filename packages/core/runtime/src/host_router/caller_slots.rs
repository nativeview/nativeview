//! Inline-first in-flight table (`HostCallerSlots`) for host-side `invoke_host_service` calls.

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    DirectWireBridgeRegistry, HostOpsKeepAlive, HostRequestId, InterfaceId, NvHostInvokeCompleteFn,
    NvHostStatus, NvModStatus, NvOwnedBuf, OwnedBufGuard, SurfaceToken,
};
use nativeview_host_services::CompletionSink;

use super::events::write_reply_to_out_buf;
use super::slots::{DrainingSlot, DrainingSlotGuard};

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
pub(super) struct SyncOutBuf {
    pub(super) out_buf: *mut u8,
    pub(super) out_cap: usize,
    pub(super) out_len: *mut usize,
    pub(super) status: i32,
    pub(super) completed: bool,
}

// SAFETY: Only accessed while holding `HostCallerSlots::inner` mutex, and cleared/removed by
// `HostCallerGuard` under that same mutex before `SyncOutBuf` leaves the caller's stack frame.
unsafe impl Send for SyncOutBuf {}

pub(super) struct DirectBridgeCancel {
    pub(super) interface_id: InterfaceId,
    pub(super) schema_hash: u64,
    pub(super) ops: *const c_void,
    pub(super) surface: SurfaceToken,
    pub(super) _keep_alive: HostOpsKeepAlive,
}

// SAFETY: `ops` is an immutable C function-pointer table kept alive by `_keep_alive`.
unsafe impl Send for DirectBridgeCancel {}

/// Lifecycle phase of an in-flight host-caller slot.
///
/// Entries start in [`Self::InInvoke`] while the backend call is still on the stack, so neither
/// concurrent `cancel_host_request` nor an early `complete_request` can fire `on_complete` before
/// the backend commits to returning `NvHostStatus::Pending`.
pub(super) enum EntryState {
    InInvoke {
        cancel_requested: bool,
        deferred: Option<(NvHostStatus, OwnedBufGuard)>,
    },
    Armed,
}

pub(super) struct CallerEntry {
    pub(super) request_id: u64,
    pub(super) owner_tag: u64,
    pub(super) state: EntryState,
    pub(super) target: Option<HostCompletionTarget>,
    pub(super) sync_out: Option<*mut SyncOutBuf>,
    pub(super) direct_cancel: Option<DirectBridgeCancel>,
    pub(super) provider_sink: Option<CompletionSink>,
}

// SAFETY: `sync_out` is only dereferenced while holding `HostCallerSlots::inner` mutex and cleared
// or removed by `HostCallerGuard` before the stack frame exits; all other fields are `Send`.
unsafe impl Send for CallerEntry {}

struct CallerSlotsInner {
    inline: [Option<CallerEntry>; INLINE_CALLER_SLOTS],
    overflow: Vec<CallerEntry>,
}

impl CallerSlotsInner {
    fn find_mut(&mut self, request_id: u64) -> Option<&mut CallerEntry> {
        for slot in &mut self.inline {
            if let Some(ref mut entry) = *slot
                && entry.request_id == request_id
            {
                return Some(entry);
            }
        }
        self.overflow.iter_mut().find(|e| e.request_id == request_id)
    }

    fn take(&mut self, request_id: u64) -> Option<CallerEntry> {
        for slot in &mut self.inline {
            if let Some(ref entry) = *slot
                && entry.request_id == request_id
            {
                return slot.take();
            }
        }
        let pos = self.overflow.iter().position(|e| e.request_id == request_id)?;
        Some(self.overflow.swap_remove(pos))
    }

    fn transition_pending(
        &mut self,
        request_id: u64,
        in_flight: &AtomicUsize,
        callback_drain: &Arc<DrainingSlot<()>>,
    ) -> CommitOutcome {
        let Some(entry) = self.find_mut(request_id) else {
            return CommitOutcome::Armed;
        };
        entry.sync_out = None;
        match &mut entry.state {
            EntryState::InInvoke {
                cancel_requested,
                deferred,
            } => {
                if let Some((status, payload)) = deferred.take() {
                    let taken = self.take(request_id).expect("entry just found");
                    in_flight.fetch_sub(1, Ordering::AcqRel);
                    let drain_guard = callback_drain.enter();
                    return CommitOutcome::Deferred(taken, status, payload, drain_guard);
                }
                if *cancel_requested {
                    let taken = self.take(request_id).expect("entry just found");
                    in_flight.fetch_sub(1, Ordering::AcqRel);
                    return CommitOutcome::CancelledBeforePending(taken);
                }
                entry.state = EntryState::Armed;
                CommitOutcome::Armed
            }
            EntryState::Armed => CommitOutcome::Armed,
        }
    }
}

#[allow(clippy::large_enum_variant, reason = "returned once per call, never stored; boxing would allocate")]
pub(super) enum CommitOutcome {
    Armed,
    Deferred(CallerEntry, NvHostStatus, OwnedBufGuard, DrainingSlotGuard<()>),
    CancelledBeforePending(CallerEntry),
}

#[allow(clippy::large_enum_variant, reason = "returned once per call, never stored; boxing would allocate")]
pub(super) enum DirectFinish {
    Sync(i32),
    Failed,
    Pending(CommitOutcome),
}

/// Inline-first table of in-flight host-side service requests (0 heap allocations up to 16
/// concurrent async host-side calls).
pub(super) struct HostCallerSlots {
    inner: Mutex<CallerSlotsInner>,
    in_flight: AtomicUsize,
    next_id: AtomicU64,
    callback_drain: Arc<DrainingSlot<()>>,
}

impl HostCallerSlots {
    pub(super) fn new() -> Self {
        let inner = Mutex::new(CallerSlotsInner {
            inline: [const { None }; INLINE_CALLER_SLOTS],
            overflow: Vec::new(),
        });
        drop(inner.lock());
        Self {
            inner,
            in_flight: AtomicUsize::new(0),
            next_id: AtomicU64::new(1),
            callback_drain: DrainingSlot::new(()),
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

    pub(super) fn insert(&self, entry: CallerEntry) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = guard.inline.iter_mut().find(|s| s.is_none()) {
            *slot = Some(entry);
        } else {
            guard.overflow.push(entry);
        }
        self.in_flight.fetch_add(1, Ordering::AcqRel);
    }

    pub(super) fn remove(&self, request_id: u64) -> Option<CallerEntry> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.take(request_id)?;
        self.in_flight.fetch_sub(1, Ordering::AcqRel);
        Some(entry)
    }

    pub(super) fn commit_pending(&self, request_id: u64) -> CommitOutcome {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.transition_pending(request_id, &self.in_flight, &self.callback_drain)
    }

    /// Synchronously resolves a `DirectWireBridge` call under `self.inner` mutex so reading
    /// `sync_buf.completed` / `sync_buf.status` can never race with a cross-thread `on_done`.
    pub(super) fn finish_direct_invoke(
        &self,
        request_id: u64,
        sync_buf: &SyncOutBuf,
        start_rc: i32,
    ) -> DirectFinish {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if sync_buf.completed {
            return DirectFinish::Sync(sync_buf.status);
        }
        if start_rc != NvModStatus::Ok.as_i32() {
            if guard.take(request_id).is_some() {
                self.in_flight.fetch_sub(1, Ordering::AcqRel);
            }
            return DirectFinish::Failed;
        }
        DirectFinish::Pending(guard.transition_pending(
            request_id,
            &self.in_flight,
            &self.callback_drain,
        ))
    }

    /// Completes `request_id` with a borrowed slice if it is a live host-side caller request.
    #[inline]
    pub(super) fn complete(&self, request_id: u64, status: NvHostStatus, payload: &[u8]) -> bool {
        self.complete_owned(request_id, status, NvOwnedBuf::borrowed(payload))
            .is_none()
    }

    /// Completes `request_id` transferring `payload` ownership when claimed (`None`), or returns
    /// `Some(payload)` untouched when `request_id` is not a live host-side caller slot.
    pub(super) fn complete_owned(
        &self,
        request_id: u64,
        status: NvHostStatus,
        payload: NvOwnedBuf,
    ) -> Option<NvOwnedBuf> {
        let (async_entry, _cb_guard) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = guard.find_mut(request_id) else {
                return Some(payload);
            };
            if let Some(sync_ptr) = entry.sync_out.take() {
                // SAFETY: Holding `self.inner` mutex guarantees `HostCallerGuard` has not yet
                // exited the caller's stack frame.
                let sync = unsafe { &mut *sync_ptr };
                // SAFETY: the caller keeps `payload` alive for this call.
                let slice = unsafe { payload.try_as_slice() }.unwrap_or(&[]);
                // When an async caller (`entry.target.is_some()`) gets an inline `DirectWireBridge`
                // reply larger than `out_cap`, defer delivery to `on_complete` instead of returning
                // `BufferTooSmall` (which would re-invoke the async operation and duplicate side effects).
                if entry.target.is_some()
                    && status == NvHostStatus::Ok
                    && slice.len() > sync.out_cap
                    && let EntryState::InInvoke { deferred, .. } = &mut entry.state {
                        // SAFETY: the caller passes a live `payload`, which is not used afterwards.
                        let owned = unsafe { payload.into_owned() };
                        *deferred = Some((status, OwnedBufGuard::new(owned)));
                        return None;
                    }
                sync.status = write_reply_to_out_buf(
                    status,
                    slice,
                    sync.out_buf,
                    sync.out_cap,
                    sync.out_len,
                );
                sync.completed = true;
                let _ = guard.take(request_id);
                self.in_flight.fetch_sub(1, Ordering::AcqRel);
                // SAFETY: Sync copy finished; release owned buffer if any.
                unsafe { payload.release_now() };
                return None;
            }
            if let EntryState::InInvoke { deferred, .. } = &mut entry.state {
                if deferred.is_none() {
                    // Promote only if borrowed; already-owned buffers move with 0 alloc & 0 copy.
                    // SAFETY: the caller passes a live `payload`, which is not used afterwards.
                    let owned = unsafe { payload.into_owned() };
                    *deferred = Some((status, OwnedBufGuard::new(owned)));
                    return None;
                }
                // SAFETY: Duplicate completion while InInvoke — release owned buffer.
                unsafe { payload.release_now() };
                return None;
            }
            let taken = guard.take(request_id).expect("entry just found");
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            // Enter callback drain BEFORE releasing `self.inner` so concurrent `cancel(..., 0)`
            // / `cancel_all()` cannot return while `deliver_completion` is still running.
            let cb_guard = self.callback_drain.enter();
            (taken, cb_guard)
        };
        deliver_completion(async_entry, status.as_i32(), payload);
        None
    }

    /// Cancels a single request (`request_id != 0`, matching `owner_tag` strictly) or every
    /// in-flight request for `owner_tag` (`request_id == 0`, `owner_tag != 0`).
    ///
    /// On bulk owner cancellation (`request_id == 0`), synchronously waits for any cross-thread
    /// `on_complete` callbacks already in flight to return so callers can safely free contexts.
    pub(super) fn cancel(&self, owner_tag: u64, request_id: u64) -> u32 {
        if request_id == 0 && owner_tag == 0 {
            return 0;
        }
        let n = self.drain_matching(request_id != 0, |e| {
            if request_id != 0 {
                e.request_id == request_id && e.owner_tag == owner_tag
            } else {
                e.owner_tag == owner_tag
            }
        });
        if request_id == 0 {
            self.callback_drain.drain_other_threads();
        }
        n
    }

    /// Cancels every remaining armed host-side request backed by a `HostServiceProvider` sink.
    pub(super) fn cancel_provider_slots(&self) -> u32 {
        let n = self.drain_matching(false, |e| e.provider_sink.is_some());
        self.callback_drain.drain_other_threads();
        n
    }

    /// Cancels every remaining armed host-side request and marks any `InInvoke` entries cancelled,
    /// then drains any cross-thread `on_complete` callbacks before returning.
    pub(super) fn cancel_all(&self) -> u32 {
        let n = self.drain_matching(false, |_| true);
        self.callback_drain.drain_other_threads();
        n
    }

    fn drain_matching(&self, single: bool, matches: impl Fn(&CallerEntry) -> bool) -> u32 {
        let mut inline_batch: [Option<CallerEntry>; INLINE_CALLER_SLOTS] =
            [const { None }; INLINE_CALLER_SLOTS];
        let mut inline_len = 0usize;
        let mut overflow_batch: Vec<CallerEntry> = Vec::new();
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let mut found = false;
            for slot in &mut guard.inline {
                let Some(entry) = slot.as_mut() else { continue };
                if !matches(entry) {
                    continue;
                }
                if let EntryState::InInvoke { cancel_requested, .. } = &mut entry.state {
                    *cancel_requested = true;
                    if single {
                        found = true;
                        break;
                    }
                    continue;
                }
                let taken = slot.take().expect("checked is_some");
                self.in_flight.fetch_sub(1, Ordering::AcqRel);
                inline_batch[inline_len] = Some(taken);
                inline_len += 1;
                if single {
                    found = true;
                    break;
                }
            }
            if !found {
                let mut i = 0;
                while i < guard.overflow.len() {
                    if !matches(&guard.overflow[i]) {
                        i += 1;
                        continue;
                    }
                    if let EntryState::InInvoke { cancel_requested, .. } =
                        &mut guard.overflow[i].state
                    {
                        *cancel_requested = true;
                        if single {
                            break;
                        }
                        i += 1;
                        continue;
                    }
                    let entry = guard.overflow.swap_remove(i);
                    self.in_flight.fetch_sub(1, Ordering::AcqRel);
                    if inline_len < INLINE_CALLER_SLOTS {
                        inline_batch[inline_len] = Some(entry);
                        inline_len += 1;
                    } else {
                        overflow_batch.push(entry);
                    }
                    if single {
                        break;
                    }
                }
            }
        }
        let total = (inline_len + overflow_batch.len()) as u32;
        for slot in &mut inline_batch[..inline_len] {
            if let Some(entry) = slot.take() {
                cancel_entry_unlocked(entry, true);
            }
        }
        for entry in overflow_batch {
            cancel_entry_unlocked(entry, true);
        }
        total
    }
}

/// Guard removing a pre-registered `HostCallerSlots` entry (including any `sync_out` pointer and
/// `DirectBridgeCancel::_keep_alive`) on non-`Pending` return or panic/unwind.
pub(super) struct HostCallerGuard<'a> {
    slots: &'a HostCallerSlots,
    request_id: u64,
    armed: bool,
}

impl<'a> HostCallerGuard<'a> {
    #[inline]
    pub(super) fn new(slots: &'a HostCallerSlots, request_id: u64) -> Self {
        Self {
            slots,
            request_id,
            armed: true,
        }
    }

    #[inline]
    pub(super) fn disarm(&mut self) {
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

pub(super) fn deliver_completion(entry: CallerEntry, status: i32, payload: NvOwnedBuf) {
    if let Some(ref sink) = entry.provider_sink {
        sink.finish_sync(entry.request_id);
    }
    if let Some(target) = entry.target {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: Host guarantees `target.cb(target.ctx, ...)` is valid until completion or
            // cancellation; ownership of `payload` transfers to `target.cb` when `release != NULL`.
            unsafe { (target.cb)(target.ctx, HostRequestId(entry.request_id), status, payload) };
        }));
    } else {
        // SAFETY: No completion target installed; release owned payload if any.
        unsafe { payload.release_now() };
    }
}

unsafe extern "C" fn ignore_direct_done(
    _: *mut c_void,
    _: u64,
    _: i32,
    _: *const u8,
    _: usize,
) {
}

pub(super) fn cancel_entry_unlocked(mut entry: CallerEntry, notify_caller: bool) {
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
    entry.sync_out = None;
    if notify_caller {
        deliver_completion(entry, NvHostStatus::Cancelled.as_i32(), NvOwnedBuf::EMPTY);
    } else if let Some(ref sink) = entry.provider_sink {
        sink.finish_sync(entry.request_id);
    }
}
