//! Tier-2 modular `nv_get_interface` `cdylib` hot-swap loader.
//!
//! Delegates all C-ABI vtable resolution and FFI calls to [`CAbiAppInstance`] and adds
//! transactional state-preserving generation reloads and reload-safe [`SharedTickHooks`]
//! lifecycle management.

mod copy;
mod in_place;
mod reap;
mod staging;
mod types;

use std::ffi::c_void;
use std::path::Path;

use nativeview_abi::{
    FrameId, HostServiceId, KeyOutcome, NvDirectHostEnv, NvGestureDisposition, NvHostCallbacks,
    NvIntrinsicSize, NvMapEntry, NvSizeConstraints, NvSurfaceWakeFn, SurfaceId, ValidatedEvents,
};

use crate::app::c_abi::CAbiAppInstance;
use crate::app::c_abi_hook::SharedTickHooks;
use crate::app_module::NvAppModule;
use crate::ext::frame::{TickDemand, TickHookId};
use crate::tracker::PointerCaptureRequest;

pub use reap::reap_stale_staged_copies;
pub use staging::{
    MODULE_STAGE_DIR_ENV, STAGES_PRIVATE_COPY, StagedDylib, bench_support,
    is_valid_nv_interface_symbol, resolve_in_process_symbol, staging_dir,
};
pub use types::{LoaderError, ReloadOutcome};

/// Live surface instance backed by a hot-swappable `cdylib` implementing `nv_get_interface`.
pub struct HotAppInstance {
    app: CAbiAppInstance,
    bound_tick_hooks: Option<SharedTickHooks>,
    installed_tick_hooks: Vec<TickHookId>,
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
        let app = CAbiAppInstance::from_module_with_state(module.clone(), surface_id, prior_state)?;
        Ok(Self {
            app,
            bound_tick_hooks: None,
            installed_tick_hooks: Vec::new(),
        })
    }

    /// Borrows the shared [`NvAppModule`] backing this surface instance.
    #[inline]
    pub fn module(&self) -> Option<&NvAppModule> {
        self.app.module()
    }

    /// Returns the surface identifier bound to this instance.
    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.app.surface_id()
    }

    /// Returns the currently loaded hot-reload generation number.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.app.module().map_or(0, NvAppModule::generation)
    }

    /// Returns the filesystem path of the staged or in-place `cdylib` currently loaded.
    pub fn loaded_copy_path(&self) -> &Path {
        self.app
            .module()
            .and_then(NvAppModule::loaded_copy_path)
            .unwrap_or_else(|| Path::new(""))
    }

    /// Renders a frame and borrows the binary `NV02` wire frame slice directly from the loaded
    /// app module's internal frame buffer (zero heap allocation / zero `.to_vec()` copy per frame).
    ///
    /// The borrowed slice remains valid until the next `&mut self` call on this [`HotAppInstance`].
    #[inline]
    pub fn render(&mut self, frame_id: FrameId) -> &[u8] {
        self.app.render(frame_id)
    }

    /// Forwards a validated zero-copy event batch directly across the C FFI boundary; returns
    /// `NV_DISPATCH_RESULT_DIRTY` and latches `NV_DISPATCH_RESULT_CLOSE_REQUEST` for
    /// [`Self::take_close_request`].
    #[inline]
    pub fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.app.dispatch_events(events)
    }

    /// Takes the close request of the last [`Self::dispatch_events`].
    #[inline]
    pub fn take_close_request(&mut self) -> bool {
        self.app.take_close_request()
    }

    /// Takes the [`KeyOutcome`] of the last [`Self::dispatch_events`].
    #[inline]
    pub fn take_key_outcome(&mut self) -> KeyOutcome {
        self.app.take_key_outcome()
    }

    /// Takes whether the app prevented a paste or the wheel in the last [`Self::dispatch_events`].
    #[inline]
    pub fn take_default_prevented(&mut self) -> bool {
        self.app.take_default_prevented()
    }

    /// Polls pending async work via optional `NvSurfaceApi::poll_work`. Returns `true` when work
    /// became ready and a render must follow (`false` when the module omits `poll_work`).
    #[inline]
    pub fn poll_work(&mut self) -> bool {
        self.app.poll_work()
    }

    /// Installs or clears the optional host wake callback via `NvSurfaceApi::set_wake_callback`.
    /// Returns `true` when the loaded module provides `set_wake_callback`.
    ///
    /// # Safety
    /// When `cb` is `Some`, `ctx` must remain valid for any-thread invocations until cleared via
    /// `set_wake_callback(None, null_mut())` or until `self` is dropped/reloaded.
    #[inline]
    pub unsafe fn set_wake_callback(
        &mut self,
        cb: Option<NvSurfaceWakeFn>,
        ctx: *mut c_void,
    ) -> bool {
        // SAFETY: Caller upholds the `ctx` lifetime contract required by `CAbiAppInstance`.
        unsafe { self.app.set_wake_callback(cb, ctx) }
    }

    /// Runs the app's frame-clock work due at `now_ms` (`NvFrameApi::tick`); `true` when a render
    /// must follow (`false` when the module omits `NvFrameApi`).
    #[inline]
    pub fn tick(&mut self, now_ms: u64) -> bool {
        self.app.tick(now_ms)
    }

    /// The frame the app needs next at `now_ms` (`NvFrameApi::demand`; idle without it).
    #[inline]
    pub fn tick_demand(&self, now_ms: u64) -> TickDemand {
        self.app.tick_demand(now_ms)
    }

    /// Drains the pointer-capture requests of the last [`Self::dispatch_events`] (`NvPointerApi`).
    #[inline]
    pub fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        self.app.drain_pointer_capture_requests(sink);
    }

    /// Queries the module's intrinsic size under `constraints` via optional `NvLayoutApi::measure`.
    #[inline]
    pub fn measure(&mut self, constraints: NvSizeConstraints) -> Option<NvIntrinsicSize> {
        self.app.measure(constraints)
    }

    /// Runs a hit-test at `(x, y)` via optional `NvLayoutApi::hit_test` (defaults to `PassThrough`).
    #[inline]
    pub fn hit_test(&mut self, x: f32, y: f32, pointer_phase: u8) -> NvGestureDisposition {
        self.app.hit_test(x, y, pointer_phase)
    }

    /// Updates embedded component props via optional `NvComponentApi::set_props`.
    #[inline]
    pub fn set_props(&mut self, entries: &[NvMapEntry]) -> bool {
        self.app.set_props(entries).unwrap_or(false)
    }

    /// Drains outbound component events as an ingress-validated zero-copy [`ValidatedEvents`].
    #[inline]
    pub fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        self.app
            .drain_emitted_events()
            .unwrap_or(ValidatedEvents::EMPTY)
    }

    /// Forwards one binary `NV_HOT_PATCH` frame (as received from `nv dev`) to the module.
    #[inline]
    pub fn apply_hot_patch(&mut self, patch: &[u8]) -> bool {
        self.app.apply_hot_patch(patch).unwrap_or(false)
    }

    /// Captures serialized app state and borrows the slice directly from the loaded app module's
    /// internal snapshot buffer without copying.
    #[inline]
    pub fn snapshot_state(&mut self) -> &[u8] {
        self.app.snapshot_state().unwrap_or(&[])
    }

    /// Asks the app a question of a developer tool via optional `NvInspectApi::inspect`.
    #[inline]
    pub fn inspect(&self, query: &[u8]) -> Vec<u8> {
        self.app.inspect(query)
    }

    /// Returns `true` if the loaded module exposes the optional `NV_IFACE_HOST` vtable.
    #[inline]
    pub fn has_host_interface(&self) -> bool {
        self.app.has_host_interface()
    }

    /// Binds (or unbinds when `None`) host capability callbacks via `NV_IFACE_HOST = 5`.
    /// Returns `true` if the loaded module exposes `NvHostApi`.
    #[inline]
    pub fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) -> bool {
        self.app.bind_host(callbacks)
    }

    /// Dispatches a host-event payload buffer via `NvHostApi::dispatch_host_events`.
    #[inline]
    pub fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        self.app.dispatch_host_events(batch)
    }

    /// Returns `true` if the loaded module exports `NV_IFACE_DIRECT_HOST = 6`.
    #[inline]
    pub fn has_direct_host_interface(&self) -> bool {
        self.app.has_direct_host_interface()
    }

    /// Binds (or unbinds when `None`) the non-reloaded Direct-First host environment via
    /// `NV_IFACE_DIRECT_HOST = 6`. Returns `true` if the loaded module exposes `NvDirectHostApi`.
    #[inline]
    pub fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) -> bool {
        self.app.bind_direct_host(env)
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
        self.app
            .dispatch_direct_completion(local_req_id, status, payload)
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
        self.app
            .dispatch_direct_event(service_id, event_id, flags, payload)
    }

    /// Returns `true` if the loaded module exports `NV_IFACE_TICK_HOOKS = 10`.
    #[inline]
    pub fn has_tick_hooks_interface(&self) -> bool {
        self.app.has_tick_hooks_interface()
    }

    /// Binds (or unbinds when `None`) the host's [`SharedTickHooks`] registry, installing this
    /// module's `NV_IFACE_TICK_HOOKS` hooks into it. Previously installed hooks are removed and
    /// destroyed first; hooks are always destroyed before `surface.destroy` on reload or `Drop`.
    pub fn bind_tick_hooks(&mut self, hooks: Option<SharedTickHooks>) -> bool {
        self.clear_tick_hooks();
        self.bound_tick_hooks = hooks;
        let Some(shared) = self.bound_tick_hooks.as_ref() else {
            return false;
        };
        // SAFETY: `self.app` remains live until `clear_tick_hooks` runs on rebind, reload, or
        // `HotAppInstance::drop` (strictly before `self.app` drops / `surface.destroy` / `dlclose`).
        unsafe {
            self.app
                .install_tick_hooks_into(shared, &mut self.installed_tick_hooks)
        }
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
        let bound_host = self.app.bound_host();
        let bound_direct = self.app.bound_direct_host();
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
        let bound_direct = self.app.bound_direct_host();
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
        let surface_id = self.surface_id();
        let next_gen = self.generation() + 1;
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
        let next_direct = self.app.bound_direct_host();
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
            Self::load(new_dylib_path, self.surface_id(), self.generation() + 1, prior_state)?;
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
        let previous_generation = self.generation();
        let next_gen = candidate.generation();
        let next_tick_hooks = self.bound_tick_hooks.clone();
        if let Some(cb) = next_host {
            candidate.bind_host(Some(cb));
        }
        if let Some(env) = next_direct {
            candidate.bind_direct_host(Some(env));
        }
        let mut old = std::mem::replace(self, candidate);
        old.clear_tick_hooks();
        old.app.clear_wake_callback();
        on_old_direct_deactivate();
        if old.app.bound_direct_host().is_some() {
            let _ = old.bind_direct_host(None);
        }
        if old.app.bound_host().is_some() {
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
        // Destroy every installed tick hook strictly before `self.app` drops (`clear_wake_callback`,
        // host unbinds, `surface.destroy`, and `dlclose`).
        self.clear_tick_hooks();
    }
}
