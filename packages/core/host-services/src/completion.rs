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
    NVE_HOST_RECORD_FLAG_RETAIN, SERVICE_CHANNEL,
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
}

impl CompletionSinkState {
    #[inline]
    fn insert_in_flight(&mut self, request_id: u64, meta: PendingMeta) {
        if let Some((id, existing)) = &mut self.fast_in_flight {
            if *id == request_id {
                *existing = meta;
                return;
            }
            self.overflow_in_flight.insert(request_id, meta);
        } else if let std::collections::btree_map::Entry::Occupied(mut e) =
            self.overflow_in_flight.entry(request_id)
        {
            e.insert(meta);
        } else {
            self.fast_in_flight = Some((request_id, meta));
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
    pub fn register_in_flight(&self, request_id: u64, service_id: u32, method_id: u32) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.insert_in_flight(
            request_id,
            PendingMeta {
                service_id,
                method_id,
            },
        );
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
    /// Returns `true` if this call resolved the request, or `false` if `request_id` was already
    /// resolved, cancelled, or never registered.
    pub fn complete(&self, request_id: u64, status: NveHostStatus, payload: Vec<u8>) -> bool {
        let wake = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(meta) = st.remove_in_flight(request_id) else {
                return false;
            };
            st.records.push_back(QueuedRecord {
                kind: NveHostEventKind::Response,
                flags: 0,
                status,
                service_id: meta.service_id,
                method_or_event_or_channel: meta.method_id,
                request_id,
                payload,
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
    pub fn push_event(&self, service_id: u32, event_id: u32, payload: Vec<u8>) {
        let wake = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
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
    pub fn push_channel(&self, channel_id: u32, retain: bool, payload: Vec<u8>) {
        let flags = if retain {
            NVE_HOST_RECORD_FLAG_RETAIN
        } else {
            0
        };
        let wake = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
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
    pub fn drain_batch_into(
        &self,
        builder: &mut NveHostEventBatchBuilder,
    ) -> Result<usize, NveHostBatchError> {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut written = 0usize;
        while let Some(front) = st.records.front() {
            if usize::from(builder.len()) >= usize::from(u16::MAX) {
                break;
            }
            builder.push_record(
                front.kind,
                front.flags,
                front.status,
                front.service_id,
                front.method_or_event_or_channel,
                front.request_id,
                &front.payload,
            )?;
            let _ = st.records.pop_front();
            written += 1;
        }
        Ok(written)
    }

    /// Drains all queued records into a canonical `NveHostEventBatch` byte buffer, returning
    /// `None` if no records are queued.
    pub fn drain_batch(&self) -> Option<Vec<u8>> {
        if self.queued_count() == 0 {
            return None;
        }
        let mut builder = NveHostEventBatchBuilder::new();
        let written = self.drain_batch_into(&mut builder).ok()?;
        (written > 0).then(|| builder.into_bytes())
    }
}
