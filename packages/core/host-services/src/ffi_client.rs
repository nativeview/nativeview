//! Binary C-ABI client (`FfiHostServices`) backing `NVE_IFACE_HOST = 5`.
//!
//! Uses a 4 KiB stack buffer fast-path on every `NveHostCallbacks::invoke` call, automatically
//! retries once with an exact-sized heap buffer on `NVE_HOST_BUFFER_TOO_SMALL`, and resolves
//! async requests and host events directly via [`RequestTable`] and [`TypedEventBus`].

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nve_abi::{
    NveBufferSlice, NveHostBatchError, NveHostCallbacks, NveHostEventBatchRef, NveHostEventKind,
    NveHostStatus, NVE_CHANNEL_FLAG_RETAIN,
};
use nve_interop::{ChannelPayload, NveChannelBus, PayloadEncoding};

use crate::error::ServiceError;
use crate::events::TypedEventBus;
use crate::provider::{
    HostChannelEvent, HostEvent, HostPushEvent, HostServiceProvider, InvokeResult, ResponseBuf,
};
pub use crate::provider::FFI_STACK_BUF_SIZE;

/// Defensive cap (64 MiB) against a buggy or hostile host requesting unbounded retry allocation.
pub const FFI_MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;

/// Summary returned by [`FfiHostServices::ingest_batch`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatchIngestStats {
    pub responses: usize,
    pub pushes: usize,
    pub channels: usize,
}

impl BatchIngestStats {
    #[inline]
    pub const fn total(&self) -> usize {
        self.responses + self.pushes + self.channels
    }
}

type AsyncCallback = Box<dyn FnOnce(Result<Vec<u8>, ServiceError>) + Send + 'static>;

enum RequestSlot {
    Pending { callback: Option<AsyncCallback> },
    Completed(Result<Vec<u8>, ServiceError>),
}

/// Tracks in-flight and resolved async `NVE_HOST_PENDING` requests.
///
/// Uses an inline single-entry fast slot so synchronous invocations incur zero heap allocation
/// and enforces **exactly-once** resolution for every pending `request_id`.
#[derive(Default)]
pub struct RequestTable {
    fast: Option<(u64, RequestSlot)>,
    overflow: BTreeMap<u64, RequestSlot>,
}

impl RequestTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_pending(&mut self, request_id: u64, callback: Option<AsyncCallback>) {
        if let Some((id, slot)) = &self.fast
            && *id == request_id
            && matches!(slot, RequestSlot::Completed(_))
        {
            return;
        }
        if matches!(self.overflow.get(&request_id), Some(RequestSlot::Completed(_))) {
            return;
        }
        let next = RequestSlot::Pending { callback };
        if self.fast.is_none() && !self.overflow.contains_key(&request_id) {
            self.fast = Some((request_id, next));
        } else if let Some((id, slot)) = &mut self.fast
            && *id == request_id
        {
            *slot = next;
        } else {
            self.overflow.insert(request_id, next);
        }
    }

    /// Removes a pre-registered pending slot after synchronous completion or error, returning any
    /// uninvoked callback so the caller can fire it outside the lock.
    pub fn cancel_pending(&mut self, request_id: u64) -> Option<AsyncCallback> {
        if let Some((id, _)) = &self.fast
            && *id == request_id
        {
            return match self.fast.take() {
                Some((_, RequestSlot::Pending { callback })) => callback,
                Some((id, done @ RequestSlot::Completed(_))) => {
                    self.fast = Some((id, done));
                    None
                }
                None => None,
            };
        }
        match self.overflow.remove(&request_id) {
            Some(RequestSlot::Pending { callback }) => callback,
            Some(done @ RequestSlot::Completed(_)) => {
                self.overflow.insert(request_id, done);
                None
            }
            None => None,
        }
    }

    /// Resolves `request_id` from a completed async host response **exactly once**.
    /// Returns any registered callback so the caller can invoke it outside the mutex lock.
    /// Duplicate or unknown `request_id` completions are ignored cleanly.
    pub fn resolve(
        &mut self,
        request_id: u64,
        result: Result<Vec<u8>, ServiceError>,
    ) -> Option<(AsyncCallback, Result<Vec<u8>, ServiceError>)> {
        if let Some((id, _)) = &self.fast
            && *id == request_id
        {
            return match self.fast.take() {
                Some((_, RequestSlot::Pending { callback: Some(cb) })) => Some((cb, result)),
                Some((id, RequestSlot::Pending { callback: None })) => {
                    self.fast = Some((id, RequestSlot::Completed(result)));
                    None
                }
                Some((id, done @ RequestSlot::Completed(_))) => {
                    self.fast = Some((id, done));
                    None
                }
                None => None,
            };
        }
        match self.overflow.remove(&request_id) {
            Some(RequestSlot::Pending { callback: Some(cb) }) => Some((cb, result)),
            Some(RequestSlot::Pending { callback: None }) => {
                self.overflow
                    .insert(request_id, RequestSlot::Completed(result));
                None
            }
            Some(done @ RequestSlot::Completed(_)) => {
                self.overflow.insert(request_id, done);
                None
            }
            None => None,
        }
    }

    /// Resolves every currently `Pending` slot as [`ServiceError::Cancelled`].
    /// Callback-bearing slots are removed and returned for lock-free invocation; polled slots
    /// transition to `Completed(Err(ServiceError::Cancelled))`.
    pub fn cancel_all_pending(&mut self) -> Vec<AsyncCallback> {
        let mut callbacks = Vec::new();
        if let Some((id, slot)) = self.fast.take() {
            match slot {
                RequestSlot::Pending { callback: Some(cb) } => callbacks.push(cb),
                RequestSlot::Pending { callback: None } => {
                    self.fast = Some((id, RequestSlot::Completed(Err(ServiceError::Cancelled))));
                }
                done @ RequestSlot::Completed(_) => {
                    self.fast = Some((id, done));
                }
            }
        }
        let ids: Vec<u64> = self
            .overflow
            .iter()
            .filter_map(|(&id, slot)| matches!(slot, RequestSlot::Pending { .. }).then_some(id))
            .collect();
        for id in ids {
            if let Some(RequestSlot::Pending { callback }) = self.overflow.remove(&id) {
                match callback {
                    Some(cb) => callbacks.push(cb),
                    None => {
                        self.overflow
                            .insert(id, RequestSlot::Completed(Err(ServiceError::Cancelled)));
                    }
                }
            }
        }
        callbacks
    }

    pub fn take_completed(&mut self, request_id: u64) -> Option<Result<Vec<u8>, ServiceError>> {
        if let Some((id, RequestSlot::Completed(_))) = &self.fast
            && *id == request_id
            && let Some((_, RequestSlot::Completed(res))) = self.fast.take()
        {
            return Some(res);
        }
        if matches!(self.overflow.get(&request_id), Some(RequestSlot::Completed(_)))
            && let Some(RequestSlot::Completed(res)) = self.overflow.remove(&request_id)
        {
            return Some(res);
        }
        None
    }

    pub fn pending_count(&self) -> usize {
        let fast = usize::from(matches!(
            self.fast,
            Some((_, RequestSlot::Pending { .. }))
        ));
        fast + self
            .overflow
            .values()
            .filter(|s| matches!(s, RequestSlot::Pending { .. }))
            .count()
    }
}

struct FfiClientState {
    callbacks: Option<NveHostCallbacks>,
    requests: RequestTable,
    events: VecDeque<HostEvent>,
    channel_bus: Option<Arc<Mutex<NveChannelBus>>>,
}

/// C-ABI host capability client wrapping [`NveHostCallbacks`] with an optional in-process
/// [`TypedEventBus`] and `NveHostApi::dispatch_host_events` bridge.
pub struct FfiHostServices {
    next_request_id: AtomicU64,
    typed_events: Arc<TypedEventBus>,
    state: Mutex<FfiClientState>,
}

impl Default for FfiHostServices {
    fn default() -> Self {
        Self::new()
    }
}

impl FfiHostServices {
    pub fn new() -> Self {
        Self {
            next_request_id: AtomicU64::new(1),
            typed_events: Arc::new(TypedEventBus::new()),
            state: Mutex::new(FfiClientState {
                callbacks: None,
                requests: RequestTable::new(),
                events: VecDeque::new(),
                channel_bus: None,
            }),
        }
    }

    pub fn typed_events(&self) -> &Arc<TypedEventBus> {
        &self.typed_events
    }

    pub fn with_callbacks(callbacks: NveHostCallbacks) -> Self {
        let client = Self::new();
        client.bind(Some(callbacks));
        client
    }

    /// Binds or unbinds the host callback table supplied via `NveHostApi::bind_host`.
    ///
    /// Flushes any in-flight pending async requests as [`ServiceError::Cancelled`] whenever
    /// unbinding or replacing an active host binding (e.g., on Tier-2 hot reload or teardown).
    pub fn bind(&self, callbacks: Option<NveHostCallbacks>) {
        let cancelled = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let should_cancel = callbacks.is_none() || guard.callbacks.is_some();
            guard.callbacks = callbacks;
            if should_cancel {
                guard.requests.cancel_all_pending()
            } else {
                Vec::new()
            }
        };
        for cb in cancelled {
            cb(Err(ServiceError::Cancelled));
        }
    }

    /// Cancels all in-flight pending requests as [`ServiceError::Cancelled`].
    pub fn cancel_all_pending(&self) -> usize {
        let cancelled = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.requests.cancel_all_pending()
        };
        let count = cancelled.len();
        for cb in cancelled {
            cb(Err(ServiceError::Cancelled));
        }
        count
    }

    /// Validates and routes a canonical `NveHostEventBatch` (`NVHB` v1) byte slice:
    /// - `Response` → [`RequestTable::resolve`] (invoking callbacks outside the lock)
    /// - `Push` → [`TypedEventBus`] (`HostPushEvent`) + inbound [`HostEvent`] queue
    /// - `Channel` → attached [`NveChannelBus`] + [`TypedEventBus`] (`HostChannelEvent`) + queue
    pub fn ingest_batch(&self, batch: &[u8]) -> Result<BatchIngestStats, NveHostBatchError> {
        let parsed = NveHostEventBatchRef::parse(batch)?;
        let mut stats = BatchIngestStats::default();
        for rec in parsed.iter() {
            match rec.kind {
                NveHostEventKind::Response => {
                    self.resolve_async_response(rec.request_id, rec.status, rec.payload.to_vec());
                    stats.responses += 1;
                }
                NveHostEventKind::Push => {
                    self.push_host_event(
                        rec.service_id,
                        rec.method_or_event_or_channel,
                        rec.payload.to_vec(),
                    );
                    stats.pushes += 1;
                }
                NveHostEventKind::Channel => {
                    self.push_channel_message(
                        rec.method_or_event_or_channel,
                        rec.is_retained(),
                        rec.payload.to_vec(),
                    );
                    stats.channels += 1;
                }
            }
        }
        Ok(stats)
    }

    /// Returns `true` if a host callback table is currently bound.
    pub fn is_bound(&self) -> bool {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.callbacks.is_some()
    }

    /// Attaches an [`NveChannelBus`] that receives channel messages forwarded via
    /// [`Self::push_channel_message`].
    pub fn attach_channel_bus(&self, bus: Arc<Mutex<NveChannelBus>>) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.channel_bus = Some(bus);
    }

    /// Number of currently unresolved `NVE_HOST_PENDING` requests in the request table.
    pub fn pending_request_count(&self) -> usize {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.requests.pending_count()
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
        let (cb, request_id) = self.prepare_invoke()?;
        let Some(invoke_fn) = cb.invoke else {
            return Err(ServiceError::Unsupported);
        };

        // Register pending BEFORE calling across FFI so a fast cross-thread or re-entrant
        // `resolve_async_response` can never race ahead and be overwritten.
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .requests
                .register_pending(request_id, Some(Box::new(on_complete)));
        }

        match self.exec_invoke_with_retry(
            cb.host_ctx,
            invoke_fn,
            service_id,
            method_id,
            request_id,
            request,
        ) {
            Ok(InvokeResult::Ready(bytes)) => {
                let callback = {
                    let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    guard.requests.cancel_pending(request_id)
                };
                if let Some(cb) = callback {
                    cb(Ok(bytes.into_vec()));
                }
                Ok(None)
            }
            Ok(InvokeResult::Pending { request_id }) => Ok(Some(request_id)),
            Err(err) => {
                let callback = {
                    let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    guard.requests.cancel_pending(request_id)
                };
                if let Some(cb) = callback {
                    cb(Err(err.clone()));
                }
                Err(err)
            }
        }
    }

    /// Resolves a pending async request directly without intermediate batch encoding.
    pub fn resolve_async_response(
        &self,
        request_id: u64,
        status: NveHostStatus,
        payload: Vec<u8>,
    ) {
        let outcome = if status.is_ok() {
            Ok(payload)
        } else {
            Err(ServiceError::from_status(status))
        };
        let cb_pair = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.requests.resolve(request_id, outcome)
        };
        if let Some((cb, res)) = cb_pair {
            cb(res);
        }
    }

    /// Enqueues a host push event and publishes [`HostPushEvent`] on [`TypedEventBus`].
    pub fn push_host_event(&self, service_id: u32, event_id: u32, payload: Vec<u8>) {
        let ev = HostPushEvent {
            service_id,
            event_id,
            payload,
        };
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.events.push_back(HostEvent::Push(ev.clone()));
        }
        let _ = self.typed_events.publish(ev);
    }

    /// Enqueues a channel message, publishes [`HostChannelEvent`] on [`TypedEventBus`], and
    /// forwards it to any attached [`NveChannelBus`].
    pub fn push_channel_message(&self, channel_id: u32, retain: bool, payload: Vec<u8>) {
        let ev = HostChannelEvent {
            channel_id,
            retain,
            payload: payload.clone(),
        };
        let attached_bus = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.events.push_back(HostEvent::Channel(ev.clone()));
            guard.channel_bus.clone()
        };
        let _ = self.typed_events.publish(ev);
        if let Some(bus_arc) = attached_bus {
            let mut bus = bus_arc.lock().unwrap_or_else(|e| e.into_inner());
            let _ = bus.publish_by_id(
                channel_id,
                None,
                PayloadEncoding::Binary,
                ChannelPayload::from_vec(payload),
                retain,
            );
        }
    }

    fn prepare_invoke(&self) -> Result<(NveHostCallbacks, u64), ServiceError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let cb = guard.callbacks.ok_or(ServiceError::Unsupported)?;
        let req_id = self.next_request_id.fetch_add(1, Ordering::Relaxed);
        Ok((cb, req_id))
    }

    fn exec_invoke_with_retry(
        &self,
        host_ctx: *mut std::ffi::c_void,
        invoke_fn: nve_abi::NveHostInvokeFn,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        let req_slice = NveBufferSlice::from_slice(request);

        let mut stack_buf = [0u8; FFI_STACK_BUF_SIZE];
        let mut out_len: usize = 0;

        // SAFETY: `invoke_fn` and `host_ctx` were supplied via `bind_host`; `req_slice`, `stack_buf`,
        // and `out_len` remain valid for the synchronous FFI invocation.
        let raw_status = unsafe {
            invoke_fn(
                host_ctx,
                service_id,
                method_id,
                request_id,
                req_slice,
                stack_buf.as_mut_ptr(),
                stack_buf.len(),
                &mut out_len,
            )
        };

        match NveHostStatus::from_i32(raw_status) {
            NveHostStatus::Ok => {
                if out_len > stack_buf.len() {
                    return Err(ServiceError::InternalError(format!(
                        "host reported out_len {out_len} > stack cap {}",
                        stack_buf.len()
                    )));
                }
                Ok(InvokeResult::Ready(ResponseBuf::from_inline(
                    stack_buf, out_len,
                )))
            }
            NveHostStatus::Pending => Ok(InvokeResult::Pending { request_id }),
            NveHostStatus::BufferTooSmall => {
                let required = out_len;
                if required == 0 || required > FFI_MAX_RESPONSE_BYTES {
                    return Err(ServiceError::BufferTooSmall { required });
                }
                let mut heap_buf = vec![0u8; required];
                let mut retry_len: usize = 0;
                // SAFETY: `invoke_fn` and `host_ctx` were supplied via `bind_host`; `req_slice`,
                // `heap_buf`, and `retry_len` remain valid for the synchronous retry invocation.
                let retry_status = unsafe {
                    invoke_fn(
                        host_ctx,
                        service_id,
                        method_id,
                        request_id,
                        req_slice,
                        heap_buf.as_mut_ptr(),
                        heap_buf.len(),
                        &mut retry_len,
                    )
                };
                match NveHostStatus::from_i32(retry_status) {
                    NveHostStatus::Ok => {
                        if retry_len > heap_buf.len() {
                            return Err(ServiceError::InternalError(format!(
                                "host reported retry out_len {retry_len} > heap cap {}",
                                heap_buf.len()
                            )));
                        }
                        heap_buf.truncate(retry_len);
                        Ok(InvokeResult::Ready(ResponseBuf::Heap(heap_buf)))
                    }
                    NveHostStatus::Pending => Ok(InvokeResult::Pending { request_id }),
                    NveHostStatus::BufferTooSmall => Err(ServiceError::BufferTooSmall {
                        required: retry_len,
                    }),
                    other => Err(ServiceError::from_status(other)),
                }
            }
            other => Err(ServiceError::from_status(other)),
        }
    }
}

impl Drop for FfiHostServices {
    fn drop(&mut self) {
        let cancelled = self
            .state
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .requests
            .cancel_all_pending();
        for cb in cancelled {
            cb(Err(ServiceError::Cancelled));
        }
    }
}

impl HostServiceProvider for FfiHostServices {
    fn invoke_raw(
        &self,
        service_id: u32,
        method_id: u32,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        let (cb, request_id) = self.prepare_invoke()?;
        let Some(invoke_fn) = cb.invoke else {
            return Err(ServiceError::Unsupported);
        };
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.requests.register_pending(request_id, None);
        }
        let res = self.exec_invoke_with_retry(
            cb.host_ctx,
            invoke_fn,
            service_id,
            method_id,
            request_id,
            request,
        );
        if !matches!(res, Ok(InvokeResult::Pending { .. })) {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let _ = guard.requests.cancel_pending(request_id);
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
        let flags = if retain { NVE_CHANNEL_FLAG_RETAIN } else { 0 };
        // SAFETY: `publish_fn` and `cb.host_ctx` were supplied via `bind_host`; `payload` stays valid for the call.
        let status = unsafe {
            publish_fn(
                cb.host_ctx,
                channel_id,
                flags,
                NveBufferSlice::from_slice(payload),
            )
        };
        let parsed = NveHostStatus::from_i32(status);
        if parsed.is_ok() {
            Ok(())
        } else {
            Err(ServiceError::from_status(parsed))
        }
    }

    fn poll_host_events(&self) -> Vec<HostEvent> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.events.drain(..).collect()
    }

    fn typed_event_bus(&self) -> Option<&TypedEventBus> {
        Some(&self.typed_events)
    }

    fn take_async_response(&self, request_id: u64) -> Option<Result<Vec<u8>, ServiceError>> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.requests.take_completed(request_id)
    }
}
