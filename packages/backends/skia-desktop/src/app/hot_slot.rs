//! Hot-swappable `cdylib` app slot ([`HotAppSlot`]) preserving state snapshots, lean
//! `NV_IFACE_HOST = 5` callbacks, and reload-safe Direct-First (`NV_IFACE_DIRECT_HOST = 6`)
//! bindings across Tier-2 reloads.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{
    FrameId, HostServiceId, NvDirectHostEnv, NvHostCallbacks, NvIntrinsicSize, NvMapEntry,
    NvSizeConstraints, NvStrSlice, NvValue, SurfaceId, SurfaceToken, ValidatedEvents,
};
use nativeview_engine::loader::HotAppInstance;
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_engine::{NvAppModule, WakeBridge};
use nv_runtime::direct::{next_global_reload_gen, DirectDrainScratch, DirectSurfaceBinding};

use crate::core_services::{CoreHostServices, SlotHostBinding};
use crate::host_bridge::DesktopHostEvent;
use crate::{DesktopApp, DesktopHostError};

fn new_direct_binding(surface_id: SurfaceId, svc: &Arc<CoreHostServices>) -> DirectSurfaceBinding {
    let wake = Arc::new(WakeBridge::new());
    let svc_weak = Arc::downgrade(svc);
    wake.set_sink(Arc::new(move || { if let Some(h) = svc_weak.upgrade() { h.request_frame_wake(); } }));
    DirectSurfaceBinding::new(SurfaceToken::new(surface_id, next_global_reload_gen()), wake).0
}

/// Shared `NV_IFACE_HOST = 5` and `NV_IFACE_DIRECT_HOST = 6` binding state for desktop apps.
#[derive(Default)]
pub(crate) struct HostBindingState {
    pub(crate) direct_binding: Option<DirectSurfaceBinding>,
    pub(crate) direct_scratch: DirectDrainScratch,
    pub(crate) slot_binding: Option<Arc<SlotHostBinding>>,
    pub(crate) host_services: Option<Arc<CoreHostServices>>,
}

impl HostBindingState {
    pub(crate) fn next_bindings(&self, sid: SurfaceId) -> (Option<Arc<SlotHostBinding>>, Option<DirectSurfaceBinding>) {
        let Some(svc) = self.host_services.as_ref() else { return (None, None); };
        (Some(svc.new_slot_binding()), Some(new_direct_binding(sid, svc)))
    }

    pub(crate) fn discard_pair(svc: Option<&Arc<CoreHostServices>>, slot: Option<Arc<SlotHostBinding>>, direct: Option<DirectSurfaceBinding>) {
        if let Some(db) = direct { db.deactivate_and_invalidate(); drop(db); }
        if let (Some(svc), Some(b)) = (svc, slot.as_ref()) { let _ = svc.discard_pending_for_owner(b.owner_tag()); }
    }

    pub(crate) fn deactivate_direct(&self) { if let Some(ref db) = self.direct_binding { db.deactivate_and_invalidate(); } }

    pub(crate) fn take_and_discard(&mut self) {
        let (db, slot, svc) = (self.direct_binding.take(), self.slot_binding.take(), self.host_services.take());
        Self::discard_pair(svc.as_ref(), slot, db);
    }

    pub(crate) fn replace_active(&mut self, slot: Option<Arc<SlotHostBinding>>, direct: Option<DirectSurfaceBinding>) {
        let old_db = std::mem::replace(&mut self.direct_binding, direct);
        let old_slot = std::mem::replace(&mut self.slot_binding, slot);
        Self::discard_pair(self.host_services.as_ref(), old_slot, old_db);
    }

    pub(crate) fn bind<T>(&mut self, sid: SurfaceId, services: Option<Arc<CoreHostServices>>, target: Option<&mut T>, bind_fn: impl FnOnce(&mut T, Option<NvHostCallbacks>, Option<NvDirectHostEnv>) -> bool) -> bool {
        match services {
            Some(svc) => {
                let (next_slot, next_db) = (svc.new_slot_binding(), new_direct_binding(sid, &svc));
                let bound = target.is_some_and(|t| bind_fn(t, Some(next_slot.callbacks()), Some(next_db.env())));
                let (prev_db, prev_slot, prev_svc) = (self.direct_binding.replace(next_db), self.slot_binding.replace(next_slot), self.host_services.replace(svc));
                Self::discard_pair(prev_svc.as_ref(), prev_slot, prev_db);
                bound
            }
            None => {
                self.deactivate_direct();
                let had = target.is_some_and(|t| bind_fn(t, None, None));
                self.take_and_discard();
                had
            }
        }
    }

    pub(crate) fn drain_direct<T>(&mut self, target: Option<&mut T>, on_comp: impl FnMut(&mut T, u64, i32, &[u8]) -> bool, on_ev: impl FnMut(&mut T, HostServiceId, u32, u32, &[u8]) -> bool) -> bool {
        let (Some(db), Some(target)) = (self.direct_binding.as_ref(), target) else { return false; };
        let (dirtied, has_more) = db.queue().drain_with(&mut self.direct_scratch, target, on_comp, on_ev);
        if has_more && let Some(svc) = self.host_services.as_ref() { svc.request_frame_wake(); }
        dirtied
    }

    pub(crate) fn dispatch_event<T>(target: Option<&mut T>, event: &DesktopHostEvent, on_ev: impl FnOnce(&mut T, HostServiceId, u32, u32, &[u8]) -> bool) -> bool {
        match (target, event) {
            (Some(t), DesktopHostEvent::DirectEvent { service_id, event_id, flags, payload, .. }) => on_ev(t, *service_id, *event_id, *flags, payload),
            _ => false,
        }
    }

    pub(crate) fn owner_tag(&self) -> u64 { self.slot_binding.as_ref().map_or(0, |b| b.owner_tag()) }
    pub(crate) fn surface_token(&self) -> SurfaceToken { self.direct_binding.as_ref().map_or(SurfaceToken::NULL, DirectSurfaceBinding::token) }
}

fn apply_surface_mount_props(
    inst: &mut HotAppInstance,
    surface_key: &str,
    initial_props: &[u8],
    launch_props: &[(String, String)],
) {
    if surface_key.is_empty() && initial_props.is_empty() && launch_props.is_empty() {
        return;
    }
    let mut entries = Vec::with_capacity(2 + launch_props.len());
    if !surface_key.is_empty() {
        entries.push(NvMapEntry {
            key: NvStrSlice::from_str("surface_key"),
            value: NvValue::from_str(surface_key),
        });
    }
    if !initial_props.is_empty() {
        entries.push(NvMapEntry {
            key: NvStrSlice::from_str("initial_props"),
            value: NvValue::from_bytes(initial_props),
        });
    }
    for (k, v) in launch_props {
        entries.push(NvMapEntry {
            key: NvStrSlice::from_str(k),
            value: NvValue::from_str(v),
        });
    }
    let _ = inst.set_props(&entries);
}

/// Owns a live [`HotAppInstance`] and preserves the last state snapshot and bound
/// [`CoreHostServices`] / [`DirectSurfaceBinding`] across Tier-2 reloads (including recovery if an
/// intermediate reload fails).
pub struct HotAppSlot {
    // Field order is load-bearing: `instance` MUST drop before `bindings` so the loaded cdylib
    // never observes a dangling `env_ctx` or `host_ctx` pointer during `destroy`.
    instance: Option<HotAppInstance>,
    surface_id: SurfaceId,
    surface_key: String,
    initial_props: Vec<u8>,
    launch_props: Vec<(String, String)>,
    generation: u64,
    last_saved_state: Vec<u8>,
    bindings: HostBindingState,
}

impl HotAppSlot {
    /// Loads a `cdylib` app from `dylib_path` for `surface_id` with empty initial state.
    pub fn load(dylib_path: &Path, surface_id: SurfaceId) -> Result<Self, DesktopHostError> {
        Self::load_with_state(dylib_path, surface_id, None)
    }

    /// Instantiates a surface slot backed by one shared [`NvAppModule`] without staging or
    /// `dlopen`ing the library again (`[INV:multi-surface-shared-dylib]`).
    pub fn from_module(
        module: &NvAppModule,
        surface_id: SurfaceId,
        surface_key: &str,
        initial_props: &[u8],
    ) -> Result<Self, DesktopHostError> {
        Self::from_module_with_props(module, surface_id, surface_key, initial_props, &[])
    }

    /// Instantiates a surface slot backed by one shared [`NvAppModule`] and forwards
    /// `launch_props` (e.g. `--prop`, `--demo`, `--theme`, `--chrome`) via `set_props`.
    pub fn from_module_with_props(
        module: &NvAppModule,
        surface_id: SurfaceId,
        surface_key: &str,
        initial_props: &[u8],
        launch_props: &[(String, String)],
    ) -> Result<Self, DesktopHostError> {
        let mut instance = HotAppInstance::from_module(module, surface_id, None)?;
        apply_surface_mount_props(&mut instance, surface_key, initial_props, launch_props);
        let generation = instance.generation();
        Ok(Self {
            instance: Some(instance),
            surface_id,
            surface_key: surface_key.to_owned(),
            initial_props: initial_props.to_vec(),
            launch_props: launch_props.to_vec(),
            generation,
            last_saved_state: Vec::new(),
            bindings: HostBindingState::default(),
        })
    }

    /// Loads a `cdylib` app from `dylib_path`, optionally restoring a serialized `prior_state` snapshot.
    pub fn load_with_state(
        dylib_path: &Path,
        surface_id: SurfaceId,
        prior_state: Option<&[u8]>,
    ) -> Result<Self, DesktopHostError> {
        let instance = HotAppInstance::load(dylib_path, surface_id, 1, prior_state)?;
        let generation = instance.generation();
        Ok(Self {
            instance: Some(instance),
            surface_id,
            surface_key: String::new(),
            initial_props: Vec::new(),
            launch_props: Vec::new(),
            generation,
            last_saved_state: prior_state.map(|s| s.to_vec()).unwrap_or_default(),
            bindings: HostBindingState::default(),
        })
    }
    fn capture_saved_state(&mut self) {
        if let Some(inst) = self.instance.as_mut() {
            let state = inst.snapshot_state();
            if !state.is_empty() {
                self.last_saved_state.clear();
                self.last_saved_state.extend_from_slice(state);
            }
        }
    }

    fn prior_state(&self) -> Option<&[u8]> {
        (!self.last_saved_state.is_empty()).then_some(self.last_saved_state.as_slice())
    }
}

impl Drop for HotAppSlot {
    fn drop(&mut self) {
        self.bindings.deactivate_direct();
        if let Some(inst) = self.instance.as_mut() {
            let _ = inst.bind_direct_host(None);
            let _ = inst.bind_host(None);
        }
        self.instance.take();
        self.bindings.take_and_discard();
    }
}

impl DesktopApp for HotAppSlot {
    fn generation(&self) -> u64 {
        self.generation
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        match self.instance.as_mut() {
            Some(inst) => inst.render(frame_id),
            None => &[],
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        match self.instance.as_mut() {
            Some(inst) => inst.dispatch_events(events),
            None => false,
        }
    }

    fn take_close_request(&mut self) -> bool {
        self.instance
            .as_mut()
            .is_some_and(HotAppInstance::take_close_request)
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        self.instance.as_mut().is_some_and(|inst| inst.tick(now_ms))
    }

    fn tick_demand(&self, now_ms: u64) -> nativeview_engine::TickDemand {
        self.instance.as_ref().map_or(nativeview_engine::TickDemand::Idle, |inst| inst.tick_demand(now_ms))
    }

    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        self.instance
            .as_mut()
            .map_or(nativeview_abi::KeyOutcome::Consumed, HotAppInstance::take_key_outcome)
    }

    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        if let Some(inst) = self.instance.as_mut() {
            inst.drain_pointer_capture_requests(sink);
        }
    }

    fn apply_hot_patch(&mut self, patch: &[u8]) -> bool {
        match self.instance.as_mut() {
            Some(inst) => inst.apply_hot_patch(patch),
            None => false,
        }
    }

    fn reload(
        &mut self,
        new_dylib_path: &Path,
        surface_id: SurfaceId,
    ) -> Result<u64, DesktopHostError> {
        self.capture_saved_state();
        let prior = (!self.last_saved_state.is_empty()).then_some(self.last_saved_state.as_slice());
        if let Some(inst) = self.instance.as_mut() {
            let (next_binding, next_direct) = self.bindings.next_bindings(surface_id);
            let next_cbs = next_binding.as_ref().map(SlotHostBinding::callbacks);
            let next_direct_env = next_direct.as_ref().map(DirectSurfaceBinding::env);
            let prev_direct = self.bindings.direct_binding.as_ref();
            let prev_owner_tag = self.bindings.slot_binding.as_ref().map(|b| b.owner_tag());
            let svc_for_discard = self.bindings.host_services.clone();
            let outcome = match inst.reload_with_hosts_and_state(
                new_dylib_path,
                next_cbs,
                next_direct_env,
                prior,
                || { if let Some(old_db) = prev_direct { old_db.deactivate_and_invalidate(); } },
                || {
                    if let (Some(svc), Some(tag)) = (svc_for_discard.as_ref(), prev_owner_tag) {
                        let _ = svc.discard_pending_for_owner(tag);
                    }
                },
            ) {
                Ok(outcome) => outcome,
                Err(err) => {
                    HostBindingState::discard_pair(
                        self.bindings.host_services.as_ref(),
                        next_binding,
                        next_direct,
                    );
                    return Err(err.into());
                }
            };
            self.surface_id = surface_id;
            self.generation = outcome.generation;
            self.bindings.direct_binding = next_direct;
            self.bindings.slot_binding = next_binding;
            apply_surface_mount_props(inst, &self.surface_key, &self.initial_props, &self.launch_props);
        } else {
            let mut loaded = HotAppInstance::load(new_dylib_path, surface_id, self.generation + 1, prior)?;
            apply_surface_mount_props(&mut loaded, &self.surface_key, &self.initial_props, &self.launch_props);
            let (next_binding, next_direct) = self.bindings.next_bindings(surface_id);
            if let Some(nb) = next_binding.as_ref() { let _ = loaded.bind_host(Some(nb.callbacks())); }
            if let Some(nd) = next_direct.as_ref() { let _ = loaded.bind_direct_host(Some(nd.env())); }
            self.bindings.replace_active(next_binding, next_direct);
            self.surface_id = surface_id;
            self.generation = loaded.generation();
            self.instance = Some(loaded);
        }
        let _ = self.drain_direct_host_events();
        Ok(self.generation)
    }

    fn measure_surface(&mut self, constraints: NvSizeConstraints) -> Option<NvIntrinsicSize> {
        self.instance.as_mut().and_then(|inst| inst.measure(constraints))
    }

    fn reload_from_module(
        &mut self,
        new_module: &NvAppModule,
    ) -> Result<u64, DesktopHostError> {
        self.capture_saved_state();
        let mut candidate = HotAppInstance::from_module(new_module, self.surface_id, self.prior_state())?;
        apply_surface_mount_props(&mut candidate, &self.surface_key, &self.initial_props, &self.launch_props);
        let (next_binding, next_direct) = self.bindings.next_bindings(self.surface_id);
        if let Some(nb) = next_binding.as_ref() { let _ = candidate.bind_host(Some(nb.callbacks())); }
        if let Some(nd) = next_direct.as_ref() { let _ = candidate.bind_direct_host(Some(nd.env())); }
        self.bindings.deactivate_direct();
        if let Some(mut old_inst) = self.instance.replace(candidate) {
            let _ = old_inst.bind_direct_host(None);
            let _ = old_inst.bind_host(None);
            drop(old_inst);
        }
        self.bindings.replace_active(next_binding, next_direct);
        self.generation = new_module.generation();
        let _ = self.drain_direct_host_events();
        Ok(self.generation)
    }

    fn has_host_interface(&self) -> bool { self.instance.as_ref().is_some_and(HotAppInstance::has_host_interface) }
    fn has_direct_host_interface(&self) -> bool { self.instance.as_ref().is_some_and(HotAppInstance::has_direct_host_interface) }
    fn bind_host_services(&mut self, services: Option<Arc<CoreHostServices>>) -> bool {
        let attaching = services.is_some();
        let bound = self.bindings.bind(self.surface_id, services, self.instance.as_mut(), |inst, cb, env| match (cb, env) {
            (Some(cb), Some(env)) => inst.bind_host(Some(cb)) | inst.bind_direct_host(Some(env)),
            _ => inst.bind_direct_host(None) | inst.bind_host(None),
        });
        if attaching && bound { let _ = self.drain_direct_host_events(); }
        bound
    }
    fn dispatch_host_batch(&mut self, batch: &[u8]) -> bool { self.instance.as_mut().is_some_and(|i| i.dispatch_host_events(batch)) }
    fn drain_direct_host_events(&mut self) -> bool { self.bindings.drain_direct(self.instance.as_mut(), HotAppInstance::dispatch_direct_completion, HotAppInstance::dispatch_direct_event) }
    fn host_owner_tag(&self) -> u64 { self.bindings.owner_tag() }
    fn direct_surface_token(&self) -> SurfaceToken { self.bindings.surface_token() }
    fn dispatch_host_event(&mut self, event: &DesktopHostEvent) -> bool { HostBindingState::dispatch_event(self.instance.as_mut(), event, HotAppInstance::dispatch_direct_event) }
}
