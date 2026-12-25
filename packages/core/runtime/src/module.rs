//! Shared multi-surface module handle ([`RuntimeModule`]) and atomic transactional reload across
//! every attached [`SurfaceRuntime`].
//!
//! Loading an app `cdylib` through [`RuntimeModule::load`] stages and `dlopen`s it **once per
//! reload generation** (`staged_loads == 1`), sharing the exact same mapped library (and thus Rust
//! `static`s / `SharedAtom<T>`s) across all attached surfaces (`[INV:multi-surface-shared-dylib]`).

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use nativeview_abi::{NvGetInterfaceFn, NvMapEntry, NvPropsRef, NvStrSlice, NvValue, SurfaceId};
use nativeview_engine::NvAppModule;

use crate::app::{CAbiAppAdapter, RuntimeApp};
use crate::builder::RuntimeError;
use crate::surface::SurfaceRuntime;
use crate::control_block::SurfaceRuntimeCore;

/// Canonical host-prop key carrying the logical surface key (`"controller"`, `"popover"`, …)
/// passed to `attach_module`.
pub const SURFACE_KEY_PROP: &str = "surface_key";

/// Canonical host-prop key carrying opaque initial binary props passed to `attach_module`.
pub const INITIAL_PROPS_PROP: &str = "initial_props";

static NEXT_ATTACH_REG_ID: AtomicU64 = AtomicU64::new(1);

struct AttachedSurface {
    reg_id: u64,
    /// Weak handle to the surface's control block: never dangles across safe-Rust moves,
    /// cross-thread drops, or re-entrant detaches during [`RuntimeModule::reload`].
    core: Weak<SurfaceRuntimeCore>,
    surface_id: SurfaceId,
    surface_key: String,
    initial_props: Vec<u8>,
}

struct RuntimeModuleState {
    current: NvAppModule,
    total_staged_loads: u64,
    attached: Vec<AttachedSurface>,
}

pub(crate) struct RuntimeModuleInner {
    /// Serializes `reload*()` and `attach_surface()` so concurrent reloads cannot race and no
    /// surface can attach to Gen `N` mid-reload. Lock order: `reload_lock` -> `state` (never
    /// reverse; `detach_reg` takes only `state`).
    reload_lock: Mutex<()>,
    state: Mutex<RuntimeModuleState>,
}

impl RuntimeModuleInner {
    fn detach_reg(&self, reg_id: u64) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.attached.retain(|e| e.reg_id != reg_id);
    }
}

/// RAII registration stored inside [`crate::state::RuntimeInner`] while a surface is attached to
/// a [`RuntimeModule`]. Dropping it unregisters the surface cleanly.
pub(crate) struct ModuleAttachmentGuard {
    module: Arc<RuntimeModuleInner>,
    reg_id: u64,
}

impl Drop for ModuleAttachmentGuard {
    fn drop(&mut self) {
        self.module.detach_reg(self.reg_id);
    }
}

/// Shared ref-counted handle to one loaded app module attached across any number of
/// [`SurfaceRuntime`] instances (`NvModuleHandle` at the C ABI boundary).
#[derive(Clone)]
pub struct RuntimeModule {
    inner: Arc<RuntimeModuleInner>,
}

impl RuntimeModule {
    /// Stages and `dlopen`s `path` **once** (generation 1) into a shared [`RuntimeModule`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(path: &Path) -> Result<Self, RuntimeError> {
        let module = NvAppModule::load_generation(path, crate::app_files::MODULE_STAGING_DIR, 1)
            .map_err(|e| crate::app_files::loader_error(e, path))?;
        Ok(Self::from_app_module(module))
    }

    /// Stages and `dlopen`s `path` **once** (unsupported on `wasm32`).
    #[cfg(target_arch = "wasm32")]
    pub fn load(_path: &Path) -> Result<Self, RuntimeError> {
        Err(RuntimeError::Unsupported("app files need a native filesystem"))
    }

    /// Wraps a statically linked or in-process `nv_get_interface` entry point as a shared
    /// [`RuntimeModule`].
    pub fn from_get_interface(get_iface: NvGetInterfaceFn) -> Self {
        Self::from_app_module(NvAppModule::from_get_interface(get_iface))
    }

    /// Wraps a pre-loaded [`NvAppModule`].
    pub fn from_app_module(module: NvAppModule) -> Self {
        let initial_loads = module.staged_loads();
        Self {
            inner: Arc::new(RuntimeModuleInner {
                reload_lock: Mutex::new(()),
                state: Mutex::new(RuntimeModuleState {
                    current: module,
                    total_staged_loads: initial_loads,
                    attached: Vec::new(),
                }),
            }),
        }
    }

    /// Returns a clone of the currently active [`NvAppModule`] generation.
    pub fn current_module(&self) -> NvAppModule {
        self.inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .current
            .clone()
    }

    /// Current reload generation (`1` on initial load, incremented on each successful reload).
    pub fn generation(&self) -> u64 {
        self.inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .current
            .generation()
    }

    /// Staged `cdylib` loads performed for the current generation (`1` for dylib loads, `0` for
    /// static `nv_get_interface`).
    pub fn current_gen_staged_loads(&self) -> u64 {
        self.inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .current
            .staged_loads()
    }

    /// Cumulative staged `cdylib` loads performed across this module's lifetime (1 per dylib
    /// generation).
    pub fn total_staged_loads(&self) -> u64 {
        self.inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .total_staged_loads
    }

    /// Number of currently live attached surfaces tracked for atomic multi-surface reload.
    pub fn attached_count(&self) -> usize {
        let mut st = self.inner.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.attached
            .retain(|e| e.core.upgrade().is_some_and(|c| !c.is_destroyed()));
        st.attached.len()
    }

    /// Attaches `runtime` to this shared module without staging or `dlopen`ing the library again,
    /// forwarding optional `surface_key` and binary `props_bytes` via `NV_IFACE_COMPONENT`.
    pub fn attach_surface(
        &self,
        runtime: &SurfaceRuntime,
        surface_key: &str,
        props_bytes: &[u8],
    ) -> Result<(), RuntimeError> {
        let _reload_guard = self
            .inner
            .reload_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        runtime.check_not_poisoned()?;
        runtime.check_owner_thread()?;
        // Verify the scene is not held (`SceneBusy`) before instantiating a new app handle.
        runtime.with_write(|_| Ok(()))?;

        let module = self.current_module();
        let mut adapter = CAbiAppAdapter::from_app_module(module, runtime.core.surface_id)?;
        apply_initial_surface_props(&mut adapter, surface_key, props_bytes);

        let reg_id = NEXT_ATTACH_REG_ID.fetch_add(1, Ordering::Relaxed);
        let guard = ModuleAttachmentGuard {
            module: Arc::clone(&self.inner),
            reg_id,
        };
        {
            let mut st = self.inner.state.lock().unwrap_or_else(PoisonError::into_inner);
            st.attached.push(AttachedSurface {
                reg_id,
                core: Arc::downgrade(&runtime.core),
                surface_id: runtime.core.surface_id,
                surface_key: surface_key.to_owned(),
                initial_props: props_bytes.to_vec(),
            });
        }

        // If `attach_app_with_module_guard` fails (e.g. `SceneBusy` race), `guard` drops and
        // automatically removes `reg_id` from `self.inner`.
        runtime.attach_app_with_module_guard(Box::new(adapter), Some(guard))
    }

    /// Transactionally reloads this module from `new_path` across every live attached surface:
    ///
    /// 1. Acquires `reload_lock` (serializing concurrent reloads and `attach_surface`).
    /// 2. Validates every live attached surface (`check_not_poisoned`, `check_owner_thread`, not
    ///    `SceneBusy`) and snapshots each surface's state (`NV_IFACE_DEV`) when `carry_state`.
    /// 3. Stages and `dlopen`s Gen `N+1` **once**.
    /// 4. Instantiates Gen `N+1` `CAbiAppAdapter`s for every attached surface (re-applying
    ///    `surface_key` / `initial_props` and restoring snapshots).
    /// 5. Two-phase lock: acquires every target surface's exclusive write lock + `WakeDeferGuard`
    ///    before mutating any surface. If any surface is `SceneBusy` or invalid, every lock drops
    ///    and **zero** Gen `N` surfaces are mutated.
    /// 6. Atomically commits Gen `N+1` across all locked surfaces, drops write locks, destroys all
    ///    Gen `N` handles outside locks, flushes wakes, and finally drops Gen `N`'s `NvAppModule`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn reload(&self, new_path: &Path, carry_state: bool) -> Result<u64, RuntimeError> {
        self.reload_with_remap(new_path, carry_state, &[])
    }

    /// Transactionally reloads this module from `new_path`, attaching optional encoded
    /// `PlaceRemap` bytes onto each captured `NVSS` state snapshot before restoring into Gen N+1.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn reload_with_remap(
        &self,
        new_path: &Path,
        carry_state: bool,
        place_remap: &[u8],
    ) -> Result<u64, RuntimeError> {
        let _reload_guard = self
            .inner
            .reload_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let next_gen = self.generation() + 1;
        let targets = self.snapshot_attached_targets(carry_state, place_remap)?;
        let new_module =
            NvAppModule::load_generation(new_path, crate::app_files::MODULE_STAGING_DIR, next_gen)
                .map_err(|e| crate::app_files::loader_error(e, new_path))?;
        self.commit_reload_module(new_module, targets)
    }

    /// Transactionally reloads this module from `new_path` (unsupported on `wasm32`).
    #[cfg(target_arch = "wasm32")]
    pub fn reload(&self, _new_path: &Path, _carry_state: bool) -> Result<u64, RuntimeError> {
        Err(RuntimeError::Unsupported("app files need a native filesystem"))
    }

    /// Transactionally reloads this module from `new_path` with place remapping (unsupported on `wasm32`).
    #[cfg(target_arch = "wasm32")]
    pub fn reload_with_remap(
        &self,
        _new_path: &Path,
        _carry_state: bool,
        _place_remap: &[u8],
    ) -> Result<u64, RuntimeError> {
        Err(RuntimeError::Unsupported("app files need a native filesystem"))
    }

    /// Transactional multi-surface reload using an in-process / statically linked
    /// `nv_get_interface` entry point (useful for static swaps and unit tests on all targets).
    pub fn reload_from_interface(
        &self,
        get_iface: NvGetInterfaceFn,
        carry_state: bool,
    ) -> Result<u64, RuntimeError> {
        self.reload_from_interface_with_remap(get_iface, carry_state, &[])
    }

    /// Like [`Self::reload_from_interface`], attaching optional encoded `PlaceRemap` bytes onto
    /// each captured `NVSS` snapshot before restoring into Gen N+1.
    pub fn reload_from_interface_with_remap(
        &self,
        get_iface: NvGetInterfaceFn,
        carry_state: bool,
        place_remap: &[u8],
    ) -> Result<u64, RuntimeError> {
        let _reload_guard = self
            .inner
            .reload_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let next_gen = self.generation() + 1;
        let targets = self.snapshot_attached_targets(carry_state, place_remap)?;
        let new_module = NvAppModule::from_get_interface_generation(get_iface, next_gen);
        self.commit_reload_module(new_module, targets)
    }

    fn snapshot_attached_targets(
        &self,
        carry_state: bool,
        place_remap: &[u8],
    ) -> Result<Vec<ReloadTarget>, RuntimeError> {
        let entries: Vec<(Arc<SurfaceRuntimeCore>, SurfaceId, String, Vec<u8>)> = {
            let mut st = self.inner.state.lock().unwrap_or_else(PoisonError::into_inner);
            let mut live = Vec::with_capacity(st.attached.len());
            st.attached.retain(|e| {
                let Some(core) = e.core.upgrade() else {
                    return false;
                };
                if core.is_destroyed() {
                    return false;
                }
                live.push((
                    core,
                    e.surface_id,
                    e.surface_key.clone(),
                    e.initial_props.clone(),
                ));
                true
            });
            live
        };

        let mut targets = Vec::with_capacity(entries.len());
        for (core, surface_id, surface_key, initial_props) in entries {
            core.check_not_poisoned()?;
            core.check_owner_thread()?;
            // Validate lock availability and capture optional snapshot before staging Gen N+1.
            let saved_state = core.with_write(|inner| {
                if !carry_state {
                    return Ok(None);
                }
                Ok(inner
                    .app
                    .as_deref_mut()
                    .and_then(|app| app.snapshot_state().ok())
                    .filter(|bytes| !bytes.is_empty())
                    .map(|bytes| {
                        nativeview_abi::attach_place_remap(bytes, place_remap)
                            .unwrap_or_else(|| bytes.to_vec())
                    }))
            })?;
            targets.push(ReloadTarget {
                core,
                surface_id,
                surface_key,
                initial_props,
                saved_state,
            });
        }
        Ok(targets)
    }

    fn commit_reload_module(
        &self,
        new_module: NvAppModule,
        targets: Vec<ReloadTarget>,
    ) -> Result<u64, RuntimeError> {
        let next_gen = new_module.generation();
        // Phase 3: construct every Gen N+1 adapter BEFORE acquiring commit locks or mutating Gen N.
        let mut cores: Vec<Arc<SurfaceRuntimeCore>> = Vec::with_capacity(targets.len());
        let mut apps: Vec<Option<Box<dyn RuntimeApp>>> = Vec::with_capacity(targets.len());
        for target in targets {
            if target.core.is_destroyed() {
                continue;
            }
            let mut adapter =
                CAbiAppAdapter::from_app_module(new_module.clone(), target.surface_id)?;
            apply_initial_surface_props(&mut adapter, &target.surface_key, &target.initial_props);
            if let Some(state) = target.saved_state.as_deref() {
                let _ = adapter.restore_state(state);
            }
            cores.push(target.core);
            apps.push(Some(Box::new(adapter)));
        }

        // Phase 4 (2PL) & Phase 5 (infallible commit): acquire every target surface's non-blocking
        // exclusive write guard + `WakeDeferGuard` BEFORE committing `st.current` or mutating any
        // surface. If any surface is `SceneBusy` or poisoned, every guard drops and zero Gen N
        // surfaces are mutated.
        // Declared before `pending_teardown` so it drops after it on EVERY exit path, including an
        // early `?` after the commit point: Gen N app handles must never outlive their `dlclose`.
        let mut _retired_module = None;
        let mut pending_teardown = Vec::with_capacity(cores.len());
        {
            let mut locked_indices = Vec::with_capacity(cores.len());
            let mut write_guards = Vec::with_capacity(cores.len());
            let mut wake_defers = Vec::with_capacity(cores.len());
            for (idx, core) in cores.iter().enumerate() {
                if core.is_destroyed() {
                    continue;
                }
                core.check_not_poisoned()?;
                core.check_owner_thread()?;
                write_guards.push(core.lock.write_guard().ok_or(RuntimeError::SceneBusy)?);
                wake_defers.push(core.wake.defer_guard());
                locked_indices.push(idx);
            }

            {
                let mut st = self.inner.state.lock().unwrap_or_else(PoisonError::into_inner);
                st.total_staged_loads += new_module.staged_loads();
                _retired_module = Some(std::mem::replace(&mut st.current, new_module));
            }

            for (idx, wake_defer) in locked_indices.into_iter().zip(wake_defers) {
                let Some(new_app) = apps[idx].take() else {
                    continue;
                };
                // SAFETY: `write_guards` holds exclusive write access on `core.owner_thread`.
                let (swapped, _none) =
                    unsafe { cores[idx].swap_app_under_write_lock(new_app, None) }?;
                pending_teardown.push((Arc::clone(&cores[idx]), swapped, wake_defer));
            }
            drop(write_guards);
        }

        // Phase 6: tear down every Gen N app handle & direct binding strictly outside write locks
        // and strictly BEFORE `_retired_module` drops (`dlclose` with `dynamic-loader`) at scope end.
        for (core, swapped, wake_defer) in pending_teardown {
            core.finish_swapped_app_teardown(swapped, wake_defer);
        }

        Ok(next_gen)
    }
}

struct ReloadTarget {
    core: Arc<SurfaceRuntimeCore>,
    surface_id: SurfaceId,
    surface_key: String,
    initial_props: Vec<u8>,
    saved_state: Option<Vec<u8>>,
}

/// Applies non-empty `surface_key` and/or `initial_props` via `NV_IFACE_COMPONENT::set_props`
/// (best-effort; apps without `NV_IFACE_COMPONENT` simply ignore it).
fn apply_initial_surface_props(app: &mut dyn RuntimeApp, surface_key: &str, props_bytes: &[u8]) {
    if surface_key.is_empty() && props_bytes.is_empty() {
        return;
    }
    let mut entries = [
        NvMapEntry {
            key: NvStrSlice::EMPTY,
            value: NvValue::null(),
        },
        NvMapEntry {
            key: NvStrSlice::EMPTY,
            value: NvValue::null(),
        },
    ];
    let mut count = 0usize;
    if !surface_key.is_empty() {
        entries[count] = NvMapEntry {
            key: NvStrSlice::from_str(SURFACE_KEY_PROP),
            value: NvValue::from_str(surface_key),
        };
        count += 1;
    }
    if !props_bytes.is_empty() {
        entries[count] = NvMapEntry {
            key: NvStrSlice::from_str(INITIAL_PROPS_PROP),
            value: NvValue::from_bytes(props_bytes),
        };
        count += 1;
    }
    // SAFETY: `entries[..count]` holds valid UTF-8 keys and valid borrowed `str`/`bytes` slices
    // for the synchronous duration of `app.set_props`.
    let _ = app.set_props(unsafe { NvPropsRef::from_slice(&entries[..count]) });
}

impl SurfaceRuntime {
    /// Returns the [`SurfaceId`] owned by this runtime.
    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.core.surface_id
    }

    /// Returns `true` if this surface was created with `SurfacePresentation::Headless`
    /// (`NV_RUNTIME_FLAG_HEADLESS`), allocating zero layout engine / scene resources.
    pub fn is_headless(&self) -> bool {
        if self.core.poisoned.load(Ordering::Acquire) || self.core.is_destroyed() {
            return false;
        }
        let Some(_guard) = self.core.lock.read_guard() else {
            return false;
        };
        // SAFETY: Reader lock held for `_guard`'s lifetime; `headless` is immutable after creation.
        unsafe { &*self.core.inner.get() }.state.headless
    }
}
