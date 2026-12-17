//! Adapters bridging in-process [`NvApp`] and C ABI `nv_get_interface` modules to the
//! framework-agnostic [`RuntimeApp`] contract defined in `nativeview-engine`.

use nativeview_abi::{
    query_interface, query_interface_prefix, slab_ptr, DispatchResult, FrameId, HostServiceId,
    NvAppHandle, NvBufferSlice, NvComponentApi, NvDevApi, NvDirectHostApi, NvDirectHostEnv, NvFrameApi,
    NvGetInterfaceFn, NvHostApi, NvHostCallbacks, NvLayoutApi, NvPointerApi, NvPropsRef,
    NvSizeConstraints, NvSurfaceApi, NvSurfaceMeasure, NvTickHookRegistrar, NvTickHooksApi, SurfaceId,
    ValidatedEvents, NV_IFACE_COMPONENT, NV_IFACE_DEV, NV_IFACE_DIRECT_HOST, NV_IFACE_FRAME, NV_IFACE_HOST,
    NV_IFACE_LAYOUT, NV_IFACE_POINTER, NV_IFACE_SURFACE, NV_IFACE_TICK_HOOKS, NV_MEASURE_FLAG_IDEAL,
};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_engine::loader::StagedDylib;
use std::sync::Arc;

use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_engine::{AppWake, HotPatchMsg, NvApp, NvAppModule, TickHookRegistrar, WakeBridge};

use crate::builder::RuntimeError;

pub use nativeview_engine::{AppFrame, CapabilityUnsupported, FrameTickHook, RuntimeApp};

/// Adapts any Rust [`NvApp`] implementation to [`RuntimeApp`].
pub struct NvAppAdapter<A: NvApp> {
    // Declared FIRST so zombie wakers go silent before the app drops.
    wake: AppWake,
    app: A,
}

impl<A: NvApp> NvAppAdapter<A> {
    /// Wraps an already-constructed [`NvApp`] instance.
    pub fn new(app: A) -> Self {
        Self {
            wake: AppWake::new(),
            app,
        }
    }

    /// Creates and wraps a new `A` for `surface_id`.
    pub fn create(surface_id: SurfaceId) -> Self {
        Self::new(A::create(surface_id))
    }

    /// Borrows the wrapped [`NvApp`] instance.
    #[inline]
    pub fn inner(&self) -> &A {
        &self.app
    }

    /// Mutably borrows the wrapped [`NvApp`] instance.
    #[inline]
    pub fn inner_mut(&mut self) -> &mut A {
        &mut self.app
    }
}

impl<A: NvApp> RuntimeApp for NvAppAdapter<A> {
    fn render_frame(&mut self, frame_id: FrameId) -> AppFrame<'_> {
        let bytes = self.app.render(frame_id);
        if bytes.is_empty() {
            AppFrame::Clean
        } else {
            AppFrame::Wire(bytes)
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.app.dispatch_events(events)
    }

    fn take_close_request(&mut self) -> bool {
        self.app.take_close_request()
    }

    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        self.app.take_key_outcome()
    }

    fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(PointerCaptureRequest),
    ) {
        self.app.drain_pointer_capture_requests(sink);
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        self.app.tick(now_ms)
    }

    fn tick_demand(&self, now_ms: u64) -> TickDemand {
        self.app.tick_demand(now_ms)
    }

    fn install_tick_hooks(&mut self, registrar: &NvTickHookRegistrar) {
        // SAFETY: The runtime passes its registrar for this synchronous call only.
        let mut hooks = unsafe { TickHookRegistrar::from_raw(registrar) };
        self.app.install_tick_hooks(&mut hooks);
    }

    fn poll_async_work(&mut self) -> bool {
        self.app.poll_work(self.wake.waker())
    }

    fn notify_memory_pressure(&mut self, level: nativeview_abi::MemoryPressureLevel) {
        self.app.notify_memory_pressure(level);
    }

    /// Installs `wake` via `NvSurfaceApi::set_wake_callback` (clearing and draining any prior
    /// callback first).
    ///
    /// Always returns `false`: `NvSurfaceApi::set_wake_callback` is `void` and delivers any
    /// pre-install pending wake synchronously through `c_abi_wake_trampoline` -> `wake.trigger()`
    /// (which honors any active `WakeBridge::defer_guard` while the surface write lock is held).
    fn install_wake_bridge(&mut self, wake: Arc<WakeBridge>) -> bool {
        self.wake.install(wake)
    }

    fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> Result<bool, CapabilityUnsupported> {
        Ok(self.app.apply_hot_patch(patch))
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> Result<bool, CapabilityUnsupported> {
        Ok(self.app.set_props(props))
    }

    fn drain_emitted_events(&mut self) -> Result<ValidatedEvents<'_>, CapabilityUnsupported> {
        Ok(self.app.drain_emitted_events())
    }

    fn supports_state(&self) -> bool {
        true
    }

    fn snapshot_state(&mut self) -> Result<&[u8], CapabilityUnsupported> {
        Ok(self.app.snapshot_state())
    }

    fn restore_state(&mut self, state: &[u8]) -> Result<(), CapabilityUnsupported> {
        self.app.restore_state(state);
        Ok(())
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        self.app.bind_host(callbacks);
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        self.app.dispatch_host_events(batch)
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
        self.app.bind_direct_host(env);
    }

    fn dispatch_direct_completion(&mut self, local_req_id: u64, status: i32, payload: &[u8]) -> bool {
        self.app.dispatch_direct_completion(local_req_id, status, payload)
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        self.app.dispatch_direct_event(service_id, event_id, flags, payload)
    }
}

/// Adapts a foreign or statically linked C ABI `nv_get_interface` module to [`RuntimeApp`].
pub struct CAbiAppAdapter {
    handle: NvAppHandle,
    surface_api: NvSurfaceApi,
    layout_api: Option<NvLayoutApi>,
    component_api: Option<NvComponentApi>,
    dev_api: Option<NvDevApi>,
    host_api: Option<NvHostApi>,
    direct_host_api: Option<NvDirectHostApi>,
    pointer_api: Option<NvPointerApi>,
    frame_api: Option<NvFrameApi>,
    tick_hooks_api: Option<NvTickHooksApi>,
    patch_scratch: Vec<u8>,
    /// `NV_DISPATCH_RESULT_CLOSE_REQUEST` of the last `dispatch_events`, until taken.
    close_request: bool,
    /// [`nativeview_abi::DispatchResult::key_outcome`] of the last `dispatch_events`
    /// (`NV_DISPATCH_RESULT_UNCONSUMED_KEY` / `NV_DISPATCH_RESULT_KEY_DEFAULT_PREVENTED`), until taken.
    key_outcome: nativeview_abi::KeyOutcome,
    /// Raw `Arc<WakeBridge>` pointer passed as `ctx` to `surface_api.set_wake_callback`, cleared
    /// synchronously via `set_wake_callback(handle, None, NULL)` before `destroy` / `Arc::from_raw`.
    wake_ctx: Option<*const WakeBridge>,
    /// Shared module handle (`Arc<StagedDylib>` or static `NvGetInterfaceFn`) backing every
    /// pointer above; declared last so it unloads only after `Drop` destroyed the app handle.
    module: Option<NvAppModule>,
}

/// Trampoline passed to `NvSurfaceApi::set_wake_callback`: forwards any-thread C ABI wakes into
/// the runtime's coalesced [`WakeBridge`] with 0 allocations.
unsafe extern "C" fn c_abi_wake_trampoline(ctx: *mut std::ffi::c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is an `Arc<WakeBridge>` kept alive by `CAbiAppAdapter::wake_ctx` until
    // `set_wake_callback(handle, None, NULL)` returns (blocking until all in-flight calls finish).
    let bridge = unsafe { &*(ctx as *const WakeBridge) };
    bridge.trigger();
}

impl CAbiAppAdapter {
    /// Instantiates an app handle by querying `NV_IFACE_SURFACE` (required) plus the optional
    /// interface tables (`NV_IFACE_COMPONENT`, `NV_IFACE_DEV`, `NV_IFACE_TICK_HOOKS`, ...) from
    /// `get_iface`.
    ///
    /// Fails with [`RuntimeError::Unsupported`] when the surface table is missing or partial, and
    /// [`RuntimeError::InvalidArg`] when `create` returns a NULL app handle.
    ///
    /// # Safety
    /// `get_iface` must conform to the NV modular C ABI (`nv_get_interface`) and the backing
    /// binary/module must remain loaded for the entire lifetime of the returned adapter.
    pub unsafe fn from_get_interface(
        get_iface: NvGetInterfaceFn,
        surface_id: SurfaceId,
    ) -> Result<Self, RuntimeError> {
        // SAFETY: Caller guarantees `get_iface` follows the NV modular C ABI. The first 4 slots
        // (`create`, `destroy`, `render`, `dispatch_events`) are required; trailing `poll_work`
        // and `set_wake_callback` slots are optional (`Option<unsafe extern "C" fn(...)>`).
        let surface_api = unsafe {
            query_interface_prefix::<NvSurfaceApi>(
                get_iface,
                NV_IFACE_SURFACE,
                NvSurfaceApi::REQUIRED_SLOTS,
            )
        }
        .ok_or(RuntimeError::Unsupported(
            "app exports no complete NV_IFACE_SURFACE (missing table or NULL slot)",
        ))?;
        // SAFETY: As above.
        let layout_api = unsafe { query_interface::<NvLayoutApi>(get_iface, NV_IFACE_LAYOUT) };
        // SAFETY: As above.
        let component_api =
            unsafe { query_interface::<NvComponentApi>(get_iface, NV_IFACE_COMPONENT) };
        // SAFETY: As above.
        let dev_api = unsafe { query_interface::<NvDevApi>(get_iface, NV_IFACE_DEV) };
        // SAFETY: As above.
        let host_api = unsafe { query_interface::<NvHostApi>(get_iface, NV_IFACE_HOST) };
        // SAFETY: As above.
        let direct_host_api =
            unsafe { query_interface::<NvDirectHostApi>(get_iface, NV_IFACE_DIRECT_HOST) };
        // SAFETY: As above.
        let pointer_api = unsafe { query_interface::<NvPointerApi>(get_iface, NV_IFACE_POINTER) };
        // SAFETY: As above.
        let frame_api = unsafe { query_interface::<NvFrameApi>(get_iface, NV_IFACE_FRAME) };
        // SAFETY: As above.
        let tick_hooks_api = unsafe { query_interface::<NvTickHooksApi>(get_iface, NV_IFACE_TICK_HOOKS) };

        // SAFETY: `surface_api.create` returns a freshly allocated opaque app handle or null.
        let handle = unsafe { (surface_api.create)(surface_id) };
        if handle.is_null() {
            return Err(RuntimeError::InvalidArg("app surface create returned a NULL app handle"));
        }
        Ok(Self {
            handle,
            surface_api,
            layout_api,
            component_api,
            dev_api,
            host_api,
            direct_host_api,
            pointer_api,
            frame_api,
            tick_hooks_api,
            patch_scratch: Vec::new(),
            close_request: false,
            key_outcome: nativeview_abi::KeyOutcome::Consumed,
            wake_ctx: None,
            module: None,
        })
    }

    /// Instantiates the app of a shared [`NvAppModule`] without staging or `dlopen`ing the
    /// library again (`[INV:multi-surface-shared-dylib]`).
    pub fn from_app_module(module: NvAppModule, surface_id: SurfaceId) -> Result<Self, RuntimeError> {
        // SAFETY: `NvAppModule` resolved `nv_get_interface` per the NV modular C ABI, and the
        // adapter keeps `module` alive for its whole lifetime.
        let mut adapter = unsafe { Self::from_get_interface(module.get_interface(), surface_id) }?;
        adapter.module = Some(module);
        Ok(adapter)
    }

    /// Instantiates the app of a staged `cdylib` (see [`Self::from_get_interface`]); the adapter
    /// owns the library and unloads it (removing the staged copy) after destroying the app.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_staged_dylib(module: StagedDylib, surface_id: SurfaceId) -> Result<Self, RuntimeError> {
        Self::from_app_module(NvAppModule::from_staged_dylib(Arc::new(module), 1), surface_id)
    }
}

impl Drop for CAbiAppAdapter {
    fn drop(&mut self) {
        let wake_ctx = self.wake_ctx.take();
        if !self.handle.is_null() {
            if wake_ctx.is_some()
                && let Some(set_cb) = self.surface_api.set_wake_callback
            {
                // SAFETY: `self.handle` is live; passing NULL unregisters the callback and blocks
                // until any in-flight `c_abi_wake_trampoline` invocation returns.
                unsafe { set_cb(self.handle, None, std::ptr::null_mut()) };
            }
            // SAFETY: `self.handle` was allocated by `surface_api.create` and is destroyed once.
            unsafe { (self.surface_api.destroy)(self.handle) };
            self.handle = std::ptr::null_mut();
        }
        if let Some(raw) = wake_ctx {
            // SAFETY: `raw` was produced by `Arc::into_raw` in `install_wake_bridge`, and both
            // `set_wake_callback(None)` and `destroy` have completed so no thread can deref `raw`.
            unsafe { drop(Arc::from_raw(raw)) };
        }
    }
}

impl RuntimeApp for CAbiAppAdapter {
    fn render_frame(&mut self, frame_id: FrameId) -> AppFrame<'_> {
        // SAFETY: `self.handle` is live; returned slice is valid until the next call on `self.handle`.
        let slice = unsafe { (self.surface_api.render)(self.handle, frame_id) };
        // SAFETY: `slice` is guaranteed readable for `slice.len` bytes until the next mutable call.
        let bytes = unsafe { slice.as_slice() };
        if bytes.is_empty() {
            AppFrame::Clean
        } else {
            AppFrame::Wire(bytes)
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        // SAFETY: `self.handle` is live and the raw batch borrows `events` for the synchronous call.
        let raw = unsafe { (self.surface_api.dispatch_events)(self.handle, events.as_raw_batch()) };
        let result = DispatchResult::from_bits_truncate(raw);
        self.close_request = result.is_close_request();
        self.key_outcome = result.key_outcome();
        result.is_dirty()
    }

    fn take_close_request(&mut self) -> bool {
        std::mem::take(&mut self.close_request)
    }

    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        std::mem::take(&mut self.key_outcome)
    }

    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        if let Some(api) = self.pointer_api {
            // SAFETY: `self.handle` is live and `api` was resolved from the same module.
            unsafe { nativeview_engine::app::pointer::drain_capture_requests(api, self.handle, sink) };
        }
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        // SAFETY: `self.handle` is live and `api` was resolved from the same module.
        self.frame_api.is_some_and(|api| unsafe { nativeview_engine::app::frame::run_tick(api, self.handle, now_ms) })
    }

    fn tick_demand(&self, now_ms: u64) -> TickDemand {
        self.frame_api.map_or(TickDemand::Idle, |api| {
            // SAFETY: `self.handle` is live and `api` was resolved from the same module.
            unsafe { nativeview_engine::app::frame::read_tick_demand(api, self.handle, now_ms) }
        })
    }

    fn install_tick_hooks(&mut self, registrar: &NvTickHookRegistrar) {
        if let Some(api) = self.tick_hooks_api {
            // SAFETY: `self.handle` is live, `api` was resolved from the same module, and
            // `registrar` is valid for this synchronous call.
            unsafe { (api.install)(self.handle, registrar) };
        }
    }

    fn poll_async_work(&mut self) -> bool {
        match self.surface_api.poll_work {
            Some(poll) => {
                // SAFETY: `self.handle` is live for this exclusive `&mut self` call.
                unsafe { poll(self.handle) != 0 }
            }
            None => false,
        }
    }

    /// Installs `wake` via `NvSurfaceApi::set_wake_callback` (clearing and draining any prior
    /// callback first).
    ///
    /// Always returns `false`: `NvSurfaceApi::set_wake_callback` is `void` and delivers any
    /// pre-install pending wake synchronously through `c_abi_wake_trampoline` -> `wake.trigger()`
    /// (which honors any active `WakeBridge::defer_guard` while the surface write lock is held).
    fn install_wake_bridge(&mut self, wake: Arc<WakeBridge>) -> bool {
        let Some(set_cb) = self.surface_api.set_wake_callback else {
            return false;
        };
        if let Some(prev) = self.wake_ctx.take() {
            // SAFETY: Unregisters the prior wake callback and waits for in-flight calls to finish.
            unsafe { set_cb(self.handle, None, std::ptr::null_mut()) };
            // SAFETY: `prev` came from `Arc::into_raw` below and is no longer referenced.
            unsafe { drop(Arc::from_raw(prev)) };
        }
        let raw = Arc::into_raw(wake);
        // SAFETY: `self.handle` is live; `raw` stays alive in `self.wake_ctx` until unregistered
        // via `set_wake_callback(None)` in a later install or `Drop`.
        unsafe { set_cb(self.handle, Some(c_abi_wake_trampoline), raw.cast_mut().cast()) };
        self.wake_ctx = Some(raw);
        false
    }

    fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> Result<bool, CapabilityUnsupported> {
        let dev = self.dev_api.ok_or(CapabilityUnsupported)?;
        // A patch over the `NV_HOT_PATCH` wire limits cannot cross the C ABI at all.
        self.patch_scratch = patch.to_bytes().map_err(|_| CapabilityUnsupported)?;
        let slice = NvBufferSlice::from_slice(&self.patch_scratch);
        // SAFETY: `self.handle` is live and `slice` points into `self.patch_scratch`.
        Ok(unsafe { (dev.apply_hot_patch)(self.handle, slice) != 0 })
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> Result<bool, CapabilityUnsupported> {
        let component = self.component_api.ok_or(CapabilityUnsupported)?;
        let entries = props.entries();
        let count = u32::try_from(entries.len()).map_err(|_| CapabilityUnsupported)?;
        let ptr = if entries.is_empty() {
            core::ptr::null()
        } else {
            entries.as_ptr()
        };
        // SAFETY: `self.handle` is live and `entries` stays borrowed for the synchronous call.
        Ok(unsafe { (component.set_props)(self.handle, ptr, count) != 0 })
    }

    fn drain_emitted_events(&mut self) -> Result<ValidatedEvents<'_>, CapabilityUnsupported> {
        let component = self.component_api.ok_or(CapabilityUnsupported)?;
        // SAFETY: `self.handle` is live; the batch stays valid until the next call on it, which
        // the `&mut self` borrow of the returned view rules out.
        let batch = unsafe { (component.drain_emitted_events)(self.handle) };
        // SAFETY: The module's batch points to `event_count` events and `bytes_len` bytes; a
        // malformed batch (bad span, UTF-8 or pointers) validates to an empty view.
        Ok(unsafe { ValidatedEvents::from_raw(batch) })
    }

    fn supports_state(&self) -> bool {
        self.dev_api.is_some()
    }

    fn snapshot_state(&mut self) -> Result<&[u8], CapabilityUnsupported> {
        let dev = self.dev_api.ok_or(CapabilityUnsupported)?;
        // SAFETY: `self.handle` is live; the slice stays valid until the next call on it.
        let slice = unsafe { (dev.snapshot_state)(self.handle) };
        // SAFETY: A structurally valid slice is readable for `len` bytes.
        Ok(unsafe { slice.try_as_slice() }.unwrap_or(&[]))
    }

    fn restore_state(&mut self, state: &[u8]) -> Result<(), CapabilityUnsupported> {
        let dev = self.dev_api.ok_or(CapabilityUnsupported)?;
        // SAFETY: `self.handle` is live and `state` stays borrowed for the synchronous call.
        unsafe { (dev.restore_state)(self.handle, NvBufferSlice::from_slice(state)) };
        Ok(())
    }

    fn measure_surface(
        &mut self,
        constraints: NvSizeConstraints,
        flags: u32,
    ) -> Option<NvSurfaceMeasure> {
        let layout = self.layout_api?;
        let ideal = (flags & NV_MEASURE_FLAG_IDEAL) != 0;
        let effective = if ideal {
            NvSizeConstraints::loose(f32::INFINITY, f32::INFINITY)
        } else {
            constraints
        };
        // SAFETY: `self.handle` is live; `layout.measure` is a synchronous scalar call.
        let sz = unsafe { (layout.measure)(self.handle, effective) };
        let clamp = |v: f32, min_v: f32, max_v: f32| {
            let finite = if v.is_finite() && v >= 0.0 { v } else { 0.0 };
            if ideal {
                finite
            } else {
                let capped = if max_v.is_finite() { finite.min(max_v) } else { finite };
                capped.max(min_v)
            }
        };
        Some(NvSurfaceMeasure {
            width: clamp(sz.width, constraints.min_w, constraints.max_w),
            height: clamp(sz.height, constraints.min_h, constraints.max_h),
            first_baseline: f32::NAN,
            last_baseline: f32::NAN,
        })
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        let Some(host) = self.host_api else {
            return;
        };
        match callbacks {
            Some(cb) => {
                // SAFETY: `self.handle` is live and `cb` is copied by value inside `bind_host`.
                unsafe { (host.bind_host)(self.handle, &raw const cb) };
            }
            None => {
                // SAFETY: `self.handle` is live; NULL unbinds host callbacks.
                unsafe { (host.bind_host)(self.handle, std::ptr::null()) };
            }
        }
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        let Some(host) = self.host_api else {
            return false;
        };
        if batch.is_empty() {
            return false;
        }
        // SAFETY: `self.handle` is live and `batch` stays borrowed for the synchronous call.
        unsafe { (host.dispatch_host_events)(self.handle, NvBufferSlice::from_slice(batch)) != 0 }
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
        let Some(direct) = self.direct_host_api else {
            return;
        };
        match env {
            Some(e) => {
                // SAFETY: `self.handle` is live and `e` is copied by value inside `bind_direct_host`.
                unsafe { (direct.bind_direct_host)(self.handle, &raw const e) };
            }
            None => {
                // SAFETY: `self.handle` is live; NULL unbinds the direct host environment.
                unsafe { (direct.bind_direct_host)(self.handle, std::ptr::null()) };
            }
        }
    }

    fn dispatch_direct_completion(&mut self, local_req_id: u64, status: i32, payload: &[u8]) -> bool {
        let Some(direct) = self.direct_host_api else {
            return false;
        };
        // SAFETY: `self.handle` is live and `payload` stays borrowed for the synchronous call.
        unsafe {
            (direct.dispatch_direct_completion)(
                self.handle,
                local_req_id,
                status,
                slab_ptr(payload),
                payload.len(),
            ) != 0
        }
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        let Some(direct) = self.direct_host_api else {
            return false;
        };
        // SAFETY: `self.handle` is live and `payload` stays borrowed for the synchronous call.
        unsafe {
            (direct.dispatch_direct_event)(
                self.handle,
                service_id,
                event_id,
                flags,
                slab_ptr(payload),
                payload.len(),
            ) != 0
        }
    }
}
