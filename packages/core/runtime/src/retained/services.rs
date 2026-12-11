//! Lean `NV_IFACE_HOST = 5` host service core ([`CoreHostServices`], [`SlotHostBinding`])
//! shared across desktop windows and hot-reloadable app slots with zero optional module deps.

use std::any::{Any, TypeId};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    NvBufferSlice, NvHostCallbacks, NvHostEventBatchBuilder, NvHostStatus,
    METHOD_WINDOW_REQUEST_FRAME, METHOD_WINDOW_SET_INSPECTOR, SERVICE_WINDOW,
};
use nativeview_host_services::{
    dispatch_ffi_channel_publish, dispatch_ffi_invoke, CompletionSink, HostEvent,
    HostServiceProvider, HostServiceRegistry, InvokeResult, ServiceError, TypedEventBus,
};

static NEXT_SLOT_OWNER_TAG: AtomicU64 = AtomicU64::new(1);

type OverlayFlagsSink = Arc<dyn Fn(u64, Option<u8>) + Send + Sync>;

/// Lean `NV_IFACE_HOST = 5` host service core (`SERVICE_WINDOW`, `CompletionSink`, `TypedEventBus`,
/// coalesced app-wake latch, and debug-overlay flag channel) reusable across any desktop shell.
pub struct CoreHostServices {
    inner: Arc<dyn HostServiceProvider>,
    typed_events: Arc<TypedEventBus>,
    wake_sink: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    pending_app_wake: AtomicBool,
    overlay_sink: Mutex<Option<OverlayFlagsSink>>,
    pending_overlay: Mutex<Option<(u64, Option<u8>)>>,
}

impl Drop for CoreHostServices {
    fn drop(&mut self) {
        if let Some(cs) = self.inner.host_completion_sink() {
            cs.set_on_ready(None);
        }
    }
}

impl CoreHostServices {
    /// Creates a new [`CoreHostServices`] backed by an empty [`HostServiceRegistry`].
    pub fn new() -> Arc<Self> {
        Self::with_provider(Arc::new(HostServiceRegistry::new()))
    }

    /// Creates a [`CoreHostServices`] wrapping a custom [`HostServiceProvider`].
    pub fn with_provider(inner: Arc<dyn HostServiceProvider>) -> Arc<Self> {
        Arc::new(Self {
            inner,
            typed_events: Arc::new(TypedEventBus::new()),
            wake_sink: Mutex::new(None),
            pending_app_wake: AtomicBool::new(false),
            overlay_sink: Mutex::new(None),
            pending_overlay: Mutex::new(None),
        })
    }

    /// Returns the shared in-process [`TypedEventBus`].
    pub fn typed_events(&self) -> &Arc<TypedEventBus> {
        &self.typed_events
    }

    /// Allocates an owner-scoped C-ABI binding for one hot-reloadable app slot generation.
    pub fn new_slot_binding(self: &Arc<Self>) -> Arc<SlotHostBinding> {
        SlotHostBinding::new(Arc::clone(self))
    }

    /// Returns direct C-ABI [`NvHostCallbacks`] pinned to this `Arc<CoreHostServices>`.
    pub fn callbacks(self: &Arc<Self>) -> NvHostCallbacks {
        NvHostCallbacks {
            host_ctx: Arc::as_ptr(self) as *mut c_void,
            invoke: Some(core_host_invoke),
            channel_publish: Some(core_host_channel_publish),
        }
    }

    /// Registers the wake callback invoked when an app requests a frame or a completion arrives.
    pub fn attach_wake_sink(&self, sink: Arc<dyn Fn() + Send + Sync>) {
        let mut fire_now = {
            let mut guard = self.wake_sink.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(Arc::clone(&sink));
            self.pending_app_wake.load(Ordering::Acquire)
        };
        if let Some(cs) = self.inner.host_completion_sink() {
            let cb = Arc::clone(&sink);
            cs.set_on_ready(Some(Arc::new(move || cb())));
            if cs.queued_count() > 0 {
                fire_now = true;
            }
        }
        if fire_now {
            sink();
        }
    }

    /// Registers the callback invoked when `METHOD_WINDOW_SET_INSPECTOR` toggles overlay flags.
    pub fn attach_overlay_sink(&self, sink: OverlayFlagsSink) {
        *self.overlay_sink.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&sink));
        let pending = self
            .pending_overlay
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some((owner_tag, bits)) = pending {
            sink(owner_tag, bits);
        }
    }

    /// Takes any buffered `(owner_tag, flags)` overlay command queued before a sink was attached.
    pub fn take_pending_overlay(&self) -> Option<(u64, Option<u8>)> {
        self.pending_overlay
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    /// Sets the coalesced app-wake latch and notifies the attached wake sink once.
    pub fn request_frame_wake(&self) {
        if !self.pending_app_wake.swap(true, Ordering::AcqRel) {
            let sink = self
                .wake_sink
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(cb) = sink {
                cb();
            }
        }
    }

    /// Atomically clears and returns whether an app wake was pending.
    pub fn take_pending_app_wake(&self) -> bool {
        self.pending_app_wake.swap(false, Ordering::AcqRel)
    }

    /// Drains broadcast host events into `builder`, returning the count drained.
    pub fn drain_broadcasts_into(&self, builder: &mut NvHostEventBatchBuilder) -> usize {
        let Some(cs) = self.inner.host_completion_sink() else {
            return 0;
        };
        if cs.queued_count() == 0 {
            return 0;
        }
        cs.drain_broadcasts_into(builder).unwrap_or(0)
    }

    /// Drains owner-scoped async completions and events for `owner_tag` into `builder`.
    pub fn drain_batch_for_owner_into(
        &self,
        owner_tag: u64,
        builder: &mut NvHostEventBatchBuilder,
    ) -> usize {
        let Some(cs) = self.inner.host_completion_sink() else {
            return 0;
        };
        if cs.queued_count() == 0 {
            return 0;
        }
        cs.drain_batch_for_owner_into(owner_tag, builder)
            .unwrap_or(0)
    }

    /// Discards pending async completions tagged for `owner_tag`, returning the count dropped.
    pub fn discard_pending_for_owner(&self, owner_tag: u64) -> usize {
        self.inner.discard_pending_for_owner(owner_tag)
    }
}

/// Per-window / per-generation lean `NV_IFACE_HOST = 5` binding tagging all `Pending` calls with
/// a unique `owner_tag` so sibling windows and reloads stay isolated.
pub struct SlotHostBinding {
    host: Arc<CoreHostServices>,
    owner_tag: u64,
}

impl SlotHostBinding {
    fn new(host: Arc<CoreHostServices>) -> Arc<Self> {
        let owner_tag = NEXT_SLOT_OWNER_TAG.fetch_add(1, Ordering::Relaxed).max(1);
        Arc::new(Self { host, owner_tag })
    }

    /// Returns the unique non-zero owner tag identifying this slot binding.
    #[inline]
    pub fn owner_tag(&self) -> u64 {
        self.owner_tag
    }

    /// Returns C-ABI [`NvHostCallbacks`] pinned to this `Arc<SlotHostBinding>`.
    pub fn callbacks(self: &Arc<Self>) -> NvHostCallbacks {
        NvHostCallbacks {
            host_ctx: Arc::as_ptr(self) as *mut c_void,
            invoke: Some(slot_host_invoke),
            channel_publish: Some(slot_host_channel_publish),
        }
    }
}

impl HostServiceProvider for SlotHostBinding {
    fn invoke_raw_with_id(
        &self,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        self.host.invoke_raw_with_id_for_owner(
            self.owner_tag,
            service_id,
            method_id,
            request_id,
            request,
        )
    }

    fn channel_publish(
        &self,
        channel_id: u32,
        retain: bool,
        payload: &[u8],
    ) -> Result<(), ServiceError> {
        self.host.channel_publish(channel_id, retain, payload)
    }

    fn poll_host_events(&self) -> Vec<HostEvent> {
        self.host.poll_host_events()
    }
}

unsafe extern "C" fn core_host_invoke(
    host_ctx: *mut c_void,
    service_id: u32,
    method_id: u32,
    request_id: u64,
    request: NvBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if host_ctx.is_null() {
        return NvHostStatus::InvalidArg.as_i32();
    }
    // SAFETY: `host_ctx` is a pinned `Arc<CoreHostServices>` pointer from `CoreHostServices::callbacks`.
    unsafe {
        dispatch_ffi_invoke::<CoreHostServices>(
            host_ctx, service_id, method_id, request_id, request, out_buf, out_cap, out_len,
        )
    }
}

unsafe extern "C" fn core_host_channel_publish(
    host_ctx: *mut c_void,
    channel_id: u32,
    flags: u32,
    payload: NvBufferSlice,
) -> i32 {
    // SAFETY: `host_ctx` is a pinned `Arc<CoreHostServices>` pointer from `CoreHostServices::callbacks`.
    unsafe { dispatch_ffi_channel_publish::<CoreHostServices>(host_ctx, channel_id, flags, payload) }
}

unsafe extern "C" fn slot_host_invoke(
    host_ctx: *mut c_void,
    service_id: u32,
    method_id: u32,
    request_id: u64,
    request: NvBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if host_ctx.is_null() {
        return NvHostStatus::InvalidArg.as_i32();
    }
    // SAFETY: `host_ctx` is a pinned `Arc<SlotHostBinding>` pointer from `SlotHostBinding::callbacks`.
    unsafe {
        dispatch_ffi_invoke::<SlotHostBinding>(
            host_ctx, service_id, method_id, request_id, request, out_buf, out_cap, out_len,
        )
    }
}

unsafe extern "C" fn slot_host_channel_publish(
    host_ctx: *mut c_void,
    channel_id: u32,
    flags: u32,
    payload: NvBufferSlice,
) -> i32 {
    // SAFETY: `host_ctx` is a pinned `Arc<SlotHostBinding>` pointer from `SlotHostBinding::callbacks`.
    unsafe { dispatch_ffi_channel_publish::<SlotHostBinding>(host_ctx, channel_id, flags, payload) }
}

impl HostServiceProvider for CoreHostServices {
    fn invoke_raw_with_id(
        &self,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        self.invoke_raw_with_id_for_owner(0, service_id, method_id, request_id, request)
    }

    fn invoke_raw_with_id_for_owner(
        &self,
        owner_tag: u64,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        if service_id == SERVICE_WINDOW {
            if method_id == METHOD_WINDOW_REQUEST_FRAME {
                self.request_frame_wake();
                return Ok(InvokeResult::Ready(Vec::new().into()));
            }
            if method_id == METHOD_WINDOW_SET_INSPECTOR {
                if request.len() > 1 {
                    return Err(ServiceError::InvalidArg(
                        "METHOD_WINDOW_SET_INSPECTOR expects 0 or 1 byte".to_owned(),
                    ));
                }
                let bits = request.first().copied();
                let sink = self
                    .overlay_sink
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                if let Some(sink) = sink {
                    sink(owner_tag, bits);
                } else {
                    *self
                        .pending_overlay
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = Some((owner_tag, bits));
                }
                return Ok(InvokeResult::Ready(Vec::new().into()));
            }
            return Err(ServiceError::Unsupported);
        }
        self.inner
            .invoke_raw_with_id_for_owner(owner_tag, service_id, method_id, request_id, request)
    }

    fn channel_publish(
        &self,
        channel_id: u32,
        retain: bool,
        payload: &[u8],
    ) -> Result<(), ServiceError> {
        self.inner.channel_publish(channel_id, retain, payload)
    }

    fn poll_host_events(&self) -> Vec<HostEvent> {
        self.inner.poll_host_events()
    }

    fn typed_event_bus(&self) -> Option<&TypedEventBus> {
        Some(&self.typed_events)
    }

    fn host_completion_sink(&self) -> Option<&CompletionSink> {
        self.inner.host_completion_sink()
    }

    fn typed_service(
        &self,
        service_id: u32,
        method_id: u32,
        type_id: TypeId,
    ) -> Option<Arc<dyn Any + Send + Sync>> {
        self.inner.typed_service(service_id, method_id, type_id)
    }

    fn take_async_response(&self, request_id: u64) -> Option<Result<Vec<u8>, ServiceError>> {
        self.inner.take_async_response(request_id)
    }

    fn cancel_pending(&self) -> usize {
        self.inner.cancel_pending()
    }

    fn discard_pending(&self) -> usize {
        self.inner.discard_pending()
    }

    fn discard_pending_for_owner(&self, owner_tag: u64) -> usize {
        self.inner.discard_pending_for_owner(owner_tag)
    }
}
