//! Unified C-ABI `nv_get_interface` vtable resolution and surface instance wrapper.
//!
//! Single-sources all 10 modular NV C-ABI vtables (`NV_IFACE_SURFACE`, `LAYOUT`, `COMPONENT`,
//! `DEV`, `HOST`, `DIRECT_HOST`, `POINTER`, `FRAME`, `TICK_HOOKS`, `INSPECT`) and their zero-copy
//! FFI calls + safe teardown ordering for both `loader::HotAppInstance` and `nv_runtime`'s
//! `CAbiAppAdapter`. Works on every target including `wasm32` (no `dynamic-loader` required).

use core::ffi::c_void;
use core::fmt;

use nativeview_abi::{
    query_interface, query_interface_prefix, slab_ptr, with_bytes_sink_once, DispatchResult,
    FrameId, HostServiceId, KeyOutcome, NvAppHandle, NvBufferSlice, NvComponentApi, NvDevApi,
    NvDirectHostApi, NvDirectHostEnv, NvFrameApi, NvGestureDisposition, NvGetInterfaceFn,
    NvHostApi, NvHostCallbacks, NvInspectApi, NvIntrinsicSize, NvLayoutApi, NvMapEntry,
    NvPointerApi, NvSizeConstraints, NvSurfaceApi, NvSurfaceWakeFn, NvTickHookRegistrar,
    NvTickHooksApi, SurfaceId, ValidatedEvents, NV_IFACE_COMPONENT, NV_IFACE_DEV,
    NV_IFACE_DIRECT_HOST, NV_IFACE_FRAME, NV_IFACE_HOST, NV_IFACE_INSPECT, NV_IFACE_LAYOUT,
    NV_IFACE_POINTER, NV_IFACE_SURFACE, NV_IFACE_TICK_HOOKS,
};

use crate::app::c_abi::hook::SharedTickHooks;
use crate::app::module::NvAppModule;
use crate::ext::frame::{TickDemand, TickHookId};
use crate::runtime_app::CapabilityUnsupported;
use crate::tracker::PointerCaptureRequest;

pub mod hook;
#[cfg(test)]
mod tests;

/// Error returned when resolving or instantiating a [`CAbiAppInstance`] from `nv_get_interface`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CAbiAppError {
    /// Module's `nv_get_interface` did not provide a complete `NV_IFACE_SURFACE` vtable.
    MissingSurfaceInterface,
    /// Module's `NvSurfaceApi::create` returned a NULL app handle.
    NullHandle,
}

impl CAbiAppError {
    /// Static human-readable diagnostic message for this error.
    #[inline]
    pub const fn message(self) -> &'static str {
        match self {
            Self::MissingSurfaceInterface => {
                "app exports no complete NV_IFACE_SURFACE (missing table or NULL slot)"
            }
            Self::NullHandle => "app surface create returned a NULL app handle",
        }
    }
}

impl fmt::Display for CAbiAppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for CAbiAppError {}

/// All modular C-ABI vtables resolved once from a module's `nv_get_interface` entry point.
#[derive(Clone, Copy)]
pub struct CAbiAppTables {
    /// Required `NV_IFACE_SURFACE` vtable.
    pub surface: NvSurfaceApi,
    /// Optional `NV_IFACE_LAYOUT` vtable.
    pub layout: Option<NvLayoutApi>,
    /// Optional `NV_IFACE_COMPONENT` vtable.
    pub component: Option<NvComponentApi>,
    /// Optional `NV_IFACE_DEV` vtable.
    pub dev: Option<NvDevApi>,
    /// Optional `NV_IFACE_HOST` vtable.
    pub host: Option<NvHostApi>,
    /// Optional `NV_IFACE_DIRECT_HOST` vtable.
    pub direct_host: Option<NvDirectHostApi>,
    /// Optional `NV_IFACE_POINTER` vtable.
    pub pointer: Option<NvPointerApi>,
    /// Optional `NV_IFACE_FRAME` vtable.
    pub frame: Option<NvFrameApi>,
    /// Optional `NV_IFACE_TICK_HOOKS` vtable.
    pub tick_hooks: Option<NvTickHooksApi>,
    /// Optional `NV_IFACE_INSPECT` vtable.
    pub inspect: Option<NvInspectApi>,
}

impl CAbiAppTables {
    /// Queries `NV_IFACE_SURFACE` (required) plus all 9 optional NV C-ABI interface tables from
    /// `get_iface`. Returns `None` when `NV_IFACE_SURFACE` is missing, misaligned, or partial.
    ///
    /// # Safety
    /// `get_iface` must conform to the NV modular C ABI (`nv_get_interface`), and its backing
    /// binary/module must remain loaded for as long as any returned function pointer is called.
    pub unsafe fn query(get_iface: NvGetInterfaceFn) -> Option<Self> {
        // SAFETY: Caller guarantees `get_iface` conforms to `nv_get_interface`; `query_interface*`
        // rejects null, misaligned, or partially NULL required function-pointer slots before copying.
        unsafe {
            let surface = query_interface_prefix::<NvSurfaceApi>(
                get_iface,
                NV_IFACE_SURFACE,
                NvSurfaceApi::REQUIRED_SLOTS,
            )?;
            Some(Self {
                surface,
                layout: query_interface::<NvLayoutApi>(get_iface, NV_IFACE_LAYOUT),
                component: query_interface::<NvComponentApi>(get_iface, NV_IFACE_COMPONENT),
                dev: query_interface::<NvDevApi>(get_iface, NV_IFACE_DEV),
                host: query_interface::<NvHostApi>(get_iface, NV_IFACE_HOST),
                direct_host: query_interface::<NvDirectHostApi>(get_iface, NV_IFACE_DIRECT_HOST),
                pointer: query_interface::<NvPointerApi>(get_iface, NV_IFACE_POINTER),
                frame: query_interface::<NvFrameApi>(get_iface, NV_IFACE_FRAME),
                tick_hooks: query_interface::<NvTickHooksApi>(get_iface, NV_IFACE_TICK_HOOKS),
                inspect: query_interface::<NvInspectApi>(get_iface, NV_IFACE_INSPECT),
            })
        }
    }
}

/// Live C-ABI surface instance owning a resolved [`CAbiAppTables`] set, opaque [`NvAppHandle`],
/// latched dispatch outcomes, host-binding state, and optional shared [`NvAppModule`] backing.
///
/// Works on all targets including `wasm32` (no `dynamic-loader` feature required). On drop,
/// clears any installed wake callback, unbinds any active direct/lean host, invokes
/// `surface.destroy`, and finally releases `module` so dynamic libraries never unload before
/// `destroy` completes.
pub struct CAbiAppInstance {
    tables: CAbiAppTables,
    handle: NvAppHandle,
    surface_id: SurfaceId,
    bound_host: Option<NvHostCallbacks>,
    bound_direct_host: Option<NvDirectHostEnv>,
    /// `NV_DISPATCH_RESULT_CLOSE_REQUEST` of the last `dispatch_events`, until taken.
    close_request: bool,
    /// [`DispatchResult::key_outcome`] of the last `dispatch_events`, until taken.
    key_outcome: KeyOutcome,
    /// Tracks whether a non-null wake callback is currently installed via `set_wake_callback`.
    has_wake_callback: bool,
    /// Shared module handle (`Arc<StagedDylib>` or static `NvGetInterfaceFn`) backing every
    /// pointer above; declared LAST and explicitly dropped after `surface.destroy`.
    module: Option<NvAppModule>,
}

impl CAbiAppInstance {
    /// Queries all C-ABI vtables from `get_iface` and instantiates an app handle for `surface_id`.
    ///
    /// # Safety
    /// `get_iface` must conform to the NV modular C ABI (`nv_get_interface`), and the backing
    /// binary/module must remain loaded for the entire lifetime of the returned instance.
    pub unsafe fn from_get_interface(
        get_iface: NvGetInterfaceFn,
        surface_id: SurfaceId,
    ) -> Result<Self, CAbiAppError> {
        // SAFETY: Caller guarantees `get_iface` conforms to `nv_get_interface` and stays loaded.
        let tables = unsafe { CAbiAppTables::query(get_iface) }
            .ok_or(CAbiAppError::MissingSurfaceInterface)?;
        // SAFETY: `tables.surface.create` allocates a fresh opaque app handle or returns NULL.
        let handle = unsafe { (tables.surface.create)(surface_id) };
        if handle.is_null() {
            return Err(CAbiAppError::NullHandle);
        }
        Ok(Self {
            tables,
            handle,
            surface_id,
            bound_host: None,
            bound_direct_host: None,
            close_request: false,
            key_outcome: KeyOutcome::Consumed,
            has_wake_callback: false,
            module: None,
        })
    }

    /// Instantiates a surface handle backed by a shared [`NvAppModule`] without re-staging or
    /// re-`dlopen`ing the library (`[INV:multi-surface-shared-dylib]`).
    pub fn from_module(module: NvAppModule, surface_id: SurfaceId) -> Result<Self, CAbiAppError> {
        Self::from_module_with_state(module, surface_id, None)
    }

    /// Instantiates a surface handle backed by a shared [`NvAppModule`] and, if `prior_state` is
    /// `Some` and non-empty (and the module exports `NV_IFACE_DEV`), immediately restores it.
    pub fn from_module_with_state(
        module: NvAppModule,
        surface_id: SurfaceId,
        prior_state: Option<&[u8]>,
    ) -> Result<Self, CAbiAppError> {
        // SAFETY: `NvAppModule` resolved `nv_get_interface` per the NV modular C ABI, and `module`
        // stays alive on the stack during creation and is moved into `inst` before returning.
        let mut inst = unsafe { Self::from_get_interface(module.get_interface(), surface_id) }?;
        inst.module = Some(module);
        if let Some(state) = prior_state
            && !state.is_empty()
        {
            let _ = inst.restore_state(state);
        }
        Ok(inst)
    }

    /// Borrows the resolved [`CAbiAppTables`].
    #[inline]
    pub fn tables(&self) -> &CAbiAppTables {
        &self.tables
    }

    /// Borrows the shared [`NvAppModule`] backing this instance, if constructed from one.
    #[inline]
    pub fn module(&self) -> Option<&NvAppModule> {
        self.module.as_ref()
    }

    /// Returns the surface identifier bound to this instance.
    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    /// Returns the currently bound `NV_IFACE_HOST` callbacks, if any.
    #[inline]
    pub fn bound_host(&self) -> Option<NvHostCallbacks> {
        self.bound_host
    }

    /// Returns the currently bound `NV_IFACE_DIRECT_HOST` environment, if any.
    #[inline]
    pub fn bound_direct_host(&self) -> Option<NvDirectHostEnv> {
        self.bound_direct_host
    }

    /// Returns `true` when the module exports `NvSurfaceApi::set_wake_callback`.
    #[inline]
    pub fn has_wake_callback_support(&self) -> bool {
        self.tables.surface.set_wake_callback.is_some()
    }

    /// Returns `true` when the module exports `NV_IFACE_DEV`.
    #[inline]
    pub fn has_dev_interface(&self) -> bool {
        self.tables.dev.is_some()
    }

    /// Returns `true` when the module exports `NV_IFACE_HOST`.
    #[inline]
    pub fn has_host_interface(&self) -> bool {
        self.tables.host.is_some()
    }

    /// Returns `true` when the module exports `NV_IFACE_DIRECT_HOST`.
    #[inline]
    pub fn has_direct_host_interface(&self) -> bool {
        self.tables.direct_host.is_some()
    }

    /// Returns `true` when the module exports `NV_IFACE_TICK_HOOKS`.
    #[inline]
    pub fn has_tick_hooks_interface(&self) -> bool {
        self.tables.tick_hooks.is_some()
    }

    /// Renders a frame and borrows the binary `NV02` wire frame slice directly from the module's
    /// internal frame buffer (zero heap allocation / zero copy).
    ///
    /// The borrowed slice remains valid until the next `&mut self` call on this instance.
    #[inline]
    pub fn render(&mut self, frame_id: FrameId) -> &[u8] {
        // SAFETY: `self.handle` is live; returned slice stays valid until the next `&mut self` call.
        unsafe { (self.tables.surface.render)(self.handle, frame_id).as_slice() }
    }

    /// Forwards a validated zero-copy event batch directly across FFI; returns
    /// `NV_DISPATCH_RESULT_DIRTY` and latches `close_request` and `key_outcome`.
    #[inline]
    pub fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        // SAFETY: `self.handle` is live and `events` stays valid for this synchronous FFI call.
        let raw = unsafe { (self.tables.surface.dispatch_events)(self.handle, events.as_raw_batch()) };
        let result = DispatchResult::from_bits_truncate(raw);
        self.close_request = result.is_close_request();
        self.key_outcome = result.key_outcome();
        result.is_dirty()
    }

    /// Takes the close request latched by the last [`Self::dispatch_events`].
    #[inline]
    pub fn take_close_request(&mut self) -> bool {
        core::mem::take(&mut self.close_request)
    }

    /// Takes the [`KeyOutcome`] latched by the last [`Self::dispatch_events`].
    #[inline]
    pub fn take_key_outcome(&mut self) -> KeyOutcome {
        core::mem::take(&mut self.key_outcome)
    }

    /// Polls pending async work via optional `NvSurfaceApi::poll_work`. Returns `true` when work
    /// became ready and a render must follow (`false` when the module omits `poll_work`).
    #[inline]
    pub fn poll_work(&mut self) -> bool {
        match self.tables.surface.poll_work {
            // SAFETY: `self.handle` is live for this exclusive `&mut self` call.
            Some(poll) => unsafe { poll(self.handle) != 0 },
            None => false,
        }
    }

    /// Installs or clears the optional host wake callback via `NvSurfaceApi::set_wake_callback`.
    /// Returns `true` when the module provides `set_wake_callback`.
    ///
    /// # Safety
    /// When `cb` is `Some`, `ctx` must remain valid for any-thread invocations until cleared via
    /// [`Self::clear_wake_callback`] / `set_wake_callback(None, null_mut())` or until `self` drops.
    pub unsafe fn set_wake_callback(
        &mut self,
        cb: Option<NvSurfaceWakeFn>,
        ctx: *mut c_void,
    ) -> bool {
        let Some(set_cb) = self.tables.surface.set_wake_callback else {
            return false;
        };
        // SAFETY: `self.handle` is live; caller guarantees `ctx` lifetime per doc contract.
        unsafe { set_cb(self.handle, cb, ctx) };
        self.has_wake_callback = cb.is_some();
        true
    }

    /// Synchronously clears any installed wake callback via `set_wake_callback(None, NULL)`,
    /// draining any in-flight callback invocation before returning.
    pub fn clear_wake_callback(&mut self) {
        if self.has_wake_callback
            && !self.handle.is_null()
            && let Some(set_cb) = self.tables.surface.set_wake_callback
        {
            // SAFETY: `self.handle` is live; passing NULL unregisters the callback and blocks
            // until any in-flight callback invocation returns.
            unsafe { set_cb(self.handle, None, core::ptr::null_mut()) };
            self.has_wake_callback = false;
        }
    }

    /// Runs frame-clock work due at `now_ms` (`NvFrameApi::tick`); `true` when a render must
    /// follow (`false` when the module omits `NV_IFACE_FRAME`).
    #[inline]
    pub fn tick(&mut self, now_ms: u64) -> bool {
        // SAFETY: `self.handle` is live and `api` was resolved from the same module.
        self.tables
            .frame
            .is_some_and(|api| unsafe { crate::app::frame::run_tick(api, self.handle, now_ms) })
    }

    /// Returns the frame the app needs next at `now_ms` (`NvFrameApi::demand`; `Idle` without it).
    #[inline]
    pub fn tick_demand(&self, now_ms: u64) -> TickDemand {
        // SAFETY: `self.handle` is live and `api` was resolved from the same module.
        self.tables.frame.map_or(TickDemand::Idle, |api| unsafe {
            crate::app::frame::read_tick_demand(api, self.handle, now_ms)
        })
    }

    /// Drains pointer-capture requests of the last [`Self::dispatch_events`] (`NV_IFACE_POINTER`).
    #[inline]
    pub fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        if let Some(api) = self.tables.pointer {
            // SAFETY: `self.handle` is live and `api` was resolved from the same module.
            unsafe { crate::app::pointer::drain_capture_requests(api, self.handle, sink) };
        }
    }

    /// Registers this module's `NV_IFACE_TICK_HOOKS` via `registrar`, if exported.
    pub fn install_tick_hooks(&mut self, registrar: &NvTickHookRegistrar) {
        if let Some(api) = self.tables.tick_hooks {
            // SAFETY: `self.handle` is live, `api` was resolved from the same module, and
            // `registrar` is valid for this synchronous call.
            unsafe { (api.install)(self.handle, registrar) };
        }
    }

    /// Installs this module's `NV_IFACE_TICK_HOOKS` into `shared`, appending every registered
    /// [`TickHookId`] to `out_ids`. Returns `true` when the module exports `NV_IFACE_TICK_HOOKS`.
    ///
    /// # Safety
    /// The caller must remove every ID appended to `out_ids` via [`SharedTickHooks::remove_ids`]
    /// strictly before `self` is dropped (before `surface.destroy` and module unload).
    pub unsafe fn install_tick_hooks_into(
        &mut self,
        shared: &SharedTickHooks,
        out_ids: &mut Vec<TickHookId>,
    ) -> bool {
        let Some(api) = self.tables.tick_hooks else {
            return false;
        };
        // SAFETY: `self.handle` and `api` are live; caller upholds removal before `self` drops.
        unsafe { shared.install_from_api(api, self.handle, out_ids) };
        true
    }

    /// Queries the module's intrinsic size under `constraints` via optional `NvLayoutApi::measure`.
    #[inline]
    pub fn measure(&mut self, constraints: NvSizeConstraints) -> Option<NvIntrinsicSize> {
        self.tables.layout.map(|api| {
            // SAFETY: `self.handle` is live and `api` was resolved from the same module.
            unsafe { (api.measure)(self.handle, constraints) }
        })
    }

    /// Runs a hit-test at `(x, y)` via optional `NvLayoutApi::hit_test` (`PassThrough` without it).
    #[inline]
    pub fn hit_test(&mut self, x: f32, y: f32, pointer_phase: u8) -> NvGestureDisposition {
        match self.tables.layout {
            Some(api) => {
                // SAFETY: `self.handle` is live and `api` was resolved from the same module.
                NvGestureDisposition::from_u8(unsafe {
                    (api.hit_test)(self.handle, x, y, pointer_phase)
                })
            }
            None => NvGestureDisposition::PassThrough,
        }
    }

    /// Updates embedded component props via optional `NvComponentApi::set_props`.
    ///
    /// Returns `Err(CapabilityUnsupported)` when the module omits `NV_IFACE_COMPONENT` or
    /// `entries.len()` exceeds `u32::MAX`.
    pub fn set_props(&mut self, entries: &[NvMapEntry]) -> Result<bool, CapabilityUnsupported> {
        let api = self.tables.component.ok_or(CapabilityUnsupported)?;
        let count = u32::try_from(entries.len()).map_err(|_| CapabilityUnsupported)?;
        // SAFETY: `self.handle` is live and `entries` stays borrowed for this synchronous FFI call.
        Ok(unsafe { (api.set_props)(self.handle, slab_ptr(entries), count) != 0 })
    }

    /// Drains outbound component events as an ingress-validated zero-copy [`ValidatedEvents`].
    ///
    /// Returns `Err(CapabilityUnsupported)` when the module omits `NV_IFACE_COMPONENT`.
    pub fn drain_emitted_events(&mut self) -> Result<ValidatedEvents<'_>, CapabilityUnsupported> {
        let api = self.tables.component.ok_or(CapabilityUnsupported)?;
        // SAFETY: `self.handle` is live; returned batch borrows from the module's buffer until
        // the next `&mut self` call, and malformed batches validate to empty.
        Ok(unsafe { ValidatedEvents::from_raw((api.drain_emitted_events)(self.handle)) })
    }

    /// Forwards one binary `NV_HOT_PATCH` frame to optional `NvDevApi::apply_hot_patch`.
    ///
    /// Returns `Err(CapabilityUnsupported)` when the module omits `NV_IFACE_DEV`.
    pub fn apply_hot_patch(&mut self, patch: &[u8]) -> Result<bool, CapabilityUnsupported> {
        let api = self.tables.dev.ok_or(CapabilityUnsupported)?;
        // SAFETY: `self.handle` is live and `patch` stays borrowed for this synchronous FFI call.
        Ok(unsafe { (api.apply_hot_patch)(self.handle, NvBufferSlice::from_slice(patch)) != 0 })
    }

    /// Captures serialized app state directly from the module's internal snapshot buffer without
    /// copying. Returns `Err(CapabilityUnsupported)` when the module omits `NV_IFACE_DEV`.
    pub fn snapshot_state(&mut self) -> Result<&[u8], CapabilityUnsupported> {
        let api = self.tables.dev.ok_or(CapabilityUnsupported)?;
        // SAFETY: `self.handle` is live; returned slice stays valid until the next `&mut self` call.
        Ok(unsafe { (api.snapshot_state)(self.handle).as_slice() })
    }

    /// Restores serialized app state via optional `NvDevApi::restore_state`.
    ///
    /// Returns `Err(CapabilityUnsupported)` when the module omits `NV_IFACE_DEV`.
    pub fn restore_state(&mut self, state: &[u8]) -> Result<(), CapabilityUnsupported> {
        let api = self.tables.dev.ok_or(CapabilityUnsupported)?;
        // SAFETY: `self.handle` is live and `state` stays borrowed for this synchronous FFI call.
        unsafe { (api.restore_state)(self.handle, NvBufferSlice::from_slice(state)) };
        Ok(())
    }

    /// Asks the app a question of a developer tool via optional `NvInspectApi::inspect`. The reply
    /// is empty when the module does not answer.
    pub fn inspect(&self, query: &[u8]) -> Vec<u8> {
        let mut reply = Vec::new();
        if let Some(api) = self.tables.inspect {
            let asked = with_bytes_sink_once(
                |bytes| reply = bytes.to_vec(),
                // SAFETY: `self.handle` is live, `inspect` only reads the app behind it, and
                // `query`, the sink and its context stay valid for this synchronous FFI call.
                |sink, ctx| unsafe {
                    (api.inspect)(self.handle, NvBufferSlice::from_slice(query), sink, ctx);
                },
            );
            if asked.is_err() {
                return Vec::new();
            }
        }
        reply
    }

    /// Binds (or unbinds when `None`) host capability callbacks via `NV_IFACE_HOST = 5`.
    /// Returns `true` when the module exports `NvHostApi`.
    pub fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) -> bool {
        self.bound_host = callbacks;
        match self.tables.host {
            Some(api) => {
                let ptr = callbacks
                    .as_ref()
                    .map_or(core::ptr::null(), core::ptr::from_ref);
                // SAFETY: `self.handle` is live and `ptr` is null or points to the valid copy.
                unsafe { (api.bind_host)(self.handle, ptr) };
                true
            }
            None => false,
        }
    }

    /// Dispatches a host-event payload buffer via `NvHostApi::dispatch_host_events`.
    #[inline]
    pub fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        if batch.is_empty() {
            return false;
        }
        match self.tables.host {
            // SAFETY: `self.handle` is live and `batch` stays borrowed for this synchronous FFI call.
            Some(api) => unsafe {
                (api.dispatch_host_events)(self.handle, NvBufferSlice::from_slice(batch)) != 0
            },
            None => false,
        }
    }

    /// Binds (or unbinds when `None`) the Direct-First host environment via
    /// `NV_IFACE_DIRECT_HOST = 6`. Returns `true` when the module exports `NvDirectHostApi`.
    pub fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) -> bool {
        self.bound_direct_host = env;
        match self.tables.direct_host {
            Some(api) => {
                let ptr = env
                    .as_ref()
                    .map_or(core::ptr::null(), core::ptr::from_ref);
                // SAFETY: `self.handle` is live and `ptr` is null or points to the valid copy.
                unsafe { (api.bind_direct_host)(self.handle, ptr) };
                true
            }
            None => false,
        }
    }

    /// Dispatches one completed direct-FFI async reply on the owner thread via
    /// `NvDirectHostApi::dispatch_direct_completion`.
    #[inline]
    pub fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        match self.tables.direct_host {
            // SAFETY: `self.handle` is live and `payload` stays borrowed for this synchronous FFI call.
            Some(api) => unsafe {
                (api.dispatch_direct_completion)(
                    self.handle,
                    local_req_id,
                    status,
                    slab_ptr(payload),
                    payload.len(),
                ) != 0
            },
            None => false,
        }
    }

    /// Dispatches one direct-FFI push event on the owner thread via
    /// `NvDirectHostApi::dispatch_direct_event`.
    #[inline]
    pub fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        match self.tables.direct_host {
            // SAFETY: `self.handle` is live and `payload` stays borrowed for this synchronous FFI call.
            Some(api) => unsafe {
                (api.dispatch_direct_event)(
                    self.handle,
                    service_id,
                    event_id,
                    flags,
                    slab_ptr(payload),
                    payload.len(),
                ) != 0
            },
            None => false,
        }
    }
}

impl Drop for CAbiAppInstance {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            self.clear_wake_callback();
            if self.bound_direct_host.is_some() {
                let _ = self.bind_direct_host(None);
            }
            if self.bound_host.is_some() {
                let _ = self.bind_host(None);
            }
            // SAFETY: `self.handle` was created by `self.tables.surface.create` and is destroyed
            // once before unloading `self.module`.
            unsafe { (self.tables.surface.destroy)(self.handle) };
            self.handle = core::ptr::null_mut();
        }
        let _ = self.module.take();
    }
}
