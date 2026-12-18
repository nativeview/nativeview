//! Binary C-ABI client (`FfiHostServices`) backing lean `NV_IFACE_HOST = 5`
//! (`SERVICE_CHANNEL` / `SERVICE_WINDOW`).
//!
//! Performs single-shot 4 KiB stack-buffered `NvHostCallbacks::invoke` calls (returning
//! `ServiceError::BufferTooSmall` if exceeded — variable-length OS capabilities belong on
//! Direct-First `NvBytesSink` instead) and resolves async requests and host events via
//! [`RequestTable`] and [`TypedEventBus`].

use std::sync::{Arc, Mutex};

use nativeview_abi::{
    NvBufferSlice, NvHostBatchError, NvHostCallbacks, NvHostEventBatchRef, NvHostEventKind,
    NvHostStatus, NV_CHANNEL_FLAG_RETAIN,
};
use nativeview_interop::{ChannelPayload, NvChannelBus, PayloadEncoding};

use crate::error::ServiceError;
use crate::events::TypedEventBus;
use crate::provider::{
    next_host_request_id, HostChannelEvent, HostEvent, HostPushEvent, HostServiceProvider,
    InvokeResult, ResponseBuf,
};
pub use crate::provider::FFI_STACK_BUF_SIZE;
use crate::request_table::AsyncCallback;
pub use crate::request_table::RequestTable;

/// Defensive cap (64 MiB) against a buggy or hostile host requesting unbounded retry allocation.
pub const FFI_MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;

/// Summary returned by [`FfiHostServices::ingest_batch`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatchIngestStats {
    /// Total async response records ingested (including cancellations).
    pub responses: usize,
    /// Number of ingested response records carrying `NvHostStatus::Cancelled`.
    pub cancelled_responses: usize,
    /// Unsolicited host-to-app push event records ingested.
    pub pushes: usize,
    /// Inbound `NvChannelBus` message records ingested.
    pub channels: usize,
}

impl BatchIngestStats {
    /// Returns the total number of records ingested across all kinds.
    #[inline]
    pub const fn total(&self) -> usize {
        self.responses + self.pushes + self.channels
    }

    /// Returns the number of non-cancelled async response records ingested.
    #[inline]
    pub const fn non_cancelled_responses(&self) -> usize {
        self.responses.saturating_sub(self.cancelled_responses)
    }
}

/// Synchronous zero-copy push event handler invoked directly from [`FfiHostServices::ingest_batch`]
/// with the borrowed payload slice. Return `true` when handled synchronously (suppresses queuing
/// an owned [`HostPushEvent`] onto [`TypedEventBus`]).
pub type SyncPushHandler = Arc<dyn Fn(u32, u32, &[u8]) -> bool + Send + Sync>;

struct FfiClientState {
    callbacks: Option<NvHostCallbacks>,
    requests: RequestTable,
    channel_bus: Option<Arc<Mutex<NvChannelBus>>>,
    sync_push_handler: Option<SyncPushHandler>,
}

/// C-ABI host capability client wrapping [`NvHostCallbacks`] with an optional in-process
/// [`TypedEventBus`] and `NvHostApi::dispatch_host_events` bridge.
pub struct FfiHostServices {
    typed_events: Arc<TypedEventBus>,
    state: Mutex<FfiClientState>,
}

impl Default for FfiHostServices {
    fn default() -> Self {
        Self::new()
    }
}

impl FfiHostServices {
    /// Creates an unbound [`FfiHostServices`] client.
    pub fn new() -> Self {
        Self {
            typed_events: Arc::new(TypedEventBus::new()),
            state: Mutex::new(FfiClientState {
                callbacks: None,
                requests: RequestTable::new(),
                channel_bus: None,
                sync_push_handler: None,
            }),
        }
    }

    /// Borrows the in-process [`TypedEventBus`] associated with this client.
    pub fn typed_events(&self) -> &Arc<TypedEventBus> {
        &self.typed_events
    }

    /// Creates an [`FfiHostServices`] client immediately bound to `callbacks`.
    pub fn with_callbacks(callbacks: NvHostCallbacks) -> Self {
        let client = Self::new();
        client.bind(Some(callbacks));
        client
    }

    /// Binds or unbinds the host callback table supplied via `NvHostApi::bind_host`.
    ///
    /// Flushes any in-flight pending async requests as [`ServiceError::Cancelled`] whenever
    /// unbinding or replacing an active host binding (e.g., on Tier-2 hot reload or teardown).
    pub fn bind(&self, callbacks: Option<NvHostCallbacks>) {
        let cancelled = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let should_cancel = callbacks.is_none() || guard.callbacks.is_some();
            guard.callbacks = callbacks;
            if should_cancel {
                guard.requests.cancel_all_pending_callbacks().1
            } else {
                Vec::new()
            }
        };
        for cb in cancelled {
            cb.invoke_err(ServiceError::Cancelled);
        }
    }

    /// Cancels all in-flight pending requests (both callback-bearing and polled) as
    /// [`ServiceError::Cancelled`], returning the total count cancelled.
    pub fn cancel_all_pending(&self) -> usize {
        let (total, cancelled) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.requests.cancel_all_pending_callbacks()
        };
        for cb in cancelled {
            cb.invoke_err(ServiceError::Cancelled);
        }
        total
    }

    /// Validates and routes a canonical `NvHostEventBatch` (`NVHB` v1) byte slice over a single
    /// unified delivery path without unnecessary intermediate payload copies:
    /// - `Response` → [`RequestTable::resolve_callback_ref`] (borrows `&[u8]` for borrowed
    ///   callbacks and skips allocation for unknown/error/duplicate IDs)
    /// - `Push` → synchronous [`SyncPushHandler`] if installed and claiming the event, otherwise
    ///   [`TypedEventBus`] (`HostPushEvent`)
    /// - `Channel` → attached [`NvChannelBus::publish_slice_by_id`] directly (0 allocs when
    ///   unretained & unsubscribed; 1 alloc otherwise), or [`TypedEventBus`] (`HostChannelEvent`)
    ///   when no channel bus is attached
    pub fn ingest_batch(&self, batch: &[u8]) -> Result<BatchIngestStats, NvHostBatchError> {
        let parsed = NvHostEventBatchRef::parse(batch)?;
        let mut stats = BatchIngestStats::default();
        for rec in parsed.iter() {
            match rec.kind {
                NvHostEventKind::Response => {
                    self.resolve_async_response_ref(rec.request_id.raw(), rec.status, rec.payload);
                    stats.responses += 1;
                    if rec.status == NvHostStatus::Cancelled {
                        stats.cancelled_responses += 1;
                    }
                }
                NvHostEventKind::Push => {
                    self.push_host_event_ref(
                        rec.service_id.raw(),
                        rec.method_or_event_or_channel,
                        rec.payload,
                    );
                    stats.pushes += 1;
                }
                NvHostEventKind::Channel => {
                    self.push_channel_message_ref(
                        rec.method_or_event_or_channel,
                        rec.is_retained(),
                        rec.payload,
                    );
                    stats.channels += 1;
                }
            }
        }
        Ok(stats)
    }

    /// Installs or clears a synchronous zero-copy push event interceptor invoked from
    /// [`Self::ingest_batch`] / [`Self::push_host_event_ref`] before allocating a queued
    /// [`HostPushEvent`].
    pub fn set_sync_push_handler(&self, handler: Option<SyncPushHandler>) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.sync_push_handler = handler;
    }

    /// Returns `true` if a host callback table is currently bound.
    pub fn is_bound(&self) -> bool {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.callbacks.is_some()
    }

    /// Attaches an [`NvChannelBus`] that receives channel messages forwarded via
    /// [`Self::push_channel_message`].
    pub fn attach_channel_bus(&self, bus: Arc<Mutex<NvChannelBus>>) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.channel_bus = Some(bus);
    }

    /// Number of currently unresolved `NV_HOST_PENDING` requests in the request table.
    pub fn pending_request_count(&self) -> usize {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.requests.pending_count()
    }

    /// Total number of slots currently occupied in [`RequestTable`] (pending + uncollected completed).
    pub fn total_request_slot_count(&self) -> usize {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.requests.total_slot_count()
    }

    /// Invokes a host method and registers `on_complete` for async resolution.
    /// If the host completes synchronously, `on_complete` is invoked immediately.
    pub fn invoke_with_callback<F>(
        &self,
        service_id: u32,
        method_id: u32,
        request: &[u8],
        on_complete: F,
    ) -> Result<Option<u64>, ServiceError>
    where
        F: FnOnce(Result<Vec<u8>, ServiceError>) + Send + 'static,
    {
        self.invoke_with_async_callback(
            service_id,
            method_id,
            request,
            AsyncCallback::Owned(Box::new(on_complete)),
            false,
        )
    }

    /// Invokes a host method and registers a zero-copy borrowing callback `on_complete`.
    ///
    /// Both synchronous completions and [`Self::ingest_batch`] / [`Self::resolve_async_response_ref`]
    /// deliveries pass the payload as `&[u8]` directly with zero `Vec<u8>` allocation.
    pub fn invoke_with_borrowed_callback<F>(
        &self,
        service_id: u32,
        method_id: u32,
        request: &[u8],
        on_complete: F,
    ) -> Result<Option<u64>, ServiceError>
    where
        F: FnOnce(Result<&[u8], ServiceError>) + Send + 'static,
    {
        self.invoke_with_async_callback(
            service_id,
            method_id,
            request,
            AsyncCallback::Borrowed(Box::new(on_complete)),
            false,
        )
    }

    fn invoke_with_async_callback(
        &self,
        service_id: u32,
        method_id: u32,
        request: &[u8],
        callback: AsyncCallback,
        notify_on_pre_err: bool,
    ) -> Result<Option<u64>, ServiceError> {
        // Fetch callbacks and register pending under ONE mutex lock so a concurrent `bind(None)`
        // cannot race between reading `host_ctx` and registering the pending slot.
        let (cb, invoke_fn, request_id) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(cb) = guard.callbacks else {
                drop(guard);
                if notify_on_pre_err {
                    callback.invoke_err(ServiceError::Unsupported);
                }
                return Err(ServiceError::Unsupported);
            };
            let Some(invoke_fn) = cb.invoke else {
                drop(guard);
                if notify_on_pre_err {
                    callback.invoke_err(ServiceError::Unsupported);
                }
                return Err(ServiceError::Unsupported);
            };
            let request_id = next_host_request_id();
            if let Err(returned) = guard
                .requests
                .register_pending_callback(request_id, Some(callback))
            {
                drop(guard);
                let err =
                    ServiceError::InvalidArg(format!("duplicate pending request_id {request_id}"));
                if notify_on_pre_err && let Some(cb_fn) = returned {
                    cb_fn.invoke_err(err.clone());
                }
                return Err(err);
            }
            (cb, invoke_fn, request_id)
        };

        match self.exec_invoke(
            cb.host_ctx,
            invoke_fn,
            service_id,
            method_id,
            request_id,
            request,
        ) {
            Ok(InvokeResult::Ready(bytes)) => {
                let cb_opt = {
                    let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    guard.requests.remove_sync_slot(request_id)
                };
                if let Some(cb_fn) = cb_opt {
                    cb_fn.invoke_buf(Ok(bytes));
                }
                Ok(None)
            }
            Ok(InvokeResult::Pending { request_id }) => Ok(Some(request_id)),
            Err(err) => {
                let cb_opt = {
                    let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    guard.requests.remove_sync_slot(request_id)
                };
                if let Some(cb_fn) = cb_opt {
                    cb_fn.invoke_err(err.clone());
                }
                Err(err)
            }
        }
    }

    /// Resolves a pending async request directly without intermediate batch encoding.
    pub fn resolve_async_response(
        &self,
        request_id: u64,
        status: NvHostStatus,
        payload: Vec<u8>,
    ) {
        let outcome = if status.is_ok() {
            Ok(payload)
        } else {
            Err(ServiceError::from_status(status))
        };
        let cb_pair = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.requests.resolve_callback(request_id, outcome)
        };
        if let Some((cb, res)) = cb_pair {
            cb.invoke_vec(res);
        }
    }

    /// Resolves a pending async request from a borrowed payload slice, avoiding any `Vec<u8>`
    /// allocation for unknown/duplicate IDs, error statuses, and borrowed callbacks.
    pub fn resolve_async_response_ref(
        &self,
        request_id: u64,
        status: NvHostStatus,
        payload: &[u8],
    ) {
        let cb = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .requests
                .resolve_callback_ref(request_id, status, payload)
        };
        if let Some(cb) = cb {
            let outcome = if status.is_ok() {
                Ok(payload)
            } else {
                Err(ServiceError::from_status(status))
            };
            cb.invoke_slice(outcome);
        }
    }

    /// Publishes a host push event onto [`TypedEventBus`] (single unified delivery path).
    pub fn push_host_event(&self, service_id: u32, event_id: u32, payload: Vec<u8>) {
        let _ = self.typed_events.publish(HostPushEvent {
            service_id: nativeview_abi::HostServiceId(service_id),
            event_id: crate::provider::HostEventId(event_id),
            payload,
        });
    }

    /// Routes a borrowed host push payload to an installed [`SyncPushHandler`] with zero
    /// allocations, falling back to queuing an owned [`HostPushEvent`] on [`TypedEventBus`] only
    /// when unhandled.
    pub fn push_host_event_ref(&self, service_id: u32, event_id: u32, payload: &[u8]) {
        let handler = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.sync_push_handler.clone()
        };
        if let Some(h) = handler
            && h(service_id, event_id, payload)
        {
            return;
        }
        self.push_host_event(service_id, event_id, payload.to_vec());
    }

    /// Routes an inbound channel message directly to the attached [`NvChannelBus`] with zero
    /// extra clones, or publishes [`HostChannelEvent`] onto [`TypedEventBus`] when no channel bus
    /// is attached.
    pub fn push_channel_message(&self, channel_id: u32, retain: bool, payload: Vec<u8>) {
        let attached_bus = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.channel_bus.clone()
        };
        if let Some(bus_arc) = attached_bus {
            let mut bus = bus_arc.lock().unwrap_or_else(|e| e.into_inner());
            let _ = bus.publish_by_id(
                channel_id,
                None,
                PayloadEncoding::Binary,
                ChannelPayload::from_vec(payload),
                retain,
            );
        } else {
            let _ = self.typed_events.publish(HostChannelEvent {
                channel_id: crate::provider::HostChannelId(channel_id),
                retain,
                payload,
            });
        }
    }

    /// Routes a borrowed inbound channel payload directly to the attached [`NvChannelBus`] via
    /// [`NvChannelBus::publish_slice_by_id`] (0 allocs when `!retain` and unsubscribed; 1 alloc
    /// otherwise), or queues [`HostChannelEvent`] onto [`TypedEventBus`] when no bus is attached.
    pub fn push_channel_message_ref(&self, channel_id: u32, retain: bool, payload: &[u8]) {
        let attached_bus = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.channel_bus.clone()
        };
        if let Some(bus_arc) = attached_bus {
            let mut bus = bus_arc.lock().unwrap_or_else(|e| e.into_inner());
            let _ = bus.publish_slice_by_id(
                channel_id,
                None,
                PayloadEncoding::Binary,
                payload,
                retain,
            );
        } else {
            let _ = self.typed_events.publish(HostChannelEvent {
                channel_id: crate::provider::HostChannelId(channel_id),
                retain,
                payload: payload.to_vec(),
            });
        }
    }

    /// Drains queued [`HostPushEvent`] and [`HostChannelEvent`] entries into `out`, moving the
    /// underlying event payloads via `Arc::unwrap_or_clone` with zero cloning whenever unshared.
    pub fn poll_host_events_into(&self, out: &mut Vec<HostEvent>) -> usize {
        let mut drained = 0usize;
        self.typed_events.drain_matching_each(|ev| {
            match ev.into_arc::<HostPushEvent>() {
                Ok(push) => {
                    out.push(HostEvent::Push(Arc::unwrap_or_clone(push)));
                    drained += 1;
                    None
                }
                Err(ev) => match ev.into_arc::<HostChannelEvent>() {
                    Ok(ch) => {
                        out.push(HostEvent::Channel(Arc::unwrap_or_clone(ch)));
                        drained += 1;
                        None
                    }
                    Err(other) => Some(other),
                },
            }
        });
        drained
    }

    #[inline]
    fn exec_invoke(
        &self,
        host_ctx: *mut std::ffi::c_void,
        invoke_fn: nativeview_abi::NvHostInvokeFn,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        let req_slice = NvBufferSlice::from_slice(request);
        // Build `InvokeResult::Ready(ResponseBuf::Inline)` in place with uninitialized 4 KiB
        // storage (zero 4 KiB stack memset and zero intermediate by-value copy).
        let mut ready = InvokeResult::Ready(ResponseBuf::new_inline_uninit());
        let mut out_len: usize = 0;
        let (raw_status, cap) = match &mut ready {
            InvokeResult::Ready(resp) => {
                let Some(uninit_buf) = resp.as_uninit_mut() else {
                    return Err(ServiceError::InternalError("inline response buffer unavailable".into()));
                };
                let cap = uninit_buf.len();
                // SAFETY: `invoke_fn`/`host_ctx` come from `bind_host`; `req_slice`, `uninit_buf`
                // (`MaybeUninit<u8>` has identical layout to `u8`), and `out_len` live for the call.
                let status = unsafe {
                    invoke_fn(
                        host_ctx, service_id, method_id, request_id, req_slice,
                        uninit_buf.as_mut_ptr().cast::<u8>(), cap, &mut out_len,
                    )
                };
                (status, cap)
            }
            InvokeResult::Pending { .. } => {
                return Err(ServiceError::InternalError("inline response buffer unavailable".into()));
            }
        };
        match NvHostStatus::from_i32(raw_status) {
            NvHostStatus::Ok => {
                if out_len > cap {
                    return Err(ServiceError::InternalError(format!(
                        "host reported out_len {out_len} > stack cap {cap}"
                    )));
                }
                if let InvokeResult::Ready(resp) = &mut ready {
                    // SAFETY: `invoke_fn` returned `Ok` and initialized `out_len <= cap` bytes.
                    unsafe { resp.set_inline_len(out_len) };
                }
                Ok(ready)
            }
            NvHostStatus::Pending => Ok(InvokeResult::Pending { request_id }),
            NvHostStatus::BufferTooSmall => Err(ServiceError::BufferTooSmall { required: out_len }),
            other => Err(ServiceError::from_status(other)),
        }
    }
}

impl Drop for FfiHostServices {
    fn drop(&mut self) {
        let (_, cancelled) = self
            .state
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .requests
            .cancel_all_pending_callbacks();
        for cb in cancelled {
            cb.invoke_err(ServiceError::Cancelled);
        }
    }
}

impl HostServiceProvider for FfiHostServices {
    fn invoke_raw_with_id(
        &self,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        let (cb, invoke_fn) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let cb = guard.callbacks.ok_or(ServiceError::Unsupported)?;
            let invoke_fn = cb.invoke.ok_or(ServiceError::Unsupported)?;
            if guard
                .requests
                .register_pending_callback(request_id, None)
                .is_err()
            {
                return Err(ServiceError::InvalidArg(format!(
                    "duplicate pending request_id {request_id}"
                )));
            }
            (cb, invoke_fn)
        };
        let res = self.exec_invoke(
            cb.host_ctx,
            invoke_fn,
            service_id,
            method_id,
            request_id,
            request,
        );
        if !matches!(res, Ok(InvokeResult::Pending { .. })) {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let _ = guard.requests.remove_sync_slot(request_id);
        }
        res
    }

    fn channel_publish(
        &self,
        channel_id: u32,
        retain: bool,
        payload: &[u8],
    ) -> Result<(), ServiceError> {
        let cb = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.callbacks.ok_or(ServiceError::Unsupported)?
        };
        let Some(publish_fn) = cb.channel_publish else {
            return Err(ServiceError::Unsupported);
        };
        let flags = if retain { NV_CHANNEL_FLAG_RETAIN } else { 0 };
        // SAFETY: `publish_fn` and `cb.host_ctx` were supplied via `bind_host`; `payload` stays valid for the call.
        let status = unsafe {
            publish_fn(
                cb.host_ctx,
                channel_id,
                flags,
                NvBufferSlice::from_slice(payload),
            )
        };
        let parsed = NvHostStatus::from_i32(status);
        if parsed.is_ok() {
            Ok(())
        } else {
            Err(ServiceError::from_status(parsed))
        }
    }

    fn poll_host_events(&self) -> Vec<HostEvent> {
        let mut out = Vec::new();
        let _ = self.poll_host_events_into(&mut out);
        out
    }

    fn typed_event_bus(&self) -> Option<&TypedEventBus> {
        Some(&self.typed_events)
    }

    fn take_async_response(&self, request_id: u64) -> Option<Result<Vec<u8>, ServiceError>> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.requests.take_completed(request_id)
    }

    fn cancel_pending(&self) -> usize {
        self.cancel_all_pending()
    }
}
