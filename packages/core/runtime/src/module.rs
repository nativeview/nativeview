//! Shared multi-surface module handle ([`RuntimeModule`]) and atomic transactional reload across
//! every attached [`SurfaceRuntime`].
//!
//! Loading an app `cdylib` through [`RuntimeModule::load`] stages and `dlopen`s it **once per
//! reload generation** (`staged_loads == 1`), sharing the exact same mapped library (and thus Rust
//! `static`s / `SharedAtom<T>`s) across all attached surfaces (`[INV:multi-surface-shared-dylib]`).

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use nve_abi::{NveGetInterfaceFn, NveMapEntry, NvePropsRef, NveStrSlice, NveValue, SurfaceId};
use nve_engine::NveAppModule;

use crate::app::{CAbiAppAdapter, RuntimeApp};
use crate::builder::RuntimeError;
use crate::direct::unbind_and_drop_app_with_direct;
use crate::surface::SurfaceRuntime;

/// Canonical host-prop key carrying the logical surface key (`"controller"`, `"popover"`, …)
/// passed to `attach_module`.
pub const SURFACE_KEY_PROP: &str = "surface_key";

/// Canonical host-prop key carrying opaque initial binary props passed to `attach_module`.
pub const INITIAL_PROPS_PROP: &str = "initial_props";

static NEXT_ATTACH_REG_ID: AtomicU64 = AtomicU64::new(1);

struct AttachedSurface {
    reg_id: u64,
    /// Valid strictly while the corresponding [`ModuleAttachmentGuard`] lives inside that
    /// `SurfaceRuntime` (removed on detach, re-attach, or `SurfaceRuntime::drop`).
    runtime: *const SurfaceRuntime,
    surface_id: SurfaceId,
    surface_key: String,
    initial_props: Vec<u8>,
}

// SAFETY: `AttachedSurface` is only dereferenced on the surface's owner thread (checked via
// `SurfaceRuntime::check_owner_thread()` before any access) while `ModuleAttachmentGuard` guarantees
// the `SurfaceRuntime` is still alive.
unsafe impl Send for AttachedSurface {}

struct RuntimeModuleState {
    current: NveAppModule,
    total_staged_loads: u64,
    attached: Vec<AttachedSurface>,
}

pub(crate) struct RuntimeModuleInner {
    state: Mutex<RuntimeModuleState>,
}

impl RuntimeModuleInner {
    fn detach_reg(&self, reg_id: u64) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.attached.retain(|e| e.reg_id != reg_id);
    }
}

/// RAII registration stored inside [`crate::state::RuntimeInner`] while a surface is attached to
/// a [`RuntimeModule`]. Dropping it unregisters the surface before the `SurfaceRuntime` can be
/// destroyed or replaced, eliminating dangling pointers during [`RuntimeModule::reload`].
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
/// [`SurfaceRuntime`] instances (`NveModuleHandle` at the C ABI boundary).
#[derive(Clone)]
pub struct RuntimeModule {
    inner: Arc<RuntimeModuleInner>,
}

impl RuntimeModule {
    /// Stages and `dlopen`s `path` **once** (generation 1) into a shared [`RuntimeModule`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(path: &Path) -> Result<Self, RuntimeError> {
        let module = NveAppModule::load_generation(path, crate::app_files::MODULE_STAGING_DIR, 1)
            .map_err(|e| crate::app_files::loader_error(e, path))?;
        Ok(Self::from_app_module(module))
    }

    #[cfg(target_arch = "wasm32")]
    pub fn load(_path: &Path) -> Result<Self, RuntimeError> {
        Err(RuntimeError::Unsupported("app files need a native filesystem"))
    }

    /// Wraps a statically linked or in-process `nve_get_interface` entry point as a shared
    /// [`RuntimeModule`].
    pub fn from_get_interface(get_iface: NveGetInterfaceFn) -> Self {
        Self::from_app_module(NveAppModule::from_get_interface(get_iface))
    }

    /// Wraps a pre-loaded [`NveAppModule`].
    pub fn from_app_module(module: NveAppModule) -> Self {
        let initial_loads = module.staged_loads();
        Self {
            inner: Arc::new(RuntimeModuleInner {
                state: Mutex::new(RuntimeModuleState {
                    current: module,
                    total_staged_loads: initial_loads,
                    attached: Vec::new(),
                }),
            }),
        }
    }

    /// Returns a clone of the currently active [`NveAppModule`] generation.
    pub fn current_module(&self) -> NveAppModule {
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
    /// static `nve_get_interface`).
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
        self.inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .attached
            .len()
    }

    /// Attaches `runtime` to this shared module without staging or `dlopen`ing the library again,
    /// forwarding optional `surface_key` and binary `props_bytes` via `NVE_IFACE_COMPONENT`.
    pub fn attach_surface(
        &self,
        runtime: &SurfaceRuntime,
        surface_key: &str,
        props_bytes: &[u8],
    ) -> Result<(), RuntimeError> {
        runtime.check_not_poisoned()?;
        runtime.check_owner_thread()?;
        // Verify the scene is not held (`SceneBusy`) before instantiating a new app handle.
        runtime.with_write(|_| Ok(()))?;

        let module = self.current_module();
        let mut adapter = CAbiAppAdapter::from_app_module(module, runtime.surface_id)?;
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
                runtime: std::ptr::from_ref(runtime),
                surface_id: runtime.surface_id,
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
    /// 1. Validates every attached surface (`check_not_poisoned`, `check_owner_thread`, not
    ///    `SceneBusy`) and snapshots each surface's state (`NVE_IFACE_DEV`) when `carry_state`.
    /// 2. Stages and `dlopen`s Gen `N+1` **once**.
    /// 3. Instantiates Gen `N+1` `CAbiAppAdapter`s for every attached surface (re-applying
    ///    `surface_key` / `initial_props` and restoring snapshots).
    /// 4. Atomically swaps every surface to Gen `N+1` with incremented `reload_gen` `SurfaceToken`s
    ///    (auto-replaying retained `DirectEventHub` events).
    /// 5. Unbinds and destroys all Gen `N` handles outside locks, then drops the Gen `N`
    ///    `NveAppModule` (`dlclose` + staged-copy cleanup once refcount reaches 0).
    ///
    /// Any failure in steps 1–3 leaves every Gen `N` surface completely untouched.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn reload(&self, new_path: &Path, carry_state: bool) -> Result<u64, RuntimeError> {
        let next_gen = self.generation() + 1;
        let targets = self.snapshot_attached_targets(carry_state)?;
        let new_module =
            NveAppModule::load_generation(new_path, crate::app_files::MODULE_STAGING_DIR, next_gen)
                .map_err(|e| crate::app_files::loader_error(e, new_path))?;
        self.commit_reload_module(new_module, targets)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn reload(&self, _new_path: &Path, _carry_state: bool) -> Result<u64, RuntimeError> {
        Err(RuntimeError::Unsupported("app files need a native filesystem"))
    }

    /// Transactional multi-surface reload using an in-process / statically linked
    /// `nve_get_interface` entry point (useful for static swaps and unit tests on all targets).
    pub fn reload_from_interface(
        &self,
        get_iface: NveGetInterfaceFn,
        carry_state: bool,
    ) -> Result<u64, RuntimeError> {
        let next_gen = self.generation() + 1;
        let targets = self.snapshot_attached_targets(carry_state)?;
        let new_module = NveAppModule::from_get_interface_generation(get_iface, next_gen);
        self.commit_reload_module(new_module, targets)
    }

    fn snapshot_attached_targets(
        &self,
        carry_state: bool,
    ) -> Result<Vec<ReloadTarget>, RuntimeError> {
        let entries: Vec<(*const SurfaceRuntime, SurfaceId, String, Vec<u8>)> = {
            let st = self.inner.state.lock().unwrap_or_else(PoisonError::into_inner);
            st.attached
                .iter()
                .map(|e| {
                    (
                        e.runtime,
                        e.surface_id,
                        e.surface_key.clone(),
                        e.initial_props.clone(),
                    )
                })
                .collect()
        };

        let mut targets = Vec::with_capacity(entries.len());
        for (rt_ptr, surface_id, surface_key, initial_props) in entries {
            // SAFETY: Every pointer in `attached` belongs to a live `SurfaceRuntime` on the
            // owner thread (guaranteed by `ModuleAttachmentGuard`).
            let rt = unsafe { &*rt_ptr };
            rt.check_not_poisoned()?;
            rt.check_owner_thread()?;
            // Validate lock availability and capture optional snapshot before staging Gen N+1.
            let saved_state = rt.with_write(|inner| {
                if !carry_state {
                    return Ok(None);
                }
                Ok(inner
                    .app
                    .as_deref_mut()
                    .and_then(|app| app.snapshot_state().ok())
                    .filter(|bytes| !bytes.is_empty())
                    .map(<[u8]>::to_vec))
            })?;
            targets.push(ReloadTarget {
                runtime: rt_ptr,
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
        new_module: NveAppModule,
        targets: Vec<ReloadTarget>,
    ) -> Result<u64, RuntimeError> {
        let next_gen = new_module.generation();
        // Phase 3: construct every Gen N+1 adapter BEFORE mutating any Gen N surface.
        let mut prepared: Vec<(*const SurfaceRuntime, Box<dyn RuntimeApp>)> =
            Vec::with_capacity(targets.len());
        for target in targets {
            let mut adapter = CAbiAppAdapter::from_app_module(new_module.clone(), target.surface_id)?;
            apply_initial_surface_props(&mut adapter, &target.surface_key, &target.initial_props);
            if let Some(state) = target.saved_state.as_deref() {
                let _ = adapter.restore_state(state);
            }
            prepared.push((target.runtime, Box::new(adapter)));
        }

        // Phase 4: update active module handle (keeping `old_module` alive until every Gen N
        // surface handle has been destroyed).
        let old_module = {
            let mut st = self.inner.state.lock().unwrap_or_else(PoisonError::into_inner);
            st.total_staged_loads += new_module.staged_loads();
            std::mem::replace(&mut st.current, new_module)
        };

        // Phase 5: swap every attached surface to Gen N+1 (retaining `module_attachment`),
        // collecting all Gen N handles + bindings for post-swap teardown.
        let mut old_handles = Vec::with_capacity(prepared.len());
        let mut first_err: Option<RuntimeError> = None;
        for (rt_ptr, new_app) in prepared {
            // SAFETY: `rt_ptr` is live on the owner thread and pinned by `ModuleAttachmentGuard`.
            let rt = unsafe { &*rt_ptr };
            match rt.swap_app_for_module_reload(new_app) {
                Ok(swapped) => old_handles.push((rt_ptr, swapped)),
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }

        // Phase 6: deactivate Gen N direct bindings & destroy all Gen N app handles strictly
        // BEFORE dropping `old_module` (so `dlclose` runs only after every Gen N handle is gone).
        for (rt_ptr, swapped) in old_handles {
            // SAFETY: `rt_ptr` is live on the owner thread.
            let rt = unsafe { &*rt_ptr };
            unbind_and_drop_app_with_direct(
                swapped.old_app,
                swapped.old_binding,
                swapped.old_direct,
                &rt.host_router,
            );
            if let Some(mut pair) = swapped.old_pair {
                pair.shutdown();
                rt.pair_connected.store(false, Ordering::Release);
                let _ = rt.wake.take_pending();
            }
            if swapped.should_wake {
                rt.wake.trigger();
            }
            if swapped.was_non_empty {
                rt.intrinsic_size.notify();
            }
        }
        drop(old_module);

        if let Some(err) = first_err {
            return Err(err);
        }
        Ok(next_gen)
    }
}

struct ReloadTarget {
    runtime: *const SurfaceRuntime,
    surface_id: SurfaceId,
    surface_key: String,
    initial_props: Vec<u8>,
    saved_state: Option<Vec<u8>>,
}

/// Applies non-empty `surface_key` and/or `initial_props` via `NVE_IFACE_COMPONENT::set_props`
/// (best-effort; apps without `NVE_IFACE_COMPONENT` simply ignore it).
fn apply_initial_surface_props(app: &mut dyn RuntimeApp, surface_key: &str, props_bytes: &[u8]) {
    if surface_key.is_empty() && props_bytes.is_empty() {
        return;
    }
    let mut entries = [
        NveMapEntry {
            key: NveStrSlice::EMPTY,
            value: NveValue::null(),
        },
        NveMapEntry {
            key: NveStrSlice::EMPTY,
            value: NveValue::null(),
        },
    ];
    let mut count = 0usize;
    if !surface_key.is_empty() {
        entries[count] = NveMapEntry {
            key: NveStrSlice::from_str(SURFACE_KEY_PROP),
            value: NveValue::from_str(surface_key),
        };
        count += 1;
    }
    if !props_bytes.is_empty() {
        entries[count] = NveMapEntry {
            key: NveStrSlice::from_str(INITIAL_PROPS_PROP),
            value: NveValue::from_bytes(props_bytes),
        };
        count += 1;
    }
    // SAFETY: `entries[..count]` holds valid UTF-8 keys and valid borrowed `str`/`bytes` slices
    // for the synchronous duration of `app.set_props`.
    let _ = app.set_props(unsafe { NvePropsRef::from_slice(&entries[..count]) });
}

impl SurfaceRuntime {
    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    /// Returns `true` if this surface was created with `SurfacePresentation::Headless`
    /// (`NVE_RUNTIME_FLAG_HEADLESS`), allocating zero layout engine / scene resources.
    pub fn is_headless(&self) -> bool {
        if self.poisoned.load(Ordering::Acquire) {
            return false;
        }
        let Some(_guard) = self.lock.read_guard() else {
            return false;
        };
        // SAFETY: Reader lock held for `_guard`'s lifetime; `headless` is immutable after creation.
        unsafe { &*self.inner.get() }.state.headless
    }
}
