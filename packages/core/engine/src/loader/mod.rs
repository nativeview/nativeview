//! Tier-2 modular `nv_get_interface` `cdylib` hot-swap loader.
//!
//! Resolves the single `nv_get_interface` entry point once at load time, caches the small
//! `const` interface tables (`NvSurfaceApi`, plus optional `NvLayoutApi`, `NvComponentApi`,
//! `NvDevApi`, `NvFrameApi`), and exposes direct zero-cost calls + state-preserving generation reloads.

mod copy;
mod in_place;
mod reap;
mod staging;
mod types;

use std::ffi::c_void;
use std::path::Path;

use nativeview_abi::{
    query_interface, query_interface_prefix, slab_ptr, DispatchResult, HostServiceId, NvAppHandle,
    NvBufferSlice, NvComponentApi, NvDevApi, NvDirectHostApi, NvDirectHostEnv, NvFrameApi,
    NvGestureDisposition, NvHostApi, NvHostCallbacks, NvIntrinsicSize, NvLayoutApi, NvMapEntry,
    NvPointerApi, NvSizeConstraints, NvSurfaceApi, NvSurfaceWakeFn, NvTickHooksApi, SurfaceId,
    ValidatedEvents, NV_IFACE_COMPONENT, NV_IFACE_DEV, NV_IFACE_DIRECT_HOST, NV_IFACE_FRAME,
    NV_IFACE_HOST, NV_IFACE_LAYOUT, NV_IFACE_POINTER, NV_IFACE_SURFACE, NV_IFACE_TICK_HOOKS,
};

use crate::app::c_abi_hook::SharedTickHooks;
use crate::ext::frame::{TickDemand, TickHookId};
use crate::tracker::PointerCaptureRequest;

pub use reap::reap_stale_staged_copies;
pub use staging::{
    MODULE_STAGE_DIR_ENV, STAGES_PRIVATE_COPY, StagedDylib, bench_support,
    is_valid_nv_interface_symbol, resolve_in_process_symbol, staging_dir,
};

use crate::app_module::NvAppModule;

pub use types::{LoaderError, ReloadOutcome};

/// Live surface instance backed by a hot-swappable `cdylib` implementing `nv_get_interface`.
pub struct HotAppInstance {
    module: Option<NvAppModule>,
    surface: NvSurfaceApi,
    layout: Option<NvLayoutApi>,
    component: Option<NvComponentApi>,
    dev: Option<NvDevApi>,
    host: Option<NvHostApi>,
    direct_host: Option<NvDirectHostApi>,
    pointer: Option<NvPointerApi>,
    frame: Option<NvFrameApi>,
    tick_hooks: Option<NvTickHooksApi>,
    bound_host: Option<NvHostCallbacks>,
    bound_direct_host: Option<NvDirectHostEnv>,
    bound_tick_hooks: Option<SharedTickHooks>,
    installed_tick_hooks: Vec<TickHookId>,
    handle: NvAppHandle,
    surface_id: SurfaceId,
    generation: u64,
    /// `NV_DISPATCH_RESULT_CLOSE_REQUEST` of the last `dispatch_events`, until taken.
    close_request: bool,
    /// [`nativeview_abi::DispatchResult::key_outcome`] of the last `dispatch_events`
    /// (`NV_DISPATCH_RESULT_UNCONSUMED_KEY` / `NV_DISPATCH_RESULT_KEY_DEFAULT_PREVENTED`), until taken.
    key_outcome: nativeview_abi::KeyOutcome,
    /// Tracks whether a non-null wake callback is currently installed via `set_wake_callback`.
    has_wake_callback: bool,
}

impl HotAppInstance {
    /// Loads a compiled app `cdylib` via a unique staged filename so `dlopen` never returns
    /// a stale cached image (and Windows never hits DLL lock collisions during hot-swap),
    /// resolves `nv_get_interface`, and optionally restores state.
    pub fn load(
        dylib_path: &Path,
        surface_id: SurfaceId,
        generation: u64,
        prior_state: Option<&[u8]>,
    ) -> Result<Self, LoaderError> {
        let module = NvAppModule::load_generation(dylib_path, "nv-hotswap", generation)?;
        Self::from_module(&module, surface_id, prior_state)
    }

    /// Instantiates a surface handle backed by a shared [`NvAppModule`] without staging or
    /// `dlopen`ing the library again (`[INV:multi-surface-shared-dylib]`).
    pub fn from_module(
        module: &NvAppModule,
        surface_id: SurfaceId,
        prior_state: Option<&[u8]>,
    ) -> Result<Self, LoaderError> {
        let get_iface = module.get_interface();

        // SAFETY: `get_iface` returns static, properly aligned NV C-ABI vtable pointers (or null)
        // that remain valid while `module` keeps the dylib loaded; `query_interface*` rejects null,
        // unaligned, or partially NULL required function-pointer slots before copying.
        let (surface, layout, component, dev, host, direct_host, pointer, frame, tick_hooks, handle) = unsafe {
            let surface = query_interface_prefix::<NvSurfaceApi>(
                get_iface,
                NV_IFACE_SURFACE,
                NvSurfaceApi::REQUIRED_SLOTS,
            )
            .ok_or(LoaderError::MissingSurfaceInterface)?;

            let layout = query_interface::<NvLayoutApi>(get_iface, NV_IFACE_LAYOUT);
            let component = query_interface::<NvComponentApi>(get_iface, NV_IFACE_COMPONENT);
            let dev = query_interface::<NvDevApi>(get_iface, NV_IFACE_DEV);
            let host = query_interface::<NvHostApi>(get_iface, NV_IFACE_HOST);
            let direct_host =
                query_interface::<NvDirectHostApi>(get_iface, NV_IFACE_DIRECT_HOST);
            let pointer = query_interface::<NvPointerApi>(get_iface, NV_IFACE_POINTER);
            let frame = query_interface::<NvFrameApi>(get_iface, NV_IFACE_FRAME);
            let tick_hooks = query_interface::<NvTickHooksApi>(get_iface, NV_IFACE_TICK_HOOKS);

            let handle = (surface.create)(surface_id);
            if handle.is_null() {
                return Err(LoaderError::NullHandle);
            }
            if let (Some(dev_api), Some(state)) = (dev, prior_state)
                && !state.is_empty()
            {
                (dev_api.restore_state)(handle, NvBufferSlice::from_slice(state));
            }
            (surface, layout, component, dev, host, direct_host, pointer, frame, tick_hooks, handle)
        };

        Ok(Self {
            module: Some(module.clone()),
            surface,
            layout,
            component,
            dev,
            host,
            direct_host,
            pointer,
            frame,
            tick_hooks,
            bound_host: None,
            bound_direct_host: None,
            bound_tick_hooks: None,
            installed_tick_hooks: Vec::new(),
            handle,
            surface_id,
            generation: module.generation(),
            close_request: false,
            key_outcome: nativeview_abi::KeyOutcome::Consumed,
            has_wake_callback: false,
        })
    }

    /// Borrows the shared [`NvAppModule`] backing this surface instance.
    #[inline]
    pub fn module(&self) -> Option<&NvAppModule> {
        self.module.as_ref()
    }

    /// Returns the surface identifier bound to this instance.
    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    /// Returns the currently loaded hot-reload generation number.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the filesystem path of the staged or in-place `cdylib` currently loaded.
    pub fn loaded_copy_path(&self) -> &Path {
        self.module
            .as_ref()
            .and_then(NvAppModule::loaded_copy_path)
            .unwrap_or_else(|| Path::new(""))
    }

    /// Renders a frame and borrows the binary `NV02` wire frame slice directly from the loaded
    /// app module's internal frame buffer (zero heap allocation / zero `.to_vec()` copy per frame).
    ///
    /// The borrowed slice remains valid until the next `&mut self` call on this [`HotAppInstance`].
    pub fn render(&mut self, frame_id: nativeview_abi::FrameId) -> &[u8] {
        // SAFETY: `self.handle` is live while `self` owns it; returned buffer stays valid until next `&mut self` call.
        unsafe { (self.surface.render)(self.handle, frame_id).as_slice() }
    }

    /// Forwards a validated zero-copy event batch directly across the C FFI boundary; returns
    /// `NV_DISPATCH_RESULT_DIRTY` and latches `NV_DISPATCH_RESULT_CLOSE_REQUEST` for
    /// [`Self::take_close_request`].
    pub fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        // SAFETY: `self.handle` is live and `events` stays valid for the synchronous FFI call.
        let raw = unsafe { (self.surface.dispatch_events)(self.handle, events.as_raw_batch()) };
        let result = DispatchResult::from_bits_truncate(raw);
        self.close_request = result.is_close_request();
        self.key_outcome = result.key_outcome();
        result.is_dirty()
    }

    /// Takes the close request of the last [`Self::dispatch_events`].
    pub fn take_close_request(&mut self) -> bool {
        std::mem::take(&mut self.close_request)
    }

    /// Takes the [`nativeview_abi::KeyOutcome`] of the last [`Self::dispatch_events`].
    pub fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        std::mem::take(&mut self.key_outcome)
    }

    /// Polls pending async work via optional `NvSurfaceApi::poll_work`. Returns `true` when work
    /// became ready and a render must follow (`false` when the module omits `poll_work`).
    pub fn poll_work(&mut self) -> bool {
        match self.surface.poll_work {
            // SAFETY: `self.handle` is live for this exclusive `&mut self` call.
            Some(poll) => unsafe { poll(self.handle) != 0 },
            None => false,
        }
    }

    /// Installs or clears the optional host wake callback via `NvSurfaceApi::set_wake_callback`.
    /// Returns `true` when the loaded module provides `set_wake_callback`.
    ///
    /// # Safety
    /// When `cb` is `Some`, `ctx` must remain valid for any-thread invocations until cleared via
    /// `set_wake_callback(None, null_mut())` or until `self` is dropped/reloaded.
    pub unsafe fn set_wake_callback(
        &mut self,
        cb: Option<NvSurfaceWakeFn>,
        ctx: *mut c_void,
    ) -> bool {
        let Some(set_cb) = self.surface.set_wake_callback else {
            return false;
        };
        // SAFETY: `self.handle` is live; caller guarantees `ctx` lifetime per doc contract.
        unsafe { set_cb(self.handle, cb, ctx) };
        self.has_wake_callback = cb.is_some();
        true
    }

    /// Runs the app's frame-clock work due at `now_ms` (`NvFrameApi::tick`); `true` when a render
    /// must follow (`false` when the module omits `NvFrameApi`).
    pub fn tick(&mut self, now_ms: u64) -> bool {
        // SAFETY: `self.handle` is the live handle of the module `api` was resolved from.
        self.frame.is_some_and(|api| unsafe { crate::app::frame::run_tick(api, self.handle, now_ms) })
    }

    /// The frame the app needs next at `now_ms` (`NvFrameApi::demand`; idle without it).
    pub fn tick_demand(&self, now_ms: u64) -> TickDemand {
        // SAFETY: `self.handle` is the live handle of the module `api` was resolved from.
        self.frame.map_or(TickDemand::Idle, |api| unsafe { crate::app::frame::read_tick_demand(api, self.handle, now_ms) })
    }

    /// Drains the pointer-capture requests of the last [`Self::dispatch_events`] (`NvPointerApi`).
    pub fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        if let Some(api) = self.pointer {
            // SAFETY: `self.handle` is live and `api` was resolved from the same loaded dylib.
            unsafe { crate::app::pointer::drain_capture_requests(api, self.handle, sink) };
        }
    }

    /// Queries the module's intrinsic size under `constraints` via optional `NvLayoutApi::measure`.
    pub fn measure(&mut self, constraints: NvSizeConstraints) -> Option<NvIntrinsicSize> {
        self.layout.map(|api| {
            // SAFETY: `self.handle` is live and `api` was resolved from the same loaded dylib.
            unsafe { (api.measure)(self.handle, constraints) }
        })
    }

    /// Runs a hit-test at `(x, y)` via optional `NvLayoutApi::hit_test` (defaults to `PassThrough`).
    pub fn hit_test(&mut self, x: f32, y: f32, pointer_phase: u8) -> NvGestureDisposition {
        match self.layout {
            Some(api) => {
                // SAFETY: `self.handle` is live and `api` was resolved from the same loaded dylib.
                NvGestureDisposition::from_u8(unsafe {
                    (api.hit_test)(self.handle, x, y, pointer_phase)
                })
            }
            None => NvGestureDisposition::PassThrough,
        }
    }

    /// Updates embedded component props via optional `NvComponentApi::set_props`.
    pub fn set_props(&mut self, entries: &[NvMapEntry]) -> bool {
        match self.component {
            // SAFETY: `self.handle` is live and `entries` stays valid for the synchronous FFI call.
            Some(api) => unsafe {
                (api.set_props)(
                    self.handle,
                    entries.as_ptr(),
                    entries.len().min(u32::MAX as usize) as u32,
                ) != 0
            },
            None => false,
        }
    }

    /// Drains outbound component events as an ingress-validated zero-copy [`ValidatedEvents`].
    pub fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        match self.component {
            // SAFETY: `self.handle` is live; returned batch borrows from the module's buffer until next `&mut self` call.
            Some(api) => unsafe {
                ValidatedEvents::from_raw((api.drain_emitted_events)(self.handle))
            },
            None => ValidatedEvents::EMPTY,
        }
    }

    /// Forwards one binary `NV_HOT_PATCH` frame (as received from `nv dev`) to the module.
    pub fn apply_hot_patch(&mut self, patch: &[u8]) -> bool {
        match self.dev {
            // SAFETY: `self.handle` is live and `patch` stays valid for the synchronous FFI call.
            Some(api) => unsafe {
                (api.apply_hot_patch)(self.handle, NvBufferSlice::from_slice(patch)) != 0
            },
            None => false,
        }
    }

    /// Captures serialized app state and borrows the slice directly from the loaded app module's
    /// internal snapshot buffer without copying.
    pub fn snapshot_state(&mut self) -> &[u8] {
        match self.dev {
            // SAFETY: `self.handle` is live; returned slice stays valid until the next `&mut self` call.
            Some(api) => unsafe { (api.snapshot_state)(self.handle).as_slice() },
            None => &[],
        }
    }

    /// Returns `true` if the loaded module exposes the optional `NV_IFACE_HOST` vtable.
    pub fn has_host_interface(&self) -> bool {
        self.host.is_some()
    }

    /// Binds (or unbinds when `None`) host capability callbacks via `NV_IFACE_HOST = 5`.
    /// Returns `true` if the loaded module exposes `NvHostApi`.
    pub fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) -> bool {
        self.bound_host = callbacks;
        match self.host {
            Some(api) => {
                let ptr = callbacks
                    .as_ref()
                    .map_or(std::ptr::null(), |cb| cb as *const NvHostCallbacks);
                // SAFETY: `self.handle` is live and `ptr` is null or points to the valid `NvHostCallbacks` copy.
                unsafe { (api.bind_host)(self.handle, ptr) };
                true
            }
            None => false,
        }
    }

    /// Dispatches a host-event payload buffer via `NvHostApi::dispatch_host_events`.
    pub fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        match self.host {
            // SAFETY: `self.handle` is live and `batch` stays valid for the synchronous FFI call.
            Some(api) => unsafe {
                (api.dispatch_host_events)(self.handle, NvBufferSlice::from_slice(batch)) != 0
            },
            None => false,
        }
    }

    /// Returns `true` if the loaded module exports `NV_IFACE_DIRECT_HOST = 6`.
    pub fn has_direct_host_interface(&self) -> bool {
        self.direct_host.is_some()
    }

    /// Binds (or unbinds when `None`) the non-reloaded Direct-First host environment via
    /// `NV_IFACE_DIRECT_HOST = 6`. Returns `true` if the loaded module exposes `NvDirectHostApi`.
    pub fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) -> bool {
        self.bound_direct_host = env;
        match self.direct_host {
            Some(api) => {
                let ptr = env
                    .as_ref()
                    .map_or(std::ptr::null(), |e| e as *const NvDirectHostEnv);
                // SAFETY: `self.handle` is live and `ptr` is null or points to the valid `NvDirectHostEnv`.
                unsafe { (api.bind_direct_host)(self.handle, ptr) };
                true
            }
            None => false,
        }
    }

    /// Dispatches one completed direct-FFI async reply on the owner thread via
    /// `NvDirectHostApi::dispatch_direct_completion`.
    pub fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        match self.direct_host {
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
    pub fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        match self.direct_host {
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

    /// Returns `true` if the loaded module exports `NV_IFACE_TICK_HOOKS = 10`.
    pub fn has_tick_hooks_interface(&self) -> bool {
        self.tick_hooks.is_some()
    }

    /// Binds (or unbinds when `None`) the host's [`SharedTickHooks`] registry, installing this
    /// module's `NV_IFACE_TICK_HOOKS` hooks into it. Previously installed hooks are removed and
    /// destroyed first; hooks are always destroyed before `surface.destroy` on reload or `Drop`.
    pub fn bind_tick_hooks(&mut self, hooks: Option<SharedTickHooks>) -> bool {
        self.clear_tick_hooks();
        self.bound_tick_hooks = hooks;
        let (Some(api), Some(shared)) = (self.tick_hooks, self.bound_tick_hooks.as_ref()) else {
            return false;
        };
        // SAFETY: `self.handle` and `api` remain live until `clear_tick_hooks` runs on rebind,
        // reload, or `Drop` (strictly before `surface.destroy` and `dlclose`).
        unsafe { shared.install_from_api(api, self.handle, &mut self.installed_tick_hooks) };
        true
    }

    fn clear_tick_hooks(&mut self) {
        if let Some(shared) = self.bound_tick_hooks.as_ref() {
            shared.remove_ids(&mut self.installed_tick_hooks);
        }
    }

    /// Transactionally hot-swaps this live instance to a freshly compiled dylib while preserving
    /// app state.
    ///
    /// Snapshots state from the live app, then stages (under a unique filename to avoid Windows
    /// DLL lock collisions), loads, validates (`nv_get_interface` + `NV_IFACE_SURFACE`),
    /// instantiates, and restores state on the candidate dylib BEFORE swapping out and unloading
    /// the existing instance. If any step fails, `self` stays 100% alive and untouched.
    pub fn reload(&mut self, new_dylib_path: &Path) -> Result<ReloadOutcome, LoaderError> {
        let bound_host = self.bound_host;
        let bound_direct = self.bound_direct_host;
        self.reload_with_hosts(new_dylib_path, bound_host, bound_direct)
    }

    /// Transactional reload binding `next_host` onto the candidate dylib **once** before swapping
    /// out and unbinding the previous generation (so a failed reload leaves generation N untouched,
    /// generation N is unbound BEFORE `destroy`, and generation N+1 is never double-bound).
    pub fn reload_with_host(
        &mut self,
        new_dylib_path: &Path,
        next_host: Option<NvHostCallbacks>,
    ) -> Result<ReloadOutcome, LoaderError> {
        let bound_direct = self.bound_direct_host;
        self.reload_with_hosts(new_dylib_path, next_host, bound_direct)
    }

    /// Transactional reload binding both `next_host` (`NV_IFACE_HOST = 5`) and `next_direct`
    /// (`NV_IFACE_DIRECT_HOST = 6`) onto the candidate dylib once before swapping out old gen.
    pub fn reload_with_hosts(
        &mut self,
        new_dylib_path: &Path,
        next_host: Option<NvHostCallbacks>,
        next_direct: Option<NvDirectHostEnv>,
    ) -> Result<ReloadOutcome, LoaderError> {
        let surface_id = self.surface_id;
        let next_gen = self.generation + 1;
        let (candidate, preserved_state_bytes) = {
            let saved = self.snapshot_state();
            let len = saved.len();
            let prior = (!saved.is_empty()).then_some(saved);
            (Self::load(new_dylib_path, surface_id, next_gen, prior)?, len)
        };
        Ok(self.commit_reloaded_candidate(
            candidate,
            next_host,
            next_direct,
            preserved_state_bytes,
            || {},
            || {},
        ))
    }

    /// Transactional reload using caller-captured `prior_state` (avoiding redundant double
    /// `snapshot_state()` calls) and invoking `on_old_unbound` strictly AFTER `old.bind_host(None)`
    /// and BEFORE `old`'s `destroy` runs.
    pub fn reload_with_host_and_state(
        &mut self,
        new_dylib_path: &Path,
        next_host: Option<NvHostCallbacks>,
        prior_state: Option<&[u8]>,
        on_old_unbound: impl FnOnce(),
    ) -> Result<ReloadOutcome, LoaderError> {
        let next_direct = self.bound_direct_host;
        self.reload_with_hosts_and_state(
            new_dylib_path,
            next_host,
            next_direct,
            prior_state,
            || {},
            on_old_unbound,
        )
    }

    /// Full transactional reload binding both lean `next_host` and `next_direct` onto the candidate
    /// dylib once, invoking `on_old_direct_deactivate` (deactivating old `DirectSurfaceBinding` and
    /// cancelling in-flight direct async calls) strictly BEFORE `old.bind_direct_host(None)`,
    /// invoking `on_old_unbound` strictly AFTER unbinding and BEFORE `old`'s `destroy` + `dlclose`.
    pub fn reload_with_hosts_and_state(
        &mut self,
        new_dylib_path: &Path,
        next_host: Option<NvHostCallbacks>,
        next_direct: Option<NvDirectHostEnv>,
        prior_state: Option<&[u8]>,
        on_old_direct_deactivate: impl FnOnce(),
        on_old_unbound: impl FnOnce(),
    ) -> Result<ReloadOutcome, LoaderError> {
        let len = prior_state.map_or(0, <[u8]>::len);
        let candidate =
            Self::load(new_dylib_path, self.surface_id, self.generation + 1, prior_state)?;
        Ok(self.commit_reloaded_candidate(
            candidate,
            next_host,
            next_direct,
            len,
            on_old_direct_deactivate,
            on_old_unbound,
        ))
    }

    fn commit_reloaded_candidate(
        &mut self,
        mut candidate: Self,
        next_host: Option<NvHostCallbacks>,
        next_direct: Option<NvDirectHostEnv>,
        preserved_state_bytes: usize,
        on_old_direct_deactivate: impl FnOnce(),
        on_old_unbound: impl FnOnce(),
    ) -> ReloadOutcome {
        let previous_generation = self.generation;
        let next_gen = candidate.generation;
        let next_tick_hooks = self.bound_tick_hooks.clone();
        if let Some(cb) = next_host {
            candidate.bind_host(Some(cb));
        }
        if let Some(env) = next_direct {
            candidate.bind_direct_host(Some(env));
        }
        let mut old = std::mem::replace(self, candidate);
        old.clear_tick_hooks();
        on_old_direct_deactivate();
        if old.bound_direct_host.is_some() {
            let _ = old.bind_direct_host(None);
        }
        if old.bound_host.is_some() {
            let _ = old.bind_host(None);
        }
        on_old_unbound();
        drop(old);
        if let Some(hooks) = next_tick_hooks {
            let _ = self.bind_tick_hooks(Some(hooks));
        }
        ReloadOutcome {
            previous_generation,
            generation: next_gen,
            preserved_state_bytes,
        }
    }
}

impl Drop for HotAppInstance {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            self.clear_tick_hooks();
            if self.has_wake_callback
                && let Some(set_cb) = self.surface.set_wake_callback
            {
                // SAFETY: `self.handle` is live; clearing drains any in-flight callback before `destroy`.
                unsafe { set_cb(self.handle, None, std::ptr::null_mut()) };
                self.has_wake_callback = false;
            }
            if self.bound_direct_host.is_some() {
                let _ = self.bind_direct_host(None);
            }
            if self.bound_host.is_some() {
                let _ = self.bind_host(None);
            }
            // SAFETY: `self.handle` was created by `self.surface.create` and is destroyed once before unloading `module`.
            unsafe { (self.surface.destroy)(self.handle) };
            self.handle = std::ptr::null_mut();
        }
        drop(self.module.take());
    }
}

