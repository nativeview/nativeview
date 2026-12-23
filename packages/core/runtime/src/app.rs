//! Adapters bridging in-process [`NvApp`] and C ABI `nv_get_interface` modules to the
//! framework-agnostic [`RuntimeApp`] contract defined in `nativeview-engine`.

use std::sync::Arc;

use nativeview_abi::{
    FrameId, HostServiceId, NvDirectHostEnv, NvGetInterfaceFn, NvHostCallbacks, NvPropsRef,
    NvSizeConstraints, NvSurfaceMeasure, NvTickHookRegistrar, SurfaceId, ValidatedEvents,
    NV_MEASURE_FLAG_IDEAL,
};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_engine::loader::StagedDylib;

use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_engine::{
    AppWake, CAbiAppError, CAbiAppInstance, HotPatchMsg, NvApp, NvAppModule, TickHookRegistrar,
    WakeBridge,
};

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

/// Owns the raw `Arc<WakeBridge>` pointer passed as `ctx` to `NvSurfaceApi::set_wake_callback`.
///
/// Declared AFTER `app: CAbiAppInstance` in [`CAbiAppAdapter`] so `CAbiAppInstance::drop`
/// synchronously clears the wake callback, destroys the app handle, and unloads the module
/// strictly BEFORE `Arc::from_raw` releases the `WakeBridge`.
struct WakeCtxGuard(Option<*const WakeBridge>);

impl Drop for WakeCtxGuard {
    fn drop(&mut self) {
        if let Some(raw) = self.0.take() {
            // SAFETY: `raw` was produced by `Arc::into_raw` in `install_wake_bridge`, and
            // `CAbiAppInstance::drop` has already run `set_wake_callback(None)` and `destroy`,
            // so no thread can dereference `raw`.
            unsafe { drop(Arc::from_raw(raw)) };
        }
    }
}

/// Adapts a foreign or statically linked C ABI `nv_get_interface` module to [`RuntimeApp`].
pub struct CAbiAppAdapter {
    // Field order is load-bearing: `app` MUST drop before `wake_ctx` so `clear_wake_callback`,
    // `surface.destroy`, and module unload complete before `Arc<WakeBridge>` is released.
    app: CAbiAppInstance,
    patch_scratch: Vec<u8>,
    wake_ctx: WakeCtxGuard,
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

fn c_abi_app_error(err: CAbiAppError) -> RuntimeError {
    match err {
        CAbiAppError::MissingSurfaceInterface => RuntimeError::Unsupported(
            "app exports no complete NV_IFACE_SURFACE (missing table or NULL slot)",
        ),
        CAbiAppError::NullHandle => {
            RuntimeError::InvalidArg("app surface create returned a NULL app handle")
        }
    }
}

impl CAbiAppAdapter {
    fn from_instance(app: CAbiAppInstance) -> Self {
        Self {
            app,
            patch_scratch: Vec::new(),
            wake_ctx: WakeCtxGuard(None),
        }
    }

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
        // SAFETY: Caller guarantees `get_iface` conforms to `nv_get_interface` and stays loaded.
        let app = unsafe { CAbiAppInstance::from_get_interface(get_iface, surface_id) }
            .map_err(c_abi_app_error)?;
        Ok(Self::from_instance(app))
    }

    /// Instantiates the app of a shared [`NvAppModule`] without staging or `dlopen`ing the
    /// library again (`[INV:multi-surface-shared-dylib]`).
    pub fn from_app_module(module: NvAppModule, surface_id: SurfaceId) -> Result<Self, RuntimeError> {
        let app = CAbiAppInstance::from_module(module, surface_id).map_err(c_abi_app_error)?;
        Ok(Self::from_instance(app))
    }

    /// Instantiates the app of a staged `cdylib` (see [`Self::from_get_interface`]); the adapter
    /// owns the library and unloads it (removing the staged copy) after destroying the app.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_staged_dylib(module: StagedDylib, surface_id: SurfaceId) -> Result<Self, RuntimeError> {
        Self::from_app_module(NvAppModule::from_staged_dylib(Arc::new(module), 1), surface_id)
    }
}

impl RuntimeApp for CAbiAppAdapter {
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

    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        self.app.drain_pointer_capture_requests(sink);
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        self.app.tick(now_ms)
    }

    fn tick_demand(&self, now_ms: u64) -> TickDemand {
        self.app.tick_demand(now_ms)
    }

    fn install_tick_hooks(&mut self, registrar: &NvTickHookRegistrar) {
        self.app.install_tick_hooks(registrar);
    }

    fn poll_async_work(&mut self) -> bool {
        self.app.poll_work()
    }

    /// Installs `wake` via `NvSurfaceApi::set_wake_callback` (clearing and draining any prior
    /// callback first).
    ///
    /// Always returns `false`: `NvSurfaceApi::set_wake_callback` is `void` and delivers any
    /// pre-install pending wake synchronously through `c_abi_wake_trampoline` -> `wake.trigger()`
    /// (which honors any active `WakeBridge::defer_guard` while the surface write lock is held).
    fn install_wake_bridge(&mut self, wake: Arc<WakeBridge>) -> bool {
        if !self.app.has_wake_callback_support() {
            return false;
        }
        if let Some(prev) = self.wake_ctx.0.take() {
            self.app.clear_wake_callback();
            // SAFETY: `prev` came from `Arc::into_raw` below and `clear_wake_callback()` blocked
            // until any in-flight `c_abi_wake_trampoline` invocation returned.
            unsafe { drop(Arc::from_raw(prev)) };
        }
        let raw = Arc::into_raw(wake);
        // SAFETY: `self.app` is live; `raw` stays alive in `self.wake_ctx` until unregistered
        // via `clear_wake_callback()` in a later install or `CAbiAppInstance::drop` (which drops
        // strictly before `self.wake_ctx`).
        let installed = unsafe {
            self.app
                .set_wake_callback(Some(c_abi_wake_trampoline), raw.cast_mut().cast())
        };
        debug_assert!(installed);
        self.wake_ctx.0 = Some(raw);
        false
    }

    fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> Result<bool, CapabilityUnsupported> {
        if !self.app.has_dev_interface() {
            return Err(CapabilityUnsupported);
        }
        // A patch over the `NV_HOT_PATCH` wire limits cannot cross the C ABI at all.
        self.patch_scratch = patch.to_bytes().map_err(|_| CapabilityUnsupported)?;
        self.app.apply_hot_patch(&self.patch_scratch)
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> Result<bool, CapabilityUnsupported> {
        self.app.set_props(props.entries())
    }

    fn drain_emitted_events(&mut self) -> Result<ValidatedEvents<'_>, CapabilityUnsupported> {
        self.app.drain_emitted_events()
    }

    fn supports_state(&self) -> bool {
        self.app.has_dev_interface()
    }

    fn snapshot_state(&mut self) -> Result<&[u8], CapabilityUnsupported> {
        self.app.snapshot_state()
    }

    fn restore_state(&mut self, state: &[u8]) -> Result<(), CapabilityUnsupported> {
        self.app.restore_state(state)
    }

    fn measure_surface(
        &mut self,
        constraints: NvSizeConstraints,
        flags: u32,
    ) -> Option<NvSurfaceMeasure> {
        let ideal = (flags & NV_MEASURE_FLAG_IDEAL) != 0;
        let effective = if ideal {
            NvSizeConstraints::loose(f32::INFINITY, f32::INFINITY)
        } else {
            constraints
        };
        let sz = self.app.measure(effective)?;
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
        let _ = self.app.bind_host(callbacks);
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        self.app.dispatch_host_events(batch)
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
        let _ = self.app.bind_direct_host(env);
    }

    fn dispatch_direct_completion(&mut self, local_req_id: u64, status: i32, payload: &[u8]) -> bool {
        self.app
            .dispatch_direct_completion(local_req_id, status, payload)
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        self.app
            .dispatch_direct_event(service_id, event_id, flags, payload)
    }
}
