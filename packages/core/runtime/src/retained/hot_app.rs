//! Shared managed hot-dylib app lifecycle ([`ManagedHotApp`]) reused across retained hosts
//! (`skia-desktop`, `tui-app`).
//!
//! Owns a live [`HotAppInstance`] together with its mount props, preserved serialized state
//! snapshots, [`HostBindingState`] (`NV_IFACE_HOST = 5`, `NV_IFACE_DIRECT_HOST = 6`, and
//! `NvSurfaceApi::set_wake_callback`), and [`SharedTickHooks`] (`NV_IFACE_TICK_HOOKS = 10`).
//! Guarantees strict unbind-before-destroy ordering and panic-safe transactional reloads.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{
    FrameId, HostServiceId, KeyOutcome, NvDirectHostEnv, NvHostCallbacks, NvIntrinsicSize,
    NvMapEntry,
    NvSizeConstraints, SurfaceId, SurfaceToken, ValidatedEvents,
};
use nativeview_engine::loader::{HotAppInstance, LoaderError};
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_engine::{NvAppModule, SharedTickHooks, TickDemand};

use crate::direct::DirectSurfaceBinding;
use crate::retained::bindings::{with_mount_prop_entries, HostBindingState};
use crate::retained::services::{CoreHostServices, SlotHostBinding};

fn apply_surface_mount_props(
    inst: &mut HotAppInstance,
    surface_key: &str,
    initial_props: &[u8],
    launch_props: &[(String, String)],
) {
    let _ = with_mount_prop_entries(surface_key, initial_props, launch_props, |entries| {
        inst.set_props(entries)
    });
}

fn bind_hot_interfaces(
    inst: &mut HotAppInstance,
    cb: Option<NvHostCallbacks>,
    env: Option<NvDirectHostEnv>,
) -> bool {
    match (cb, env) {
        (None, None) => inst.bind_direct_host(None) | inst.bind_host(None),
        (cb, env) => {
            let host = cb.is_some_and(|c| inst.bind_host(Some(c)));
            let direct = env.is_some_and(|e| inst.bind_direct_host(Some(e)));
            host | direct
        }
    }
}

/// Panic-safe holder for a reload candidate and its freshly allocated bindings.
///
/// Field order is load-bearing: `inst` MUST drop strictly before `slot`, `direct`, and `wake`
/// so an unwind while preparing a candidate unbinds and destroys the candidate before freeing
/// its binding contexts.
struct CandidateGuard {
    inst: Option<HotAppInstance>,
    slot: Option<Arc<SlotHostBinding>>,
    direct: Option<DirectSurfaceBinding>,
    wake: Option<Arc<CoreHostServices>>,
    services: Option<Arc<CoreHostServices>>,
}

impl Drop for CandidateGuard {
    fn drop(&mut self) {
        if let Some(ref db) = self.direct {
            db.deactivate_and_invalidate();
        }
        if let Some(mut inst) = self.inst.take() {
            if self.wake.is_some() {
                // SAFETY: Clearing the candidate wake callback before dropping `self.wake`.
                unsafe {
                    let _ = inst.set_wake_callback(None, std::ptr::null_mut());
                }
            }
            if self.direct.is_some() {
                let _ = inst.bind_direct_host(None);
            }
            if self.slot.is_some() {
                let _ = inst.bind_host(None);
            }
            drop(inst);
        }
        self.wake = None;
        HostBindingState::discard_pair(
            self.services.as_ref(),
            self.slot.take(),
            self.direct.take(),
        );
    }
}

/// Owns a live hot-swappable `cdylib` [`HotAppInstance`] and manages its mount props, preserved
/// state snapshots, [`CoreHostServices`] / Direct-FFI / wake bindings, and [`SharedTickHooks`]
/// across Tier-2 reloads and teardown.
pub struct ManagedHotApp {
    // Field order is load-bearing: `instance` MUST drop strictly before `bindings` so the loaded
    // cdylib never observes dangling `host_ctx`, `env_ctx`, or wake `ctx` pointers during destroy.
    instance: Option<HotAppInstance>,
    surface_id: SurfaceId,
    surface_key: String,
    initial_props: Vec<u8>,
    launch_props: Vec<(String, String)>,
    generation: u64,
    last_saved_state: Vec<u8>,
    bindings: HostBindingState,
    tick_hooks: Option<SharedTickHooks>,
}

impl ManagedHotApp {
    fn from_instance(
        mut instance: HotAppInstance,
        surface_id: SurfaceId,
        surface_key: &str,
        initial_props: &[u8],
        launch_props: &[(String, String)],
        prior_state: Option<&[u8]>,
    ) -> Self {
        apply_surface_mount_props(&mut instance, surface_key, initial_props, launch_props);
        let generation = instance.generation();
        Self {
            instance: Some(instance),
            surface_id,
            surface_key: surface_key.to_owned(),
            initial_props: initial_props.to_vec(),
            launch_props: launch_props.to_vec(),
            generation,
            last_saved_state: prior_state.map(<[u8]>::to_vec).unwrap_or_default(),
            bindings: HostBindingState::default(),
            tick_hooks: None,
        }
    }

    /// Loads a `cdylib` app from `dylib_path` for `surface_id` with empty initial state.
    pub fn load(dylib_path: &Path, surface_id: SurfaceId) -> Result<Self, LoaderError> {
        Self::load_with_state(dylib_path, surface_id, None)
    }

    /// Loads a `cdylib` app from `dylib_path`, optionally restoring a serialized `prior_state`
    /// snapshot.
    pub fn load_with_state(
        dylib_path: &Path,
        surface_id: SurfaceId,
        prior_state: Option<&[u8]>,
    ) -> Result<Self, LoaderError> {
        Self::load_with_props(dylib_path, surface_id, prior_state, &[])
    }

    /// Loads a `cdylib` app from `dylib_path`, optionally restoring `prior_state` and forwarding
    /// `launch_props` via `NV_IFACE_COMPONENT::set_props`.
    pub fn load_with_props(
        dylib_path: &Path,
        surface_id: SurfaceId,
        prior_state: Option<&[u8]>,
        launch_props: &[(String, String)],
    ) -> Result<Self, LoaderError> {
        let instance = HotAppInstance::load(dylib_path, surface_id, 1, prior_state)?;
        Ok(Self::from_instance(
            instance,
            surface_id,
            "",
            &[],
            launch_props,
            prior_state,
        ))
    }

    /// Instantiates a surface backed by one shared [`NvAppModule`] without staging or `dlopen`ing
    /// the library again (`[INV:multi-surface-shared-dylib]`).
    pub fn from_module(
        module: &NvAppModule,
        surface_id: SurfaceId,
        surface_key: &str,
        initial_props: &[u8],
    ) -> Result<Self, LoaderError> {
        Self::from_module_with_props(module, surface_id, surface_key, initial_props, &[])
    }

    /// Instantiates a surface backed by one shared [`NvAppModule`] and forwards `launch_props`
    /// (e.g. `--prop`, `--demo`, `--theme`, `--chrome`) via `set_props`.
    pub fn from_module_with_props(
        module: &NvAppModule,
        surface_id: SurfaceId,
        surface_key: &str,
        initial_props: &[u8],
        launch_props: &[(String, String)],
    ) -> Result<Self, LoaderError> {
        let instance = HotAppInstance::from_module(module, surface_id, None)?;
        Ok(Self::from_instance(
            instance,
            surface_id,
            surface_key,
            initial_props,
            launch_props,
            None,
        ))
    }

    /// Returns the [`SurfaceId`] currently assigned to this managed instance.
    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    /// Returns the monotonic generation counter of the loaded module.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Borrows the currently attached [`SharedTickHooks`] registry, if any.
    #[inline]
    pub fn tick_hooks(&self) -> Option<&SharedTickHooks> {
        self.tick_hooks.as_ref()
    }

    /// Returns `true` when the loaded module exports `NV_IFACE_HOST = 5`.
    #[inline]
    pub fn has_host_interface(&self) -> bool {
        self.instance
            .as_ref()
            .is_some_and(HotAppInstance::has_host_interface)
    }

    /// Returns `true` when the loaded module exports `NV_IFACE_DIRECT_HOST = 6`.
    #[inline]
    pub fn has_direct_host_interface(&self) -> bool {
        self.instance
            .as_ref()
            .is_some_and(HotAppInstance::has_direct_host_interface)
    }

    /// Returns `true` when a [`DirectSurfaceBinding`] is actively bound on this instance.
    #[inline]
    pub fn has_direct_binding(&self) -> bool {
        self.bindings.has_direct()
    }

    /// Returns the active legacy host-slot owner tag (`0` when unbound).
    #[inline]
    pub fn host_owner_tag(&self) -> u64 {
        self.bindings.owner_tag()
    }

    /// Returns the active Direct-First [`SurfaceToken`] ([`SurfaceToken::NULL`] when unbound).
    #[inline]
    pub fn direct_surface_token(&self) -> SurfaceToken {
        self.bindings.surface_token()
    }

    /// Renders `frame_id` and returns the borrowed `NV02` wire frame slice (empty when clean).
    #[inline]
    pub fn render(&mut self, frame_id: FrameId) -> &[u8] {
        match self.instance.as_mut() {
            Some(inst) => inst.render(frame_id),
            None => &[],
        }
    }

    /// Dispatches a validated zero-copy event batch to the loaded module.
    #[inline]
    pub fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.instance
            .as_mut()
            .is_some_and(|inst| inst.dispatch_events(events))
    }

    /// Takes the close request latched by the most recent [`Self::dispatch_events`].
    #[inline]
    pub fn take_close_request(&mut self) -> bool {
        self.instance
            .as_mut()
            .is_some_and(HotAppInstance::take_close_request)
    }

    /// Takes the [`KeyOutcome`] latched by the most recent [`Self::dispatch_events`].
    #[inline]
    pub fn take_key_outcome(&mut self) -> KeyOutcome {
        self.instance
            .as_mut()
            .map_or(KeyOutcome::Consumed, HotAppInstance::take_key_outcome)
    }

    /// Takes whether the app prevented a paste or the wheel in the most recent
    /// [`Self::dispatch_events`].
    #[inline]
    pub fn take_default_prevented(&mut self) -> bool {
        self.instance
            .as_mut()
            .is_some_and(HotAppInstance::take_default_prevented)
    }

    /// Drains W3C pointer capture requests from the most recent [`Self::dispatch_events`].
    #[inline]
    pub fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(PointerCaptureRequest),
    ) {
        if let Some(inst) = self.instance.as_mut() {
            inst.drain_pointer_capture_requests(sink);
        }
    }

    /// Polls ready async work via optional `NvSurfaceApi::poll_work`.
    #[inline]
    pub fn poll_work(&mut self) -> bool {
        self.instance.as_mut().is_some_and(HotAppInstance::poll_work)
    }

    /// Runs the app's frame-clock work due at `now_ms` via optional `NvFrameApi::tick`.
    #[inline]
    pub fn tick(&mut self, now_ms: u64) -> bool {
        self.instance.as_mut().is_some_and(|inst| inst.tick(now_ms))
    }

    /// Queries the app's next frame-clock tick demand at `now_ms`.
    #[inline]
    pub fn tick_demand(&self, now_ms: u64) -> TickDemand {
        self.instance
            .as_ref()
            .map_or(TickDemand::Idle, |inst| inst.tick_demand(now_ms))
    }

    /// Queries the surface's intrinsic size under `constraints` via optional `NvLayoutApi::measure`.
    #[inline]
    pub fn measure(&mut self, constraints: NvSizeConstraints) -> Option<NvIntrinsicSize> {
        self.instance
            .as_mut()
            .and_then(|inst| inst.measure(constraints))
    }

    /// Forwards a binary Tier-1 `NV_HOT_PATCH` payload to `NvDevApi::apply_hot_patch`.
    #[inline]
    pub fn apply_hot_patch(&mut self, patch: &[u8]) -> bool {
        self.instance
            .as_mut()
            .is_some_and(|inst| inst.apply_hot_patch(patch))
    }

    /// Asks the app a question of a developer tool via optional `NvInspectApi::inspect`.
    pub fn inspect(&self, query: &[u8]) -> Vec<u8> {
        self.instance.as_ref().map_or_else(Vec::new, |inst| inst.inspect(query))
    }

    /// Binds (or unbinds when `hooks` is `None`) the host's [`SharedTickHooks`] registry and
    /// remembers it for automatic re-installation across reloads.
    pub fn bind_tick_hooks(&mut self, hooks: Option<SharedTickHooks>) -> bool {
        self.tick_hooks = hooks.clone();
        self.instance
            .as_mut()
            .is_some_and(|inst| inst.bind_tick_hooks(hooks))
    }

    /// Binds (or detaches when `services` is `None`) `NV_IFACE_HOST = 5`,
    /// `NV_IFACE_DIRECT_HOST = 6`, and `NvSurfaceApi::set_wake_callback` on the live instance.
    ///
    /// Allocates only the interfaces actually exported by the loaded module while retaining
    /// `services` for wake callbacks and future reloads. Callers expecting newly seeded retained
    /// direct events delivered immediately should follow with [`Self::drain_direct_host_events`].
    pub fn bind_host_services(&mut self, services: Option<Arc<CoreHostServices>>) -> bool {
        let attaching = services.is_some();
        if let Some(inst) = self.instance.as_mut() {
            self.bindings.clear_wake(|cb, ctx| {
                // SAFETY: Clearing wake callback before rebinding or dropping `wake_ctx`.
                unsafe {
                    let _ = inst.set_wake_callback(cb, ctx);
                }
            });
        } else {
            self.bindings.clear_wake(|_, _| {});
        }
        let (need_slot, need_direct) = self.instance.as_ref().map_or((false, false), |i| {
            (i.has_host_interface(), i.has_direct_host_interface())
        });
        let bound = self.bindings.bind_with_caps(
            self.surface_id,
            services,
            need_slot,
            need_direct,
            self.instance.as_mut(),
            bind_hot_interfaces,
        );
        if attaching && let Some(inst) = self.instance.as_mut() {
            // SAFETY: `self.bindings` outlives `self.instance` (enforced by field order and
            // `Drop`), and `clear_wake` runs before any rebind, reload, or teardown.
            self.bindings
                .install_wake(|cb, ctx| unsafe { inst.set_wake_callback(cb, ctx) });
        }
        bound
    }

    /// Updates the running surface's props. Reloads re-apply only the mount props given at load.
    #[inline]
    pub fn set_props(&mut self, entries: &[NvMapEntry]) -> bool {
        self.instance
            .as_mut()
            .is_some_and(|inst| inst.set_props(entries))
    }

    /// Dispatches a canonical `NvHostEventBatch` (`NVHB` v1) buffer to `NvHostApi`.
    #[inline]
    pub fn dispatch_host_batch(&mut self, batch: &[u8]) -> bool {
        self.instance
            .as_mut()
            .is_some_and(|inst| inst.dispatch_host_events(batch))
    }

    /// Dispatches one Direct-FFI push event directly into `NvDirectHostApi`.
    #[inline]
    pub fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        self.instance.as_mut().is_some_and(|inst| {
            inst.dispatch_direct_event(service_id, event_id, flags, payload)
        })
    }

    /// Drains queued Direct-FFI completions and push events into the loaded module.
    #[inline]
    pub fn drain_direct_host_events(&mut self) -> bool {
        self.bindings.drain_direct(
            self.instance.as_mut(),
            HotAppInstance::dispatch_direct_completion,
            HotAppInstance::dispatch_direct_event,
        )
    }

    /// Transactionally reloads from `new_dylib_path` for `surface_id`, preserving state snapshots,
    /// mount props, host/direct/wake bindings, and [`SharedTickHooks`], and ensuring the loaded
    /// generation is at least `min_generation` (and strictly greater than the previous generation).
    ///
    /// Optional encoded `PlaceRemap` bytes are attached onto the captured `NVSS` state snapshot
    /// **only** when `base_generation != 0 && self.generation == base_generation`, preventing
    /// wrong-base remaps from corrupting surviving signals. Late-connecting hosts that boot an
    /// already-advanced build start at generation `1` and fail safe on their first reload (skipping
    /// remap rather than risking wrong-base corruption), syncing `self.generation` for all
    /// subsequent reloads.
    pub fn reload(
        &mut self,
        new_dylib_path: &Path,
        surface_id: SurfaceId,
        min_generation: u64,
        base_generation: u64,
        place_remap: &[u8],
    ) -> Result<u64, LoaderError> {
        let next_gen = min_generation.max(self.generation.saturating_add(1));
        self.reload_with(surface_id, base_generation, place_remap, |prior| {
            HotAppInstance::load(new_dylib_path, surface_id, next_gen, prior)
        })
    }

    /// Transactionally reloads this surface from an already-loaded shared [`NvAppModule`]
    /// (`[INV:multi-surface-shared-dylib]`), applying `place_remap` only when
    /// `base_generation != 0 && self.generation == base_generation`.
    pub fn reload_from_module(
        &mut self,
        new_module: &NvAppModule,
        base_generation: u64,
        place_remap: &[u8],
    ) -> Result<u64, LoaderError> {
        let surface_id = self.surface_id;
        self.reload_with(surface_id, base_generation, place_remap, |prior| {
            HotAppInstance::from_module(new_module, surface_id, prior)
        })
    }

    /// Takes the live app's state, even when that is empty: what an older generation saved is only
    /// for an app that is gone.
    fn capture_saved_state(&mut self) {
        if let Some(inst) = self.instance.as_mut() {
            self.last_saved_state.clear();
            self.last_saved_state.extend_from_slice(inst.snapshot_state());
        }
    }

    fn prior_state(&self) -> Option<&[u8]> {
        (!self.last_saved_state.is_empty()).then_some(self.last_saved_state.as_slice())
    }

    fn unbind_instance(&mut self, inst: &mut HotAppInstance) {
        let _ = inst.bind_tick_hooks(None);
        let had_direct = self.bindings.direct_binding().is_some();
        let had_slot = self.bindings.slot_binding().is_some();
        self.bindings.unbind_active(
            inst,
            // SAFETY: Unregistering clears any in-flight wake callback before `wake_ctx` drops.
            |i, cb, ctx| unsafe {
                let _ = i.set_wake_callback(cb, ctx);
            },
            |i| {
                if had_direct {
                    let _ = i.bind_direct_host(None);
                }
                if had_slot {
                    let _ = i.bind_host(None);
                }
            },
        );
        if let (Some(svc), Some(slot)) = (self.bindings.services(), self.bindings.slot_binding()) {
            let _ = svc.discard_pending_for_owner(slot.owner_tag());
        }
    }

    fn reload_with(
        &mut self,
        surface_id: SurfaceId,
        base_generation: u64,
        place_remap: &[u8],
        load_candidate: impl FnOnce(Option<&[u8]>) -> Result<HotAppInstance, LoaderError>,
    ) -> Result<u64, LoaderError> {
        self.capture_saved_state();
        let effective_remap = if base_generation != 0 && self.generation == base_generation {
            place_remap
        } else {
            &[]
        };
        let remapped = self
            .prior_state()
            .and_then(|raw| nativeview_abi::attach_place_remap(raw, effective_remap));
        let prior = remapped.as_deref().or_else(|| self.prior_state());
        let candidate = load_candidate(prior)?;
        let (next_slot, next_direct) = self.bindings.next_bindings_with_caps(
            surface_id,
            candidate.has_host_interface(),
            candidate.has_direct_host_interface(),
        );
        let mut guard = CandidateGuard {
            inst: Some(candidate),
            slot: next_slot,
            direct: next_direct,
            wake: None,
            services: self.bindings.services().cloned(),
        };

        // Bind the candidate once and apply mount props before touching the active generation.
        {
            let inst = guard.inst.as_mut().expect("candidate live");
            if let Some(ref slot) = guard.slot {
                let _ = inst.bind_host(Some(slot.callbacks()));
            }
            if let Some(ref direct) = guard.direct {
                let _ = inst.bind_direct_host(Some(direct.env()));
            }
            // SAFETY: `guard.wake` stays alive in `guard` (then `self.bindings`) until cleared
            // via `set_wake_callback(None, null_mut())`.
            guard.wake = self
                .bindings
                .prepare_wake(|cb, ctx| unsafe { inst.set_wake_callback(cb, ctx) });
            apply_surface_mount_props(
                inst,
                &self.surface_key,
                &self.initial_props,
                &self.launch_props,
            );
        }

        // Declare old binding holders BEFORE `old_inst` so even on unwind `old_inst` drops
        // strictly before its host/direct bindings.
        let (old_slot, old_direct);
        let mut old_inst = self.instance.take();
        if let Some(ref mut old) = old_inst {
            self.unbind_instance(old);
        } else {
            self.bindings.clear_wake(|_, _| {});
        }

        let next_gen = guard.inst.as_ref().expect("candidate live").generation();
        (old_slot, old_direct) =
            self.bindings
                .swap_active(guard.slot.take(), guard.direct.take(), guard.wake.take());
        let next_inst = guard.inst.take().expect("candidate live");
        self.instance = Some(next_inst);
        self.surface_id = surface_id;
        self.generation = next_gen;

        // Destroy the previous generation while `old_slot`/`old_direct` remain live, then discard.
        drop(old_inst);
        HostBindingState::discard_pair(self.bindings.services(), old_slot, old_direct);

        // Install tick hooks strictly after the previous generation's hooks and surface destroyed.
        if let (Some(inst), Some(hooks)) = (self.instance.as_mut(), self.tick_hooks.as_ref()) {
            let _ = inst.bind_tick_hooks(Some(hooks.clone()));
        }

        let _ = self.drain_direct_host_events();
        Ok(self.generation)
    }
}

impl Drop for ManagedHotApp {
    fn drop(&mut self) {
        if let Some(mut inst) = self.instance.take() {
            self.unbind_instance(&mut inst);
            drop(inst);
        }
        self.bindings.take_and_discard();
    }
}
