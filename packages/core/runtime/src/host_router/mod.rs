//! Runtime-owned lean `NV_IFACE_HOST = 5` router (`RuntimeHostRouter`).
//!
//! Owns one [`CompletionSink`], monotonic per-attach `owner_tag` generation isolation across
//! Tier-2 `cdylib` reloads, central handling of `SERVICE_WINDOW::METHOD_WINDOW_REQUEST_FRAME ->
//! WakeBridge`, cross-thread host completion / push / channel ingress, and zero-allocation idle
//! steady-state batch draining inside `SurfaceRuntime::tick`.

mod caller_slots;
mod events;
mod invoke;
mod slots;

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

use nativeview_abi::{
    HostRequestId, HostServiceId, LatchIntercept, NvBufferSlice, NvHostCallbacks,
    NvHostEventBatchBuilder, NvHostEventCallbackFn, NvHostInvokeCompleteFn, NvHostStatus,
    SurfaceId, WindowStateLatch, METHOD_WINDOW_REQUEST_FRAME, NV_CHANNEL_FLAG_RETAIN,
    SERVICE_WINDOW,
};
use nativeview_host_services::{CompletionSink, HostServiceProvider, InvokeResult};

use crate::app::RuntimeApp;
use crate::wake::WakeBridge;

use caller_slots::{HostCallerSlots, HOST_CALLER_ID_BIT};
use events::{register_router_token, unregister_router_token, HostEventObserverState};
pub(crate) use slots::OwnerBindingHandle;
use slots::{lookup_owner_binding, CallbacksSlot, HostEventObserver, SlotCallGuard};

struct ProviderSinkHook {
    sink: CompletionSink,
    token: u64,
}

impl Drop for ProviderSinkHook {
    fn drop(&mut self) {
        self.sink.remove_direct_completer(self.token);
    }
}

enum HostBackend {
    None,
    Callbacks(Arc<CallbacksSlot>),
    Provider {
        provider: Arc<dyn HostServiceProvider>,
        _sink_hook: Option<ProviderSinkHook>,
    },
}

enum AcquiredBackend {
    None,
    Callbacks(SlotCallGuard),
    Provider(Arc<dyn HostServiceProvider>),
}

/// RAII guard cleaning up an in-flight `CompletionSink` slot unless disarmed on `Pending`.
struct InFlightGuard<'a> {
    sink: &'a CompletionSink,
    host_req_id: u64,
    armed: bool,
}

impl<'a> InFlightGuard<'a> {
    #[inline]
    fn new(sink: &'a CompletionSink, host_req_id: u64) -> Self {
        Self {
            sink,
            host_req_id,
            armed: true,
        }
    }

    #[inline]
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.sink.finish_sync(self.host_req_id);
        }
    }
}

/// Shared state backing [`RuntimeHostRouter`] and every per-attach [`OwnerBindingHandle`].
pub(crate) struct HostRouterShared {
    sink: CompletionSink,
    window_state: WindowStateLatch,
    backend: RwLock<HostBackend>,
    wake: Arc<WakeBridge>,
    has_queued: Arc<AtomicBool>,
    sink_has_queued: Arc<AtomicBool>,
    next_owner_tag: AtomicU64,
    host_caller_slots: HostCallerSlots,
    event_observer: HostEventObserverState,
    router_token: AtomicUsize,
}

impl HostRouterShared {
    fn new(wake: Arc<WakeBridge>) -> Self {
        let sink = CompletionSink::new();
        let has_queued = Arc::new(AtomicBool::new(false));
        let sink_has_queued = Arc::new(AtomicBool::new(false));
        let queued_flag = Arc::clone(&has_queued);
        let sink_flag = Arc::clone(&sink_has_queued);
        let wake_cb = Arc::clone(&wake);
        sink.set_on_ready(Some(Arc::new(move || {
            // `WakeBridge::defer_guard` in `SurfaceRuntime::with_write` defers synchronous wake
            // delivery until after the surface write lock releases.
            sink_flag.store(true, Ordering::SeqCst);
            queued_flag.store(true, Ordering::SeqCst);
            wake_cb.trigger();
        })));
        let backend = RwLock::new(HostBackend::None);
        // Prime OS rwlock storage eagerly so hot-path reads never lazily allocate.
        drop(backend.read());
        Self {
            sink,
            window_state: WindowStateLatch::new(),
            backend,
            wake,
            has_queued,
            sink_has_queued,
            next_owner_tag: AtomicU64::new(1),
            host_caller_slots: HostCallerSlots::new(),
            event_observer: HostEventObserverState::new(),
            router_token: AtomicUsize::new(0),
        }
    }

    #[inline]
    pub(super) fn router_token(&self) -> usize {
        self.router_token.load(Ordering::Acquire)
    }

    fn alloc_owner_tag(&self) -> u64 {
        loop {
            let tag = self.next_owner_tag.fetch_add(1, Ordering::Relaxed);
            if tag != 0 {
                return tag;
            }
        }
    }

    fn acquire_backend(&self) -> AcquiredBackend {
        let guard = self.backend.read().unwrap_or_else(|e| e.into_inner());
        match &*guard {
            HostBackend::None => AcquiredBackend::None,
            HostBackend::Callbacks(slot) => AcquiredBackend::Callbacks(slot.enter()),
            HostBackend::Provider { provider, .. } => AcquiredBackend::Provider(Arc::clone(provider)),
        }
    }

    fn swap_backend(&self, next: HostBackend) {
        let prev = {
            let mut guard = self.backend.write().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut *guard, next)
        };
        if let HostBackend::Callbacks(old_slot) = prev {
            old_slot.drain_other_threads();
        }
    }
}

/// Runtime-owned `NV_IFACE_HOST = 5` router attached to one [`crate::SurfaceRuntime`].
pub struct RuntimeHostRouter {
    shared: Arc<HostRouterShared>,
}

impl RuntimeHostRouter {
    pub(crate) fn new(wake: Arc<WakeBridge>) -> Self {
        let shared = Arc::new(HostRouterShared::new(wake));
        let tok = register_router_token(&shared);
        shared.router_token.store(tok, Ordering::Release);
        Self { shared }
    }

    /// Allocates a fresh generational [`OwnerBindingHandle`] with a unique monotonic `owner_tag`.
    pub(crate) fn new_owner_binding(&self) -> OwnerBindingHandle {
        OwnerBindingHandle::register(self.shared.alloc_owner_tag(), Arc::clone(&self.shared))
    }

    /// Installs or clears the host's raw C-ABI [`NvHostCallbacks`] table, synchronously draining
    /// any other threads' in-flight host calls before returning without deadlocking on same-thread
    /// re-entrancy.
    pub fn set_callbacks(&self, callbacks: Option<NvHostCallbacks>) {
        let next = match callbacks {
            Some(cb) => HostBackend::Callbacks(CallbacksSlot::new(cb)),
            None => HostBackend::None,
        };
        self.shared.swap_backend(next);
    }

    /// Installs or clears an in-process Rust [`HostServiceProvider`], synchronously draining any
    /// prior C-callback slot's cross-thread calls before returning.
    pub fn set_provider(&self, provider: Option<Arc<dyn HostServiceProvider>>) {
        let next = match provider {
            Some(p) => {
                let sink_hook = p.host_completion_sink().map(|sink| {
                    let weak = Arc::downgrade(&self.shared);
                    let token = sink.add_direct_completer(Arc::new(move |req_id, status, payload| {
                        if (req_id & HOST_CALLER_ID_BIT) == 0 {
                            return false;
                        }
                        let Some(shared) = weak.upgrade() else {
                            return false;
                        };
                        shared.host_caller_slots.complete(req_id, status, payload)
                    }));
                    ProviderSinkHook {
                        sink: sink.clone(),
                        token,
                    }
                });
                HostBackend::Provider {
                    provider: p,
                    _sink_hook: sink_hook,
                }
            }
            None => HostBackend::None,
        };
        self.shared.swap_backend(next);
    }

    /// Clears the installed callbacks/provider without touching pending sink queues (used early
    /// in teardown so no new host callbacks fire while draining readers).
    pub(crate) fn clear_callbacks(&self) {
        self.set_callbacks(None);
    }

    /// Clears `on_ready`, callbacks, event observer, latched insets, and pending sink state on drop.
    pub(crate) fn shutdown(&self) {
        let tok = self.shared.router_token.swap(0, Ordering::AcqRel);
        unregister_router_token(tok);
        self.shared.event_observer.clear();
        let _ = self.shared.host_caller_slots.cancel_all();
        self.shared.sink.set_on_ready(None);
        self.set_callbacks(None);
        self.shared.sink.discard_all_pending();
        self.shared.window_state.clear();
        self.shared.sink_has_queued.store(false, Ordering::Release);
        self.shared.has_queued.store(false, Ordering::Release);
    }

    /// Re-arms any latched window insets (`KeyboardInsets` / `SafeAreaInsets`) when a new app
    /// attaches (cold start or Tier-2 `cdylib` hot reload) so tick 0 always sees current insets.
    pub(crate) fn on_app_attached(&self) -> bool {
        if self.shared.window_state.rearm() {
            self.shared.has_queued.store(true, Ordering::SeqCst);
            true
        } else {
            false
        }
    }

    /// Discards all in-flight and queued `Response` records belonging to `owner_tag` so a reloaded
    /// generation never sees stale responses.
    pub(crate) fn discard_pending_for_owner(&self, owner_tag: u64) -> usize {
        self.shared.sink.discard_pending_for_owner(owner_tag)
    }

    /// Completes an asynchronous `Pending` host request from ANY thread. Returns `true` when
    /// `request_id` was live and resolved, or `false` when stale/unknown/duplicate (safely dropped).
    pub fn complete_request(
        &self,
        request_id: HostRequestId,
        status: NvHostStatus,
        payload: &[u8],
    ) -> bool {
        if (request_id.raw() & HOST_CALLER_ID_BIT) != 0 {
            return self
                .shared
                .host_caller_slots
                .complete(request_id.raw(), status, payload);
        }
        self.shared
            .sink
            .complete(request_id.raw(), status, payload.to_vec())
    }

    /// Invokes a host/runtime service from the host side through this router (falling back to
    /// registered `DirectHostRegistry` wire bridges when the router backend is absent or returns
    /// `Unsupported`).
    ///
    /// # Safety
    /// `request`, `out_buf`, `out_len`, `out_request_id`, and `(on_complete, complete_ctx)` must
    /// satisfy the `NvRuntimeApi::invoke_host_service` C ABI contract.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn invoke_from_host(
        &self,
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
        cached_surface_token: &AtomicU64,
    ) -> i32 {
        // SAFETY: Forwarded caller contract.
        unsafe {
            invoke::invoke_from_host(
                &self.shared,
                owner_tag,
                service_id,
                method_id,
                request,
                out_buf,
                out_cap,
                out_len,
                out_request_id,
                on_complete,
                complete_ctx,
                cached_surface_token,
            )
        }
    }

    /// Cancels a single in-flight host-side request (`request_id != 0`, matching `owner_tag`) or
    /// every in-flight host-side request belonging to `owner_tag` (`request_id == 0`,
    /// `owner_tag != 0`), firing each cancelled slot's `on_complete` with `NvHostStatus::Cancelled`
    /// outside internal locks. Returns the number of cancelled requests.
    pub fn cancel_host_request(&self, owner_tag: u64, request_id: HostRequestId) -> u32 {
        self.shared
            .host_caller_slots
            .cancel(owner_tag, request_id.raw())
    }

    /// Installs or clears the host-side event observer callback (draining cross-thread calls when
    /// replacing or clearing). When installed, receives events from both `push_event` and
    /// `DirectEventHub` (filtered to `surface_filter` plus broadcasts).
    pub fn set_event_observer(
        &self,
        surface_filter: Option<SurfaceId>,
        cb: Option<NvHostEventCallbackFn>,
        ctx: *mut c_void,
    ) {
        let obs = cb.map(|cb| HostEventObserver { cb, ctx });
        self.shared
            .event_observer
            .set(&self.shared, surface_filter, obs);
    }

    /// Number of currently in-flight host-side async requests tracked by this router.
    #[inline]
    pub fn host_caller_in_flight_count(&self) -> usize {
        self.shared.host_caller_slots.in_flight_count()
    }

    /// Enqueues an unsolicited host push event from ANY thread and triggers [`WakeBridge`].
    ///
    /// Canonical `SERVICE_WINDOW` inset updates (`NV_EVENT_WINDOW_KEYBOARD_INSETS`,
    /// `NV_EVENT_WINDOW_SAFE_AREA_INSETS`) are intercepted before `CompletionSink` into an inline
    /// coalescing latch with zero heap allocations and bit-identical deduplication.
    pub fn push_event(&self, service_id: HostServiceId, event_id: u32, payload: &[u8]) {
        self.shared
            .event_observer
            .emit(service_id, event_id, 0, payload);
        match self
            .shared
            .window_state
            .try_intercept(service_id.raw(), event_id, payload)
        {
            LatchIntercept::Updated => {
                self.shared.has_queued.store(true, Ordering::SeqCst);
                self.shared.wake.trigger();
                return;
            }
            LatchIntercept::Unchanged | LatchIntercept::IgnoredInvalid => return,
            LatchIntercept::PassThrough => {}
        }
        self.shared
            .sink
            .push_event(service_id.raw(), event_id, payload.to_vec());
    }

    /// Enqueues an inbound host channel message from ANY thread and triggers [`WakeBridge`].
    pub fn publish_channel(&self, channel_id: u32, flags: u32, payload: &[u8]) {
        let retain = (flags & NV_CHANNEL_FLAG_RETAIN) != 0;
        self.shared
            .sink
            .push_channel(channel_id, retain, payload.to_vec());
    }

    /// Drains queued records for `owner_tag` (plus unscoped `Push`/`Channel` records) into
    /// `builder` and delivers the canonical `NVHB` v1 batch to `app.dispatch_host_events`.
    ///
    /// **Zero-allocation idle fast path**: when no records were queued since the last drain,
    /// returns `(false, false)` after a single atomic load without locking or touching `builder`.
    ///
    /// Returns `(app_dirtied, has_more_queued)`.
    pub(crate) fn drain_into_app(
        &self,
        owner_tag: u64,
        builder: &mut NvHostEventBatchBuilder,
        app: &mut dyn RuntimeApp,
    ) -> (bool, bool) {
        if !self.shared.has_queued.load(Ordering::Acquire) {
            return (false, false);
        }
        self.shared.has_queued.store(false, Ordering::SeqCst);
        builder.clear();
        let mut written = self.shared.window_state.drain_into(builder);
        if self.shared.sink_has_queued.swap(false, Ordering::SeqCst) {
            written += self
                .shared
                .sink
                .drain_owner_and_broadcasts_into(owner_tag, builder)
                .unwrap_or(0);
        }
        let more_after_drain = self.shared.has_queued.load(Ordering::SeqCst);
        if written == 0 {
            return (false, more_after_drain);
        }
        let dirtied = app.dispatch_host_events(builder.as_bytes());
        let more = more_after_drain || self.shared.has_queued.load(Ordering::SeqCst);
        (dirtied, more)
    }

    /// The latched `SERVICE_WINDOW` state (host environment, insets) the host pushed. A paired
    /// surface has no local app to drain it into: its pairing session forwards it to the remote
    /// app instead (`PairSession::flush_window_state`).
    #[inline]
    pub(crate) fn window_state(&self) -> &WindowStateLatch {
        &self.shared.window_state
    }

    /// The latched `SERVICE_WINDOW` state (host environment, insets) as one host-event batch
    /// (empty when the host pushed none), for an app prepared before it attaches.
    pub fn window_state_events(&self) -> Vec<u8> {
        let mut builder = NvHostEventBatchBuilder::new();
        self.shared.window_state.write_current_into(&mut builder);
        if builder.is_empty() {
            return Vec::new();
        }
        builder.into_bytes()
    }

    /// Number of currently in-flight async `Pending` requests tracked by this router.
    #[inline]
    pub fn in_flight_count(&self) -> usize {
        self.shared.sink.in_flight_count()
    }
}

/// Safely unbinds (`active = false`, removes generational binding token, `bind_host(None)`),
/// discards `owner_tag`'s pending records, drops `old_app`, and drops `old_binding`.
pub(crate) fn unbind_and_drop_app(
    old_app: Option<Box<dyn RuntimeApp>>,
    old_binding: Option<OwnerBindingHandle>,
    router: &RuntimeHostRouter,
) {
    if let Some(ref b) = old_binding {
        b.deactivate();
    }
    if let Some(mut app) = old_app {
        app.bind_host(None);
        if let Some(ref b) = old_binding {
            let _ = router.discard_pending_for_owner(b.owner_tag());
        }
        drop(app);
    } else if let Some(ref b) = old_binding {
        let _ = router.discard_pending_for_owner(b.owner_tag());
    }
    drop(old_binding);
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "C" fn router_invoke(
    host_ctx: *mut c_void,
    service_id: u32,
    method_id: u32,
    caller_request_id: u64,
    request: NvBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if host_ctx.is_null() {
        return NvHostStatus::InvalidArg.as_i32();
    }
    let res = catch_unwind(AssertUnwindSafe(|| {
        let Some(binding) = lookup_owner_binding(host_ctx) else {
            return NvHostStatus::Cancelled.as_i32();
        };
        // SAFETY: Caller guarantees `request` is readable for `request.len` bytes when valid.
        let Some(req_bytes) = (unsafe { request.try_as_slice() }) else {
            return NvHostStatus::InvalidArg.as_i32();
        };

        // Handle `SERVICE_WINDOW::METHOD_WINDOW_REQUEST_FRAME` centrally with 0 allocs.
        if service_id == SERVICE_WINDOW && method_id == METHOD_WINDOW_REQUEST_FRAME {
            if !out_len.is_null() {
                // SAFETY: Caller supplied a writable `out_len` pointer.
                unsafe { *out_len = 0 };
            }
            if binding.active.load(Ordering::Acquire) {
                binding.frame_requested.store(true, Ordering::Release);
                binding.shared.wake.trigger();
            }
            return NvHostStatus::Ok.as_i32();
        }

        if !binding.active.load(Ordering::Acquire) {
            return NvHostStatus::Cancelled.as_i32();
        }

        // Acquire backend and immediately release `backend.read()` BEFORE running host callbacks so
        // re-entrant `set_callbacks`/`set_provider` calls never deadlock.
        match binding.shared.acquire_backend() {
            AcquiredBackend::None => NvHostStatus::Unsupported.as_i32(),
            AcquiredBackend::Callbacks(slot_guard) => {
                let cb = slot_guard.callbacks();
                let Some(invoke_fn) = cb.invoke else {
                    return NvHostStatus::Unsupported.as_i32();
                };
                let Some(host_req_id) = binding.shared.sink.register_in_flight_for_owner(
                    binding.owner_tag,
                    caller_request_id,
                    service_id,
                    method_id,
                ) else {
                    return NvHostStatus::InvalidArg.as_i32();
                };
                let mut in_flight = InFlightGuard::new(&binding.shared.sink, host_req_id);
                if !binding.active.load(Ordering::Acquire) {
                    return NvHostStatus::Cancelled.as_i32();
                }
                // SAFETY: `slot_guard` drains cross-thread `set_callbacks(None)` until this call
                // returns; `request`, `out_buf`, `out_len` satisfy the C ABI contract.
                let rc = unsafe {
                    invoke_fn(
                        cb.host_ctx,
                        service_id,
                        method_id,
                        host_req_id,
                        request,
                        out_buf,
                        out_cap,
                        out_len,
                    )
                };
                if NvHostStatus::from_i32(rc) == NvHostStatus::Pending {
                    in_flight.disarm();
                }
                rc
            }
            AcquiredBackend::Provider(provider) => {
                let Some(host_req_id) = binding.shared.sink.register_in_flight_for_owner(
                    binding.owner_tag,
                    caller_request_id,
                    service_id,
                    method_id,
                ) else {
                    return NvHostStatus::InvalidArg.as_i32();
                };
                let mut in_flight = InFlightGuard::new(&binding.shared.sink, host_req_id);
                if !binding.active.load(Ordering::Acquire) {
                    return NvHostStatus::Cancelled.as_i32();
                }
                match provider.invoke_raw_with_id(service_id, method_id, host_req_id, req_bytes) {
                    Ok(InvokeResult::Ready(bytes)) => {
                        drop(in_flight);
                        if !out_len.is_null() {
                            // SAFETY: Caller supplied a writable `out_len` pointer.
                            unsafe { *out_len = bytes.len() };
                        }
                        if bytes.len() > out_cap {
                            return NvHostStatus::BufferTooSmall.as_i32();
                        }
                        if !bytes.is_empty() {
                            if out_buf.is_null() {
                                return NvHostStatus::InvalidArg.as_i32();
                            }
                            // SAFETY: `out_buf` is non-null with capacity `out_cap >= bytes.len()`.
                            unsafe {
                                std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf, bytes.len());
                            }
                        }
                        NvHostStatus::Ok.as_i32()
                    }
                    Ok(InvokeResult::Pending { .. }) => {
                        in_flight.disarm();
                        if !out_len.is_null() {
                            // SAFETY: Caller supplied a writable `out_len` pointer.
                            unsafe { *out_len = 0 };
                        }
                        NvHostStatus::Pending.as_i32()
                    }
                    Err(err) => err.to_status().as_i32(),
                }
            }
        }
    }));
    match res {
        Ok(code) => code,
        Err(_) => {
            if !out_len.is_null() {
                // SAFETY: Caller supplied a writable `out_len` pointer.
                unsafe { *out_len = 0 };
            }
            NvHostStatus::InternalError.as_i32()
        }
    }
}

pub(super) unsafe extern "C" fn router_channel_publish(
    host_ctx: *mut c_void,
    channel_id: u32,
    flags: u32,
    payload: NvBufferSlice,
) -> i32 {
    if host_ctx.is_null() {
        return NvHostStatus::InvalidArg.as_i32();
    }
    let res = catch_unwind(AssertUnwindSafe(|| {
        let Some(binding) = lookup_owner_binding(host_ctx) else {
            return NvHostStatus::Cancelled.as_i32();
        };
        // SAFETY: Caller guarantees `payload` is readable for `payload.len` bytes when valid.
        let Some(bytes) = (unsafe { payload.try_as_slice() }) else {
            return NvHostStatus::InvalidArg.as_i32();
        };
        if !binding.active.load(Ordering::Acquire) {
            return NvHostStatus::Cancelled.as_i32();
        }
        match binding.shared.acquire_backend() {
            AcquiredBackend::None => NvHostStatus::Unsupported.as_i32(),
            AcquiredBackend::Callbacks(slot_guard) => {
                let cb = slot_guard.callbacks();
                let Some(pub_fn) = cb.channel_publish else {
                    return NvHostStatus::Unsupported.as_i32();
                };
                // SAFETY: `slot_guard` drains cross-thread `set_callbacks(None)`; `payload` validated.
                unsafe { pub_fn(cb.host_ctx, channel_id, flags, payload) }
            }
            AcquiredBackend::Provider(provider) => {
                let retain = (flags & NV_CHANNEL_FLAG_RETAIN) != 0;
                match provider.channel_publish(channel_id, retain, bytes) {
                    Ok(()) => NvHostStatus::Ok.as_i32(),
                    Err(err) => err.to_status().as_i32(),
                }
            }
        }
    }));
    res.unwrap_or_else(|_| NvHostStatus::InternalError.as_i32())
}
