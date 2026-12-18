//! Asynchronous host-service handler completion sink (`CompletionSink`) and [`HandlerReply`].
//!
//! Enforces the **exactly-once** resolution invariant for every `HandlerReply::Pending` call,
//! maintains an 8-slot inline fast table so synchronous calls stay zero-allocation even while
//! multiple async `Pending` requests remain in flight, bounds outbound queue depth, and enforces
//! [`NV_HOST_BATCH_MAX_BYTES`] per drained batch.

mod state;

use std::sync::{Arc, Mutex};

use nativeview_abi::{
    NvHostBatchError, NvHostEventBatchBuilder, NvHostEventKind, NvHostStatus, NvOwnedBuf,
    NvSharedBytes, NV_HOST_BATCH_MAX_BYTES, NV_HOST_BATCH_MAX_PAYLOAD, NV_HOST_RECORD_FLAG_RETAIN,
    SERVICE_CHANNEL,
};

use crate::error::ServiceError;
use crate::provider::{
    next_host_request_id, HostChannelEvent, HostEvent, HostPushEvent, ResponseBuf,
};
pub use state::{DirectBorrowedCompleteFn, DirectCompleteFn};
use state::{
    CompletionSinkState, ExtractedCompleters, PendingMeta, QueuedRecord, ReadyWakeFn,
    INLINE_IN_FLIGHT_SLOTS,
};

/// High-bit tag separating owner-scoped (`owner_tag != 0`) host request tokens from typical
/// unscoped (`owner_tag == 0`) caller IDs so concurrent callers never collide.
const SCOPED_HOST_ID_BIT: u64 = 1u64 << 63;

/// Default maximum number of queued outbound records retained by [`CompletionSink`].
pub const DEFAULT_COMPLETION_QUEUE_CAP: usize = 4096;

/// Synchronous or asynchronous reply returned by [`crate::HostServiceHandler::handle`].
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandlerReply {
    /// Handler completed synchronously with a binary response payload.
    Ready(ResponseBuf),
    /// Handler accepted the request asynchronously and will complete `request_id`
    /// exactly once through the supplied [`CompletionSink`].
    Pending,
}

impl HandlerReply {
    /// Constructs a synchronous [`Self::Ready`] reply from any buffer convertible to [`ResponseBuf`].
    #[inline]
    pub fn ready(bytes: impl Into<ResponseBuf>) -> Self {
        Self::Ready(bytes.into())
    }

    /// Constructs an empty synchronous [`Self::Ready`] reply with zero heap allocations.
    #[inline]
    pub const fn empty() -> Self {
        Self::Ready(ResponseBuf::empty())
    }
}

/// Thread-safe completion sink collecting async [`HandlerReply::Pending`] responses, host push
/// events, and channel messages to drain into a canonical `NvHostEventBatch`.
#[derive(Clone)]
pub struct CompletionSink {
    inner: Arc<Mutex<CompletionSinkState>>,
}

impl Default for CompletionSink {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for CompletionSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f.debug_struct("CompletionSink")
            .field("in_flight", &st.in_flight_len())
            .field("queued_records", &st.records.len())
            .field("dropped_oversized_records", &st.dropped_oversized_records)
            .field("dropped_overflow_records", &st.dropped_overflow_records)
            .finish()
    }
}

impl CompletionSink {
    /// Creates a [`CompletionSink`] with [`DEFAULT_COMPLETION_QUEUE_CAP`] capacity.
    pub fn new() -> Self {
        Self::with_max_queued_records(DEFAULT_COMPLETION_QUEUE_CAP)
    }

    /// Creates a [`CompletionSink`] bounded to at most `max_queued_records` outbound records.
    pub fn with_max_queued_records(max_queued_records: usize) -> Self {
        let inner = Arc::new(Mutex::new(CompletionSinkState::new(max_queued_records)));
        // Eagerly prime OS mutex storage (e.g. Darwin lazy allocated `os_unfair_lock`)
        // during construction so even the first synchronous hot-path call allocates 0 bytes.
        drop(inner.lock());
        Self { inner }
    }

    /// Installs or clears the wake callback invoked whenever new records become ready to drain.
    pub fn set_on_ready(&self, callback: Option<ReadyWakeFn>) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.on_ready = callback;
    }

    /// Registers a direct completion interceptor (used by `RuntimeHostRouter` to deliver
    /// host-caller async `Provider` completions without queueing into the app batch) and returns
    /// its removal token.
    pub fn add_direct_completer(&self, callback: DirectCompleteFn) -> u64 {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let id = st.next_completer_id;
        st.next_completer_id = st.next_completer_id.wrapping_add(1).max(1);
        if st.first_completer.is_none() {
            st.first_completer = Some((id, callback));
        } else {
            st.extra_completers.push((id, callback));
        }
        id
    }

    /// Removes a previously registered direct completion interceptor by token.
    pub fn remove_direct_completer(&self, token: u64) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if st.first_completer.as_ref().is_some_and(|(id, _)| *id == token) {
            st.first_completer = if st.extra_completers.is_empty() {
                None
            } else {
                Some(st.extra_completers.swap_remove(0))
            };
        } else {
            st.extra_completers.retain(|(id, _)| *id != token);
        }
    }

    /// Registers a synchronous zero-copy borrowed completion interceptor invoked by
    /// [`Self::complete_borrowed`] before any `Vec<u8>` allocation or queueing, returning its
    /// removal token.
    pub fn add_borrowed_completer(&self, callback: DirectBorrowedCompleteFn) -> u64 {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let id = st.next_completer_id;
        st.next_completer_id = st.next_completer_id.wrapping_add(1).max(1);
        st.borrowed_completers.push((id, callback));
        id
    }

    /// Removes a previously registered borrowed completion interceptor by token.
    pub fn remove_borrowed_completer(&self, token: u64) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.borrowed_completers.retain(|(id, _)| *id != token);
    }

    /// Registers an in-flight request before invoking a [`crate::HostServiceHandler`].
    /// Returns `false` without overwriting when `request_id` is already in flight.
    pub fn register_in_flight(&self, request_id: u64, service_id: u32, method_id: u32) -> bool {
        self.register_in_flight_for_owner(0, request_id, service_id, method_id)
            .is_some()
    }

    /// Registers an in-flight request tagged with `owner_tag` so sibling windows/generations are
    /// isolated across close and hot reload; returns `None` on duplicate `(owner_tag, caller_request_id)`.
    pub fn register_in_flight_for_owner(
        &self,
        owner_tag: u64,
        caller_request_id: u64,
        service_id: u32,
        method_id: u32,
    ) -> Option<u64> {
        self.register_in_flight_for_owner_with_id(
            owner_tag,
            caller_request_id,
            None,
            service_id,
            method_id,
        )
    }

    /// Like [`Self::register_in_flight_for_owner`], reusing `preferred_host_id` when provided and
    /// unused (preserves `host_request_id` across C-callback `BufferTooSmall` retries).
    pub fn register_in_flight_for_owner_with_id(
        &self,
        owner_tag: u64,
        caller_request_id: u64,
        preferred_host_id: Option<u64>,
        service_id: u32,
        method_id: u32,
    ) -> Option<u64> {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if st.has_owner_caller_id(owner_tag, caller_request_id) {
            return None;
        }
        let host_id = if owner_tag == 0 {
            if st.has_host_id(caller_request_id) {
                return None;
            }
            caller_request_id
        } else if let Some(pref) = preferred_host_id
            && pref != 0
            && !st.has_host_id(pref)
        {
            pref
        } else {
            let mut candidate = next_host_request_id() | SCOPED_HOST_ID_BIT;
            while st.has_host_id(candidate) {
                candidate = next_host_request_id() | SCOPED_HOST_ID_BIT;
            }
            candidate
        };
        st.insert_in_flight(
            host_id,
            PendingMeta {
                owner_tag,
                caller_request_id,
                service_id,
                method_id,
            },
        )
        .then_some(host_id)
    }

    /// Returns the `owner_tag` associated with an in-flight `host_request_id`, if present.
    pub fn owner_tag_for_in_flight(&self, host_request_id: u64) -> Option<u64> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .owner_tag_for(host_request_id)
    }

    /// Cleans up a pre-registered slot when the handler returned synchronously (`Ready` or `Err`).
    pub fn finish_sync(&self, host_request_id: u64) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if st.remove_in_flight(host_request_id).is_none() {
            st.records.retain(|r| {
                !(r.kind == NvHostEventKind::Response && r.host_request_id == host_request_id)
            });
        }
    }

    /// Resolves an in-flight `request_id` with `(status, payload)` **at most once**.
    pub fn complete(&self, request_id: u64, status: NvHostStatus, payload: Vec<u8>) -> bool {
        let (meta, final_status, final_payload, completers) = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(meta) = st.remove_in_flight(request_id) else {
                return false;
            };
            let (final_status, final_payload) = if payload.len() > NV_HOST_BATCH_MAX_PAYLOAD {
                st.dropped_oversized_records = st.dropped_oversized_records.saturating_add(1);
                (NvHostStatus::InternalError, Vec::new())
            } else {
                (status, payload)
            };
            let completers = if (request_id & (1u64 << 62)) != 0 {
                st.extract_direct_completers()
            } else {
                ExtractedCompleters::empty()
            };
            if completers.is_empty() {
                st.push_record_bounded(QueuedRecord::response(request_id, meta, final_status, final_payload));
                let wake = st.on_ready.clone();
                drop(st);
                if let Some(cb) = wake { cb(); }
                return true;
            }
            (meta, final_status, final_payload, completers)
        };
        CompletionSinkState::deliver_direct_or_queue(
            &self.inner, request_id, meta, final_status, NvOwnedBuf::from_vec(final_payload), completers,
        )
    }

    /// Resolves an in-flight `request_id` from a borrowed `&[u8]` payload **at most once**
    /// (zero heap allocations when unknown, empty/oversized, or claimed by a borrowed completer).
    pub fn complete_borrowed(&self, request_id: u64, status: NvHostStatus, payload: &[u8]) -> bool {
        let (meta, final_status, effective_payload, borrowed, owned_completers) = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(meta) = st.remove_in_flight(request_id) else {
                return false;
            };
            let (final_status, effective_payload) = if payload.len() > NV_HOST_BATCH_MAX_PAYLOAD {
                st.dropped_oversized_records = st.dropped_oversized_records.saturating_add(1);
                (NvHostStatus::InternalError, &[][..])
            } else {
                (status, payload)
            };
            let borrowed = st.extract_borrowed_completers();
            let owned_completers = if (request_id & (1u64 << 62)) != 0 {
                st.extract_direct_completers()
            } else {
                ExtractedCompleters::empty()
            };
            if borrowed.is_empty() && owned_completers.is_empty() {
                st.push_record_bounded(QueuedRecord::response(
                    request_id, meta, final_status, effective_payload.to_vec(),
                ));
                let wake = st.on_ready.clone();
                drop(st);
                if let Some(cb) = wake { cb(); }
                return true;
            }
            (meta, final_status, effective_payload, borrowed, owned_completers)
        };
        CompletionSinkState::deliver_borrowed_or_queue(
            &self.inner, request_id, meta, final_status, effective_payload, borrowed, owned_completers,
        )
    }

    /// Resolves an in-flight `request_id` with `NvHostStatus::Ok` and a borrowed payload slice.
    #[inline]
    pub fn complete_ok_borrowed(&self, request_id: u64, payload: &[u8]) -> bool {
        self.complete_borrowed(request_id, NvHostStatus::Ok, payload)
    }

    /// Resolves `request_id` with a refcounted [`NvSharedBytes`], transferring ownership with 0 copies.
    #[inline]
    pub fn complete_shared(&self, request_id: u64, status: NvHostStatus, payload: NvSharedBytes) -> bool {
        self.complete_owned(request_id, status, payload.into_owned_buf())
    }

    /// Resolves `request_id` with an owned [`NvOwnedBuf`], transferring ownership with 0 copies.
    pub fn complete_owned(&self, request_id: u64, status: NvHostStatus, payload: NvOwnedBuf) -> bool {
        let (meta, final_status, owned, completers) = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(meta) = st.remove_in_flight(request_id) else {
                // SAFETY: Unclaimed owned payload must be released when request_id is unknown.
                unsafe { payload.release_now() };
                return false;
            };
            let (final_status, owned) = if payload.len > NV_HOST_BATCH_MAX_PAYLOAD {
                st.dropped_oversized_records = st.dropped_oversized_records.saturating_add(1);
                // SAFETY: Oversized owned payload is discarded and must be released immediately.
                unsafe { payload.release_now() };
                (NvHostStatus::InternalError, NvOwnedBuf::EMPTY)
            } else {
                (status, payload)
            };
            let completers = if (request_id & (1u64 << 62)) != 0 {
                st.extract_direct_completers()
            } else {
                ExtractedCompleters::empty()
            };
            (meta, final_status, owned, completers)
        };
        CompletionSinkState::deliver_direct_or_queue(
            &self.inner, request_id, meta, final_status, owned, completers,
        )
    }

    /// Resolves an in-flight `request_id` with `NvHostStatus::Ok` and `payload`.
    #[inline]
    pub fn complete_ok(&self, request_id: u64, payload: Vec<u8>) -> bool {
        self.complete(request_id, NvHostStatus::Ok, payload)
    }

    /// Resolves an in-flight `request_id` with the status mapped from `err`.
    #[inline]
    pub fn complete_err(&self, request_id: u64, err: &ServiceError) -> bool {
        self.complete(request_id, err.to_status(), Vec::new())
    }

    fn push_unscoped(
        &self,
        kind: NvHostEventKind,
        flags: u8,
        service_id: u32,
        event_or_chan: u32,
        payload: Vec<u8>,
    ) {
        let wake = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if payload.len() > NV_HOST_BATCH_MAX_PAYLOAD {
                st.dropped_oversized_records = st.dropped_oversized_records.saturating_add(1);
                return;
            }
            st.push_record_bounded(QueuedRecord {
                owner_tag: 0,
                host_request_id: 0,
                kind,
                flags,
                status: NvHostStatus::Ok,
                service_id,
                method_or_event_or_channel: event_or_chan,
                request_id: 0,
                payload,
            });
            st.on_ready.clone()
        };
        if let Some(cb) = wake {
            cb();
        }
    }

    /// Enqueues an unsolicited host-to-app `Push` record into the next drained batch.
    pub fn push_event(&self, service_id: u32, event_id: u32, payload: Vec<u8>) {
        self.push_unscoped(NvHostEventKind::Push, 0, service_id, event_id, payload);
    }

    /// Enqueues an inbound `Channel` record into the next drained batch.
    pub fn push_channel(&self, channel_id: u32, retain: bool, payload: Vec<u8>) {
        let flags = if retain { NV_HOST_RECORD_FLAG_RETAIN } else { 0 };
        self.push_unscoped(
            NvHostEventKind::Channel,
            flags,
            SERVICE_CHANNEL,
            channel_id,
            payload,
        );
    }

    /// Drains all queued `Push` and `Channel` records as [`HostEvent`]s in-place, leaving
    /// `Response` records intact in the sink.
    pub fn poll_host_events(&self) -> Vec<HostEvent> {
        let mut events = Vec::new();
        let _ = self.poll_host_events_into(&mut events);
        events
    }

    /// Drains all queued `Push` and `Channel` records as [`HostEvent`]s into `out` in-place,
    /// reusing `out`'s capacity and leaving `Response` records intact in the sink.
    pub fn poll_host_events_into(&self, out: &mut Vec<HostEvent>) -> usize {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut drained = 0usize;
        let initial_len = st.records.len();
        for _ in 0..initial_len {
            let Some(rec) = st.records.pop_front() else {
                break;
            };
            match rec.kind {
                NvHostEventKind::Push => {
                    out.push(HostEvent::Push(HostPushEvent {
                        service_id: nativeview_abi::HostServiceId(rec.service_id),
                        event_id: crate::provider::HostEventId(rec.method_or_event_or_channel),
                        payload: rec.payload,
                    }));
                    drained += 1;
                }
                NvHostEventKind::Channel => {
                    out.push(HostEvent::Channel(HostChannelEvent {
                        channel_id: crate::provider::HostChannelId(rec.method_or_event_or_channel),
                        retain: (rec.flags & NV_HOST_RECORD_FLAG_RETAIN) != 0,
                        payload: rec.payload,
                    }));
                    drained += 1;
                }
                NvHostEventKind::Response => st.records.push_back(rec),
            }
        }
        drained
    }

    /// Returns the number of records dropped because their payload exceeded [`NV_HOST_BATCH_MAX_PAYLOAD`].
    pub fn dropped_oversized_count(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .dropped_oversized_records
    }

    /// Returns the number of queued records evicted due to reaching `max_queued_records`.
    pub fn dropped_overflow_count(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .dropped_overflow_records
    }

    /// Flushes every currently in-flight `Pending` request as a [`NvHostStatus::Cancelled`]
    /// response record so callers still alive never hang.
    pub fn cancel_all_pending(&self) -> usize {
        let (cancelled, wake) = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let mut count = 0usize;
            for idx in 0..INLINE_IN_FLIGHT_SLOTS {
                if let Some((host_id, meta)) = st.inline_in_flight[idx].take() {
                    st.push_record_bounded(QueuedRecord::response(
                        host_id,
                        meta,
                        NvHostStatus::Cancelled,
                        Vec::new(),
                    ));
                    count += 1;
                }
            }
            if !st.overflow_in_flight.is_empty() {
                for (host_id, meta) in std::mem::take(&mut st.overflow_in_flight) {
                    st.push_record_bounded(QueuedRecord::response(
                        host_id,
                        meta,
                        NvHostStatus::Cancelled,
                        Vec::new(),
                    ));
                    count += 1;
                }
            }
            (count, (count > 0).then(|| st.on_ready.clone()).flatten())
        };
        if let Some(cb) = wake {
            cb();
        }
        cancelled
    }

    /// Drops every currently in-flight `Pending` request and strips any queued `Response` records
    /// WITHOUT queuing `Cancelled` records (used across Tier-2 dylib reloads so generation N+1
    /// never receives stale generation N records).
    pub fn discard_all_pending(&self) -> usize {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut discarded = 0usize;
        for slot in &mut st.inline_in_flight {
            if slot.take().is_some() {
                discarded += 1;
            }
        }
        discarded += st.overflow_in_flight.len();
        st.overflow_in_flight.clear();
        st.records.retain(|r| r.kind != NvHostEventKind::Response);
        discarded
    }

    /// Drops ONLY in-flight requests and queued `Response` records belonging to `owner_tag`,
    /// leaving all sibling owners untouched.
    pub fn discard_pending_for_owner(&self, owner_tag: u64) -> usize {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut discarded = 0usize;
        for slot in &mut st.inline_in_flight {
            if let Some((_, meta)) = slot
                && meta.owner_tag == owner_tag
            {
                slot.take();
                discarded += 1;
            }
        }
        let before = st.overflow_in_flight.len();
        st.overflow_in_flight
            .retain(|_, meta| meta.owner_tag != owner_tag);
        discarded += before - st.overflow_in_flight.len();
        st.records
            .retain(|r| !(r.kind == NvHostEventKind::Response && r.owner_tag == owner_tag));
        discarded
    }

    /// Shared in-place ring-buffer drain helper (zero steady-state reallocation) enforcing `u16::MAX`
    /// and `max_bytes` caps and re-arming `on_ready` outside the lock when matching records remain.
    fn drain_filtered_into_with_budget(
        &self,
        builder: &mut NvHostEventBatchBuilder,
        max_bytes: usize,
        matches: impl FnMut(&QueuedRecord) -> bool,
    ) -> Result<usize, NvHostBatchError> {
        CompletionSinkState::drain_filtered_into_with_budget(&self.inner, builder, max_bytes, matches)
    }

    /// Drains unscoped `Push` and `Channel` broadcast records into `builder` in-place (leaving all
    /// owner-scoped `Response` records intact) so multi-window hosts can broadcast them to every
    /// open window without sibling drops.
    pub fn drain_broadcasts_into(
        &self,
        builder: &mut NvHostEventBatchBuilder,
    ) -> Result<usize, NvHostBatchError> {
        self.drain_filtered_into_with_budget(builder, NV_HOST_BATCH_MAX_BYTES, |r| {
            r.kind != NvHostEventKind::Response
        })
    }

    /// Drains ONLY queued `Response` records matching `owner_tag` (strict match) in-place.
    pub fn drain_batch_for_owner_into(
        &self,
        owner_tag: u64,
        builder: &mut NvHostEventBatchBuilder,
    ) -> Result<usize, NvHostBatchError> {
        self.drain_filtered_into_with_budget(builder, NV_HOST_BATCH_MAX_BYTES, |r| {
            r.kind == NvHostEventKind::Response && r.owner_tag == owner_tag
        })
    }

    /// Drains unscoped `Push`/`Channel` records and `owner_tag`'s `Response` records in FIFO order.
    pub fn drain_owner_and_broadcasts_into(
        &self,
        owner_tag: u64,
        builder: &mut NvHostEventBatchBuilder,
    ) -> Result<usize, NvHostBatchError> {
        self.drain_filtered_into_with_budget(builder, NV_HOST_BATCH_MAX_BYTES, |r| {
            r.kind != NvHostEventKind::Response || r.owner_tag == owner_tag
        })
    }

    /// Returns the number of currently in-flight pending async requests.
    pub fn in_flight_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .in_flight_len()
    }

    /// Returns the number of queued outbound records awaiting drain.
    pub fn queued_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .records
            .len()
    }

    /// Removes and returns a queued `Response` record matching `request_id`, if present.
    pub fn take_completed_response(
        &self,
        request_id: u64,
    ) -> Option<Result<Vec<u8>, ServiceError>> {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let pos = st
            .records
            .iter()
            .position(|r| r.kind == NvHostEventKind::Response && r.request_id == request_id)?;
        let rec = st.records.remove(pos)?;
        if rec.status.is_ok() {
            Some(Ok(rec.payload))
        } else {
            Some(Err(ServiceError::from_status(rec.status)))
        }
    }

    /// Drains queued records into `builder` up to `u16::MAX` records and [`NV_HOST_BATCH_MAX_BYTES`]
    /// total bytes, re-firing `on_ready` outside the lock when records remain.
    pub fn drain_batch_into(
        &self,
        builder: &mut NvHostEventBatchBuilder,
    ) -> Result<usize, NvHostBatchError> {
        self.drain_batch_into_with_budget(builder, NV_HOST_BATCH_MAX_BYTES)
    }

    /// Drains queued records into `builder` respecting both `u16::MAX` record count and `max_bytes`.
    pub fn drain_batch_into_with_budget(
        &self,
        builder: &mut NvHostEventBatchBuilder,
        max_bytes: usize,
    ) -> Result<usize, NvHostBatchError> {
        self.drain_filtered_into_with_budget(builder, max_bytes, |_| true)
    }

    /// Drains queued records into a canonical `NvHostEventBatch` byte buffer (`None` when empty).
    pub fn drain_batch(&self) -> Option<Vec<u8>> {
        if self.queued_count() == 0 {
            return None;
        }
        let mut builder = NvHostEventBatchBuilder::new();
        let _ = self.drain_batch_into(&mut builder);
        (!builder.is_empty()).then(|| builder.into_bytes())
    }
}
