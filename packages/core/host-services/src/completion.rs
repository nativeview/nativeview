//! Asynchronous host-service handler completion sink (`CompletionSink`) and [`HandlerReply`].
//!
//! Enforces the **exactly-once** resolution invariant for every `HandlerReply::Pending` call:
//! each registered in-flight `request_id` resolves at most once via [`CompletionSink::complete`]
//! and any still-in-flight requests are flushed as [`NveHostStatus::Cancelled`] via
//! [`CompletionSink::cancel_all_pending`] on unbind, drop, or hot reload.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use nve_abi::{
    NveHostBatchError, NveHostEventBatchBuilder, NveHostEventKind, NveHostStatus,
    NVE_HOST_BATCH_MAX_PAYLOAD, NVE_HOST_RECORD_FLAG_RETAIN, SERVICE_CHANNEL,
};

use crate::error::ServiceError;
use crate::provider::ResponseBuf;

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
    /// Wraps a synchronous response payload (keeps `ResponseBuf::Inline` zero-allocation).
    #[inline]
    pub fn ready(bytes: impl Into<ResponseBuf>) -> Self {
        Self::Ready(bytes.into())
    }

    /// Returns an empty synchronous response without allocating.
    #[inline]
    pub const fn empty() -> Self {
        Self::Ready(ResponseBuf::empty())
    }
}

#[derive(Debug, Clone, Copy)]
struct PendingMeta {
    service_id: u32,
    method_id: u32,
}

#[derive(Debug, Clone)]
struct QueuedRecord {
    kind: NveHostEventKind,
    flags: u8,
    status: NveHostStatus,
    service_id: u32,
    method_or_event_or_channel: u32,
    request_id: u64,
    payload: Vec<u8>,
}

type ReadyWakeFn = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct CompletionSinkState {
    /// Zero-allocation inline slot for the common single-in-flight / sync fast path.
    fast_in_flight: Option<(u64, PendingMeta)>,
    overflow_in_flight: BTreeMap<u64, PendingMeta>,
    records: VecDeque<QueuedRecord>,
    on_ready: Option<ReadyWakeFn>,
    dropped_oversized_records: u64,
}

impl CompletionSinkState {
    #[inline]
    fn insert_in_flight(&mut self, request_id: u64, meta: PendingMeta) -> bool {
        if let Some((id, _)) = &self.fast_in_flight {
            if *id == request_id {
                return false;
            }
            if self.overflow_in_flight.contains_key(&request_id) {
                return false;
            }
            self.overflow_in_flight.insert(request_id, meta);
            true
        } else if self.overflow_in_flight.contains_key(&request_id) {
            false
        } else {
            self.fast_in_flight = Some((request_id, meta));
            true
        }
    }

    #[inline]
    fn remove_in_flight(&mut self, request_id: u64) -> Option<PendingMeta> {
        if let Some((id, _)) = self.fast_in_flight
            && id == request_id
        {
            return self.fast_in_flight.take().map(|(_, m)| m);
        }
        self.overflow_in_flight.remove(&request_id)
    }

    #[inline]
    fn in_flight_len(&self) -> usize {
        usize::from(self.fast_in_flight.is_some()) + self.overflow_in_flight.len()
    }
}

/// Thread-safe completion sink collecting async [`HandlerReply::Pending`] responses, host push
/// events, and channel messages to drain into a canonical `NveHostEventBatch`.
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
            .finish()
    }
}

impl CompletionSink {
    pub fn new() -> Self {
        let inner = Arc::new(Mutex::new(CompletionSinkState::default()));
        // Eagerly prime OS mutex storage (e.g. Darwin lazy allocated `os_unfair_lock`)
        // during construction so even the first synchronous hot-path call allocates 0 bytes.
        drop(inner.lock());
        Self { inner }
    }

    /// Installs (or clears) a wake callback invoked outside the lock whenever a new record
    /// becomes ready to drain (e.g., to schedule a browser microtask or wake an event loop).
    pub fn set_on_ready(&self, callback: Option<ReadyWakeFn>) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.on_ready = callback;
    }

    /// Registers an in-flight request before invoking a [`crate::HostServiceHandler`] so
    /// re-entrant or cross-thread [`Self::complete`] calls never race ahead.
    ///
    /// Returns `false` without overwriting when `request_id` is already in flight.
    pub fn register_in_flight(&self, request_id: u64, service_id: u32, method_id: u32) -> bool {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.insert_in_flight(
            request_id,
            PendingMeta {
                service_id,
                method_id,
            },
        )
    }

    /// Cleans up a pre-registered slot when the handler returned synchronously (`Ready` or `Err`).
    /// Also strips any accidental queued response for `request_id` so sync calls never double-fire.
    pub fn finish_sync(&self, request_id: u64) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if st.remove_in_flight(request_id).is_none() {
            st.records
                .retain(|r| !(r.kind == NveHostEventKind::Response && r.request_id == request_id));
        }
    }

    /// Resolves an in-flight `request_id` with `(status, payload)` **at most once**.
    ///
    /// Payloads exceeding [`NVE_HOST_BATCH_MAX_PAYLOAD`] are downgraded at ingress to
    /// [`NveHostStatus::InternalError`] with an empty payload so the caller still resolves
    /// exactly once and the outbound queue can never head-of-line stall.
    ///
    /// Returns `true` if this call resolved the request, or `false` if `request_id` was already
    /// resolved, cancelled, or never registered.
    pub fn complete(&self, request_id: u64, status: NveHostStatus, payload: Vec<u8>) -> bool {
        let wake = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(meta) = st.remove_in_flight(request_id) else {
                return false;
            };
            let (final_status, final_payload) = if payload.len() > NVE_HOST_BATCH_MAX_PAYLOAD {
                st.dropped_oversized_records = st.dropped_oversized_records.saturating_add(1);
                (NveHostStatus::InternalError, Vec::new())
            } else {
                (status, payload)
            };
            st.records.push_back(QueuedRecord {
                kind: NveHostEventKind::Response,
                flags: 0,
                status: final_status,
                service_id: meta.service_id,
                method_or_event_or_channel: meta.method_id,
                request_id,
                payload: final_payload,
            });
            st.on_ready.clone()
        };
        if let Some(cb) = wake {
            cb();
        }
        true
    }

    /// Convenience helper resolving `request_id` with [`NveHostStatus::Ok`].
    #[inline]
    pub fn complete_ok(&self, request_id: u64, payload: Vec<u8>) -> bool {
        self.complete(request_id, NveHostStatus::Ok, payload)
    }

    /// Convenience helper resolving `request_id` with the status mapped from `err`.
    #[inline]
    pub fn complete_err(&self, request_id: u64, err: &ServiceError) -> bool {
        self.complete(request_id, err.to_status(), Vec::new())
    }

    /// Enqueues an unsolicited host-to-app `Push` record into the next drained batch.
    /// Payloads exceeding [`NVE_HOST_BATCH_MAX_PAYLOAD`] are dropped and counted at ingress.
    pub fn push_event(&self, service_id: u32, event_id: u32, payload: Vec<u8>) {
        let wake = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if payload.len() > NVE_HOST_BATCH_MAX_PAYLOAD {
                st.dropped_oversized_records = st.dropped_oversized_records.saturating_add(1);
                return;
            }
            st.records.push_back(QueuedRecord {
                kind: NveHostEventKind::Push,
                flags: 0,
                status: NveHostStatus::Ok,
                service_id,
                method_or_event_or_channel: event_id,
                request_id: 0,
                payload,
            });
            st.on_ready.clone()
        };
        if let Some(cb) = wake {
            cb();
        }
    }

    /// Enqueues an inbound `Channel` record into the next drained batch.
    /// Payloads exceeding [`NVE_HOST_BATCH_MAX_PAYLOAD`] are dropped and counted at ingress.
    pub fn push_channel(&self, channel_id: u32, retain: bool, payload: Vec<u8>) {
        let flags = if retain {
            NVE_HOST_RECORD_FLAG_RETAIN
        } else {
            0
        };
        let wake = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if payload.len() > NVE_HOST_BATCH_MAX_PAYLOAD {
                st.dropped_oversized_records = st.dropped_oversized_records.saturating_add(1);
                return;
            }
            st.records.push_back(QueuedRecord {
                kind: NveHostEventKind::Channel,
                flags,
                status: NveHostStatus::Ok,
                service_id: SERVICE_CHANNEL,
                method_or_event_or_channel: channel_id,
                request_id: 0,
                payload,
            });
            st.on_ready.clone()
        };
        if let Some(cb) = wake {
            cb();
        }
    }

    /// Number of oversized payloads downgraded (`Response`) or dropped (`Push`/`Channel`) at ingress.
    pub fn dropped_oversized_count(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .dropped_oversized_records
    }

    /// Flushes every currently in-flight `Pending` request as a [`NveHostStatus::Cancelled`]
    /// response record so callers never hang across unbind, drop, or hot reload.
    pub fn cancel_all_pending(&self) -> usize {
        let (cancelled, wake) = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let mut count = 0usize;
            if let Some((request_id, meta)) = st.fast_in_flight.take() {
                st.records.push_back(QueuedRecord {
                    kind: NveHostEventKind::Response,
                    flags: 0,
                    status: NveHostStatus::Cancelled,
                    service_id: meta.service_id,
                    method_or_event_or_channel: meta.method_id,
                    request_id,
                    payload: Vec::new(),
                });
                count += 1;
            }
            if !st.overflow_in_flight.is_empty() {
                let overflow = std::mem::take(&mut st.overflow_in_flight);
                for (request_id, meta) in overflow {
                    st.records.push_back(QueuedRecord {
                        kind: NveHostEventKind::Response,
                        flags: 0,
                        status: NveHostStatus::Cancelled,
                        service_id: meta.service_id,
                        method_or_event_or_channel: meta.method_id,
                        request_id,
                        payload: Vec::new(),
                    });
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

    /// Number of currently unresolved in-flight `Pending` requests.
    pub fn in_flight_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .in_flight_len()
    }

    /// Number of queued outbound records waiting to be drained into an `NveHostEventBatch`.
    pub fn queued_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .records
            .len()
    }

    /// Consumes a single queued `Response` record matching `request_id` for in-process polling.
    pub fn take_completed_response(
        &self,
        request_id: u64,
    ) -> Option<Result<Vec<u8>, ServiceError>> {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let pos = st
            .records
            .iter()
            .position(|r| r.kind == NveHostEventKind::Response && r.request_id == request_id)?;
        let rec = st.records.remove(pos)?;
        if rec.status.is_ok() {
            Some(Ok(rec.payload))
        } else {
            Some(Err(ServiceError::from_status(rec.status)))
        }
    }

    /// Drains queued records into `builder` (respecting `u16::MAX` per batch) and returns how
    /// many records were encoded.
    ///
    /// Never discards already-encoded records on a later error and re-fires `on_ready` outside
    /// the lock whenever queued records remain after hitting the per-batch cap.
    pub fn drain_batch_into(
        &self,
        builder: &mut NveHostEventBatchBuilder,
    ) -> Result<usize, NveHostBatchError> {
        let (result, remaining_wake) = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let mut written = 0usize;
            let mut fatal_err = None;
            while let Some(front) = st.records.front() {
                if usize::from(builder.len()) >= usize::from(u16::MAX) {
                    break;
                }
                match builder.push_record(
                    front.kind,
                    front.flags,
                    front.status,
                    front.service_id,
                    front.method_or_event_or_channel,
                    front.request_id,
                    &front.payload,
                ) {
                    Ok(()) => {
                        let _ = st.records.pop_front();
                        written += 1;
                    }
                    Err(NveHostBatchError::PayloadTooLarge(_)) => {
                        let _ = st.records.pop_front();
                        st.dropped_oversized_records =
                            st.dropped_oversized_records.saturating_add(1);
                    }
                    Err(NveHostBatchError::CountOverflow) => break,
                    Err(err) => {
                        if written == 0 {
                            fatal_err = Some(err);
                        }
                        break;
                    }
                }
            }
            let wake = (!st.records.is_empty()).then(|| st.on_ready.clone()).flatten();
            let res = match fatal_err {
                Some(err) => Err(err),
                None => Ok(written),
            };
            (res, wake)
        };
        if let Some(cb) = remaining_wake {
            cb();
        }
        result
    }

    /// Drains all queued records (up to `u16::MAX`) into a canonical `NveHostEventBatch` byte
    /// buffer, returning `None` if no records were written.
    pub fn drain_batch(&self) -> Option<Vec<u8>> {
        if self.queued_count() == 0 {
            return None;
        }
        let mut builder = NveHostEventBatchBuilder::new();
        let _ = self.drain_batch_into(&mut builder);
        (!builder.is_empty()).then(|| builder.into_bytes())
    }
}
