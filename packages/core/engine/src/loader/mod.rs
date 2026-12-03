//! Tier-2 modular `nve_get_interface` `cdylib` hot-swap loader.
//!
//! Resolves the single `nve_get_interface` entry point once at load time, caches the small
//! `const` interface tables (`NveSurfaceApi`, plus optional `NveLayoutApi`, `NveComponentApi`,
//! `NveDevApi`), and exposes direct zero-cost calls + state-preserving generation reloads.

mod staging;

use std::path::{Path, PathBuf};

use nve_abi::{
    slab_ptr, DispatchResult, HostServiceId, NveAppHandle, NveBufferSlice, NveComponentApi, NveDevApi,
    NveDirectHostApi, NveDirectHostEnv, NveGestureDisposition, NveHostApi, NveHostCallbacks,
    NveIntrinsicSize, NveLayoutApi, NveMapEntry, NveSizeConstraints, NveSurfaceApi, SurfaceId,
    ValidatedEvents, NVE_IFACE_COMPONENT, NVE_IFACE_DEV, NVE_IFACE_DIRECT_HOST, NVE_IFACE_HOST,
    NVE_IFACE_LAYOUT, NVE_IFACE_SURFACE,
};

pub use staging::{
    MODULE_STAGE_DIR_ENV, STAGES_PRIVATE_COPY, StagedDylib, is_valid_nve_interface_symbol,
    resolve_in_process_symbol, staging_dir,
};

use crate::app_module::NveAppModule;

#[derive(Debug)]
pub enum LoaderError {
    /// The library could not be staged (missing / unreadable source, temp dir failure).
    Io(std::io::Error),
    /// The OS loader rejected the staged copy (`dlopen` / `LoadLibraryW`).
    Load(libloading::Error),
    /// The requested symbol does not match `nve_get_interface` or `nve_get_interface_[A-Za-z0-9_]+`.
    InvalidSymbol,
    /// The library loaded but exports no matching `nve_get_interface` entry point.
    MissingEntry(libloading::Error),
    /// The process image does not export the requested `nve_get_interface*` symbol.
    MissingSymbol,
    MissingSurfaceInterface,
    NullHandle,
    /// Loading in place (no staging root) a file whose bytes changed since this process already
    /// loaded that inode or canonical path in place: the OS loader would hand back the mapped
    /// image, silently running the old code.
    AlreadyLoadedInPlace(PathBuf),
}

impl std::fmt::Display for LoaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for LoaderError {}


/// Summary returned after a successful transactional [`HotAppInstance::reload`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReloadOutcome {
    pub previous_generation: u64,
    pub generation: u64,
    pub preserved_state_bytes: usize,
}

pub struct HotAppInstance {
    module: Option<NveAppModule>,
    surface: NveSurfaceApi,
    layout: Option<NveLayoutApi>,
    component: Option<NveComponentApi>,
    dev: Option<NveDevApi>,
    host: Option<NveHostApi>,
    direct_host: Option<NveDirectHostApi>,
    bound_host: Option<NveHostCallbacks>,
    bound_direct_host: Option<NveDirectHostEnv>,
    handle: NveAppHandle,
    surface_id: SurfaceId,
    generation: u64,
    /// `NVE_DISPATCH_RESULT_CLOSE_REQUEST` of the last `dispatch_events`, until taken.
    close_request: bool,
}

impl HotAppInstance {
    /// Loads a compiled app `cdylib` via a unique staged filename so `dlopen` never returns
    /// a stale cached image (and Windows never hits DLL lock collisions during hot-swap),
    /// resolves `nve_get_interface`, and optionally restores state.
    pub fn load(
        dylib_path: &Path,
        surface_id: SurfaceId,
        generation: u64,
        prior_state: Option<&[u8]>,
    ) -> Result<Self, LoaderError> {
        let module = NveAppModule::load_generation(dylib_path, "nve-hotswap", generation)?;
        Self::from_module(&module, surface_id, prior_state)
    }

    /// Instantiates a surface handle backed by a shared [`NveAppModule`] without staging or
    /// `dlopen`ing the library again (`[INV:multi-surface-shared-dylib]`).
    pub fn from_module(
        module: &NveAppModule,
        surface_id: SurfaceId,
        prior_state: Option<&[u8]>,
    ) -> Result<Self, LoaderError> {
        let get_iface = module.get_interface();

        // SAFETY: `get_iface` returns static, properly aligned NVE C-ABI vtable pointers (or null)
        // that remain valid while `module` keeps the dylib loaded; `surface.create` / `restore_state`
        // obey the NVE surface/dev C ABI contract.
        let (surface, layout, component, dev, host, direct_host, handle) = unsafe {
            let surface_ptr = get_iface(NVE_IFACE_SURFACE) as *const NveSurfaceApi;
            if surface_ptr.is_null() {
                return Err(LoaderError::MissingSurfaceInterface);
            }
            let surface = *surface_ptr;

            let layout_ptr = get_iface(NVE_IFACE_LAYOUT) as *const NveLayoutApi;
            let layout = (!layout_ptr.is_null()).then(|| *layout_ptr);

            let component_ptr = get_iface(NVE_IFACE_COMPONENT) as *const NveComponentApi;
            let component = (!component_ptr.is_null()).then(|| *component_ptr);

            let dev_ptr = get_iface(NVE_IFACE_DEV) as *const NveDevApi;
            let dev = (!dev_ptr.is_null()).then(|| *dev_ptr);

            let host_ptr = get_iface(NVE_IFACE_HOST) as *const NveHostApi;
            let host = (!host_ptr.is_null()).then(|| *host_ptr);

            let direct_host_ptr = get_iface(NVE_IFACE_DIRECT_HOST) as *const NveDirectHostApi;
            let direct_host = (!direct_host_ptr.is_null()).then(|| *direct_host_ptr);

            let handle = (surface.create)(surface_id);
            if handle.is_null() {
                return Err(LoaderError::NullHandle);
            }
            if let (Some(dev_api), Some(state)) = (dev, prior_state)
                && !state.is_empty()
            {
                (dev_api.restore_state)(handle, NveBufferSlice::from_slice(state));
            }
            (surface, layout, component, dev, host, direct_host, handle)
        };

        Ok(Self {
            module: Some(module.clone()),
            surface,
            layout,
            component,
            dev,
            host,
            direct_host,
            bound_host: None,
            bound_direct_host: None,
            handle,
            surface_id,
            generation: module.generation(),
            close_request: false,
        })
    }

    /// Borrows the shared [`NveAppModule`] backing this surface instance.
    #[inline]
    pub fn module(&self) -> Option<&NveAppModule> {
        self.module.as_ref()
    }

    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn loaded_copy_path(&self) -> &Path {
        self.module
            .as_ref()
            .and_then(NveAppModule::loaded_copy_path)
            .unwrap_or_else(|| Path::new(""))
    }

    /// Renders a frame and borrows the binary `NVE2` wire frame slice directly from the loaded
    /// app module's internal frame buffer (zero heap allocation / zero `.to_vec()` copy per frame).
    ///
    /// The borrowed slice remains valid until the next `&mut self` call on this [`HotAppInstance`].
    pub fn render(&mut self, frame_id: nve_abi::FrameId) -> &[u8] {
        // SAFETY: `self.handle` is live while `self` owns it; returned buffer stays valid until next `&mut self` call.
        unsafe { (self.surface.render)(self.handle, frame_id).as_slice() }
    }

    /// Forwards a validated zero-copy event batch directly across the C FFI boundary; returns
    /// `NVE_DISPATCH_RESULT_DIRTY` and latches `NVE_DISPATCH_RESULT_CLOSE_REQUEST` for
    /// [`Self::take_close_request`].
    pub fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        // SAFETY: `self.handle` is live and `events` stays valid for the synchronous FFI call.
        let raw = unsafe { (self.surface.dispatch_events)(self.handle, events.as_raw_batch()) };
        let result = DispatchResult::from_bits_truncate(raw);
        self.close_request = result.is_close_request();
        result.is_dirty()
    }

    /// Takes the close request of the last [`Self::dispatch_events`].
    pub fn take_close_request(&mut self) -> bool {
        std::mem::take(&mut self.close_request)
    }

    pub fn measure(&mut self, constraints: NveSizeConstraints) -> Option<NveIntrinsicSize> {
        self.layout.map(|api| {
            // SAFETY: `self.handle` is live and `api` was resolved from the same loaded dylib.
            unsafe { (api.measure)(self.handle, constraints) }
        })
    }

    pub fn hit_test(&mut self, x: f32, y: f32, pointer_phase: u8) -> NveGestureDisposition {
        match self.layout {
            Some(api) => {
                // SAFETY: `self.handle` is live and `api` was resolved from the same loaded dylib.
                NveGestureDisposition::from_u8(unsafe {
                    (api.hit_test)(self.handle, x, y, pointer_phase)
                })
            }
            None => NveGestureDisposition::PassThrough,
        }
    }

    pub fn set_props(&mut self, entries: &[NveMapEntry]) -> bool {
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

    /// Forwards one binary `NVE_HOT_PATCH` frame (as received from `nve dev`) to the module.
    pub fn apply_hot_patch(&mut self, patch: &[u8]) -> bool {
        match self.dev {
            // SAFETY: `self.handle` is live and `patch` stays valid for the synchronous FFI call.
            Some(api) => unsafe {
                (api.apply_hot_patch)(self.handle, NveBufferSlice::from_slice(patch)) != 0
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

    pub fn has_host_interface(&self) -> bool {
        self.host.is_some()
    }

    /// Binds (or unbinds when `None`) host capability callbacks via `NVE_IFACE_HOST = 5`.
    /// Returns `true` if the loaded module exposes `NveHostApi`.
    pub fn bind_host(&mut self, callbacks: Option<NveHostCallbacks>) -> bool {
        self.bound_host = callbacks;
        match self.host {
            Some(api) => {
                let ptr = callbacks
                    .as_ref()
                    .map_or(std::ptr::null(), |cb| cb as *const NveHostCallbacks);
                // SAFETY: `self.handle` is live and `ptr` is null or points to the valid `NveHostCallbacks` copy.
                unsafe { (api.bind_host)(self.handle, ptr) };
                true
            }
            None => false,
        }
    }

    /// Dispatches a host-event payload buffer via `NveHostApi::dispatch_host_events`.
    pub fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        match self.host {
            // SAFETY: `self.handle` is live and `batch` stays valid for the synchronous FFI call.
            Some(api) => unsafe {
                (api.dispatch_host_events)(self.handle, NveBufferSlice::from_slice(batch)) != 0
            },
            None => false,
        }
    }

    /// Returns `true` if the loaded module exports `NVE_IFACE_DIRECT_HOST = 6`.
    pub fn has_direct_host_interface(&self) -> bool {
        self.direct_host.is_some()
    }

    /// Binds (or unbinds when `None`) the non-reloaded Direct-First host environment via
    /// `NVE_IFACE_DIRECT_HOST = 6`. Returns `true` if the loaded module exposes `NveDirectHostApi`.
    pub fn bind_direct_host(&mut self, env: Option<NveDirectHostEnv>) -> bool {
        self.bound_direct_host = env;
        match self.direct_host {
            Some(api) => {
                let ptr = env
                    .as_ref()
                    .map_or(std::ptr::null(), |e| e as *const NveDirectHostEnv);
                // SAFETY: `self.handle` is live and `ptr` is null or points to the valid `NveDirectHostEnv`.
                unsafe { (api.bind_direct_host)(self.handle, ptr) };
                true
            }
            None => false,
        }
    }

    /// Dispatches one completed direct-FFI async reply on the owner thread via
    /// `NveDirectHostApi::dispatch_direct_completion`.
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
    /// `NveDirectHostApi::dispatch_direct_event`.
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

    /// Transactionally hot-swaps this live instance to a freshly compiled dylib while preserving
    /// app state.
    ///
    /// Snapshots state from the live app, then stages (under a unique filename to avoid Windows
    /// DLL lock collisions), loads, validates (`nve_get_interface` + `NVE_IFACE_SURFACE`),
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
        next_host: Option<NveHostCallbacks>,
    ) -> Result<ReloadOutcome, LoaderError> {
        let bound_direct = self.bound_direct_host;
        self.reload_with_hosts(new_dylib_path, next_host, bound_direct)
    }

    /// Transactional reload binding both `next_host` (`NVE_IFACE_HOST = 5`) and `next_direct`
    /// (`NVE_IFACE_DIRECT_HOST = 6`) onto the candidate dylib once before swapping out old gen.
    pub fn reload_with_hosts(
        &mut self,
        new_dylib_path: &Path,
        next_host: Option<NveHostCallbacks>,
        next_direct: Option<NveDirectHostEnv>,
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
        next_host: Option<NveHostCallbacks>,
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
        next_host: Option<NveHostCallbacks>,
        next_direct: Option<NveDirectHostEnv>,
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
        next_host: Option<NveHostCallbacks>,
        next_direct: Option<NveDirectHostEnv>,
        preserved_state_bytes: usize,
        on_old_direct_deactivate: impl FnOnce(),
        on_old_unbound: impl FnOnce(),
    ) -> ReloadOutcome {
        let previous_generation = self.generation;
        let next_gen = candidate.generation;
        if let Some(cb) = next_host {
            candidate.bind_host(Some(cb));
        }
        if let Some(env) = next_direct {
            candidate.bind_direct_host(Some(env));
        }
        let mut old = std::mem::replace(self, candidate);
        on_old_direct_deactivate();
        if old.bound_direct_host.is_some() {
            let _ = old.bind_direct_host(None);
        }
        if old.bound_host.is_some() {
            let _ = old.bind_host(None);
        }
        on_old_unbound();
        drop(old);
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

