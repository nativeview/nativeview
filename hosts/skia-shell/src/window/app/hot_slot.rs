//! Hot-swappable `cdylib` app slot ([`HotAppSlot`]) preserving state snapshots, lean
//! `NVE_IFACE_HOST = 5` callbacks, and reload-safe Direct-First (`NVE_IFACE_DIRECT_HOST = 6`)
//! bindings across Tier-2 reloads.

use std::path::Path;
use std::sync::Arc;

use nve_abi::{
    FrameId, NveIntrinsicSize, NveMapEntry, NveSizeConstraints, NveStrSlice, NveValue, SurfaceId,
    SurfaceToken, ValidatedEvents, NVE_DIRECT_EVENT_FLAG_RETAINED,
};
use nve_engine::loader::HotAppInstance;
use nve_engine::{NveAppModule, WakeBridge};
use nve_runtime::direct::{next_global_reload_gen, DirectDrainScratch, DirectSurfaceBinding};
use nve_system_env::{
    EVENT_THEME_CHANGED, NVE_MOD_SYSTEM_ENV_SERVICE_ID,
};
#[cfg(test)]
use nve_system_env::{encode_locale_changed_event, EVENT_LOCALE_CHANGED};

use crate::window::{DesktopApp, DesktopHostError};
use crate::host_services::{SkiaHostEvent, SkiaHostServices, SkiaSlotHostBinding};

fn new_direct_binding(surface_id: SurfaceId, svc: &Arc<SkiaHostServices>) -> DirectSurfaceBinding {
    let wake = Arc::new(WakeBridge::new());
    let svc_weak = Arc::downgrade(svc);
    wake.set_sink(Arc::new(move || {
        if let Some(host) = svc_weak.upgrade() {
            host.request_frame_wake();
        }
    }));
    let token = SurfaceToken::new(surface_id, next_global_reload_gen());
    let (binding, _seeded) = DirectSurfaceBinding::new(token, wake);
    binding
}

fn apply_surface_mount_props(inst: &mut HotAppInstance, surface_key: &str, initial_props: &[u8]) {
    if surface_key.is_empty() && initial_props.is_empty() {
        return;
    }
    let mut entries = [
        NveMapEntry { key: NveStrSlice::EMPTY, value: NveValue::null() },
        NveMapEntry { key: NveStrSlice::EMPTY, value: NveValue::null() },
    ];
    let mut n = 0usize;
    if !surface_key.is_empty() {
        entries[n] = NveMapEntry {
            key: NveStrSlice::from_str("surface_key"),
            value: NveValue::from_str(surface_key),
        };
        n += 1;
    }
    if !initial_props.is_empty() {
        entries[n] = NveMapEntry {
            key: NveStrSlice::from_str("initial_props"),
            value: NveValue::from_bytes(initial_props),
        };
        n += 1;
    }
    let _ = inst.set_props(&entries[..n]);
}

/// Owns a live [`HotAppInstance`] and preserves the last state snapshot and bound
/// [`SkiaHostServices`] / [`DirectSurfaceBinding`] across Tier-2 reloads (including recovery if an
/// intermediate reload fails).
pub struct HotAppSlot {
    // Field order is load-bearing: `instance` MUST drop before `direct_binding`, `slot_binding`,
    // and `host_services` so the loaded cdylib never observes a dangling `env_ctx` or `host_ctx`
    // pointer during `destroy`.
    instance: Option<HotAppInstance>,
    surface_id: SurfaceId,
    surface_key: String,
    initial_props: Vec<u8>,
    generation: u64,
    last_saved_state: Vec<u8>,
    direct_binding: Option<DirectSurfaceBinding>,
    direct_scratch: DirectDrainScratch,
    slot_binding: Option<Arc<SkiaSlotHostBinding>>,
    host_services: Option<Arc<SkiaHostServices>>,
}

impl HotAppSlot {
    #[cfg(test)]
    pub fn load(dylib_path: &Path, surface_id: SurfaceId) -> Result<Self, DesktopHostError> {
        Self::load_with_state(dylib_path, surface_id, None)
    }

    /// Instantiates a surface slot backed by one shared [`NveAppModule`] without staging or
    /// `dlopen`ing the library again (`[INV:multi-surface-shared-dylib]`).
    pub fn from_module(
        module: &NveAppModule,
        surface_id: SurfaceId,
        surface_key: &str,
        initial_props: &[u8],
    ) -> Result<Self, DesktopHostError> {
        let mut instance = HotAppInstance::from_module(module, surface_id, None)?;
        apply_surface_mount_props(&mut instance, surface_key, initial_props);
        let generation = instance.generation();
        Ok(Self {
            instance: Some(instance),
            surface_id,
            surface_key: surface_key.to_owned(),
            initial_props: initial_props.to_vec(),
            generation,
            last_saved_state: Vec::new(),
            direct_binding: None,
            direct_scratch: DirectDrainScratch::default(),
            slot_binding: None,
            host_services: None,
        })
    }

    #[cfg(test)]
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
            generation,
            last_saved_state: prior_state.map(|s| s.to_vec()).unwrap_or_default(),
            direct_binding: None,
            direct_scratch: DirectDrainScratch::default(),
            slot_binding: None,
            host_services: None,
        })
    }
}

impl Drop for HotAppSlot {
    fn drop(&mut self) {
        if let Some(ref db) = self.direct_binding {
            db.deactivate_and_invalidate();
        }
        if let Some(inst) = self.instance.as_mut() {
            let _ = inst.bind_direct_host(None);
            let _ = inst.bind_host(None);
        }
        if let (Some(svc), Some(binding)) =
            (self.host_services.as_ref(), self.slot_binding.as_ref())
        {
            let _ = svc.discard_pending_for_owner(binding.owner_tag());
        }
        self.instance.take();
        self.direct_binding.take();
        self.slot_binding.take();
        self.host_services.take();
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
        if let Some(inst) = self.instance.as_mut() {
            let state = inst.snapshot_state();
            if !state.is_empty() {
                self.last_saved_state.clear();
                self.last_saved_state.extend_from_slice(state);
            }
            let prior = (!self.last_saved_state.is_empty())
                .then_some(self.last_saved_state.as_slice());
            let next_binding = self
                .host_services
                .as_ref()
                .map(SkiaHostServices::new_slot_binding);
            let next_cbs = next_binding.as_ref().map(SkiaSlotHostBinding::callbacks);
            let next_direct = self
                .host_services
                .as_ref()
                .map(|svc| new_direct_binding(surface_id, svc));
            let next_direct_env = next_direct.as_ref().map(DirectSurfaceBinding::env);
            let prev_direct = self.direct_binding.as_ref();
            let prev_owner_tag = self.slot_binding.as_ref().map(|b| b.owner_tag());
            let svc_for_discard = self.host_services.clone();
            // 6-step transactional reload: capture state once, bind Gen 2 once, deactivate Gen 1
            // direct binding (cancelling in-flight ops outside locks) BEFORE unbinding & destroying
            // Gen 1, then drop old `DirectSurfaceBinding` + `SkiaSlotHostBinding` strictly AFTER.
            let outcome = match inst.reload_with_hosts_and_state(
                new_dylib_path,
                next_cbs,
                next_direct_env,
                prior,
                || {
                    if let Some(old_db) = prev_direct {
                        old_db.deactivate_and_invalidate();
                    }
                },
                || {
                    if let (Some(svc), Some(tag)) = (svc_for_discard.as_ref(), prev_owner_tag) {
                        let _ = svc.discard_pending_for_owner(tag);
                    }
                },
            ) {
                Ok(outcome) => outcome,
                Err(err) => {
                    if let Some(nd) = next_direct {
                        nd.deactivate_and_invalidate();
                        drop(nd);
                    }
                    if let (Some(svc), Some(nb)) =
                        (self.host_services.as_ref(), next_binding.as_ref())
                    {
                        let _ = svc.discard_pending_for_owner(nb.owner_tag());
                    }
                    return Err(err.into());
                }
            };
            self.surface_id = surface_id;
            self.generation = outcome.generation;
            self.direct_binding = next_direct;
            self.slot_binding = next_binding;
            let _ = self.drain_direct_host_events();
            Ok(self.generation)
        } else {
            let next_gen = self.generation + 1;
            let prior = (!self.last_saved_state.is_empty())
                .then_some(self.last_saved_state.as_slice());
            let mut loaded = HotAppInstance::load(new_dylib_path, surface_id, next_gen, prior)?;
            let next_binding = self
                .host_services
                .as_ref()
                .map(SkiaHostServices::new_slot_binding);
            let next_direct = self
                .host_services
                .as_ref()
                .map(|svc| new_direct_binding(surface_id, svc));
            if let Some(nb) = next_binding.as_ref() {
                let _ = loaded.bind_host(Some(nb.callbacks()));
            }
            if let Some(nd) = next_direct.as_ref() {
                let _ = loaded.bind_direct_host(Some(nd.env()));
            }
            if let Some(old_db) = self.direct_binding.take() {
                old_db.deactivate_and_invalidate();
                drop(old_db);
            }
            let old_binding = std::mem::replace(&mut self.slot_binding, next_binding);
            if let (Some(svc), Some(old)) = (self.host_services.as_ref(), old_binding.as_ref()) {
                let _ = svc.discard_pending_for_owner(old.owner_tag());
            }
            self.surface_id = surface_id;
            self.generation = loaded.generation();
            self.direct_binding = next_direct;
            self.instance = Some(loaded);
            let _ = self.drain_direct_host_events();
            Ok(self.generation)
        }
    }

    fn measure_surface(&mut self, constraints: NveSizeConstraints) -> Option<NveIntrinsicSize> {
        self.instance.as_mut().and_then(|inst| inst.measure(constraints))
    }

    fn reload_from_module(
        &mut self,
        new_module: &NveAppModule,
    ) -> Result<u64, DesktopHostError> {
        if let Some(inst) = self.instance.as_mut() {
            let state = inst.snapshot_state();
            if !state.is_empty() {
                self.last_saved_state.clear();
                self.last_saved_state.extend_from_slice(state);
            }
        }
        let prior = (!self.last_saved_state.is_empty()).then_some(self.last_saved_state.as_slice());
        let mut candidate = HotAppInstance::from_module(new_module, self.surface_id, prior)?;
        apply_surface_mount_props(&mut candidate, &self.surface_key, &self.initial_props);
        let next_binding = self.host_services.as_ref().map(SkiaHostServices::new_slot_binding);
        let next_direct = self
            .host_services
            .as_ref()
            .map(|svc| new_direct_binding(self.surface_id, svc));
        if let Some(nb) = next_binding.as_ref() {
            let _ = candidate.bind_host(Some(nb.callbacks()));
        }
        if let Some(nd) = next_direct.as_ref() {
            let _ = candidate.bind_direct_host(Some(nd.env()));
        }
        if let Some(ref old_db) = self.direct_binding {
            old_db.deactivate_and_invalidate();
        }
        if let Some(mut old_inst) = self.instance.replace(candidate) {
            let _ = old_inst.bind_direct_host(None);
            let _ = old_inst.bind_host(None);
            drop(old_inst);
        }
        let old_db = std::mem::replace(&mut self.direct_binding, next_direct);
        drop(old_db);
        let old_binding = std::mem::replace(&mut self.slot_binding, next_binding);
        if let (Some(svc), Some(old)) = (self.host_services.as_ref(), old_binding.as_ref()) {
            let _ = svc.discard_pending_for_owner(old.owner_tag());
        }
        self.generation = new_module.generation();
        let _ = self.drain_direct_host_events();
        Ok(self.generation)
    }

    #[cfg(test)]
    fn has_host_interface(&self) -> bool {
        self.instance
            .as_ref()
            .is_some_and(HotAppInstance::has_host_interface)
    }

    #[cfg(test)]
    fn has_direct_host_interface(&self) -> bool {
        self.instance
            .as_ref()
            .is_some_and(HotAppInstance::has_direct_host_interface)
    }

    fn bind_host_services(&mut self, services: Option<Arc<SkiaHostServices>>) -> bool {
        match services {
            Some(svc) => {
                let next_binding = svc.new_slot_binding();
                let next_direct = new_direct_binding(self.surface_id, &svc);
                let cb = next_binding.callbacks();
                let env = next_direct.env();
                let bound = self.instance.as_mut().is_some_and(|inst| {
                    let h = inst.bind_host(Some(cb));
                    let d = inst.bind_direct_host(Some(env));
                    h || d
                });
                let prev_direct = self.direct_binding.replace(next_direct);
                if let Some(old_db) = prev_direct {
                    old_db.deactivate_and_invalidate();
                    drop(old_db);
                }
                let prev_binding = self.slot_binding.replace(next_binding);
                let prev_svc = self.host_services.replace(svc);
                if let (Some(old_svc), Some(old_binding)) =
                    (prev_svc.as_ref(), prev_binding.as_ref())
                {
                    let _ = old_svc.discard_pending_for_owner(old_binding.owner_tag());
                }
                if bound {
                    let _ = self.drain_direct_host_events();
                }
                bound
            }
            None => {
                if let Some(ref db) = self.direct_binding {
                    db.deactivate_and_invalidate();
                }
                let had = self.instance.as_mut().is_some_and(|inst| {
                    let d = inst.bind_direct_host(None);
                    let h = inst.bind_host(None);
                    h || d
                });
                self.direct_binding.take();
                let prev_binding = self.slot_binding.take();
                let prev_svc = self.host_services.take();
                if let (Some(old_svc), Some(old_binding)) =
                    (prev_svc.as_ref(), prev_binding.as_ref())
                {
                    let _ = old_svc.discard_pending_for_owner(old_binding.owner_tag());
                }
                had
            }
        }
    }

    fn dispatch_host_batch(&mut self, batch: &[u8]) -> bool {
        self.instance
            .as_mut()
            .is_some_and(|inst| inst.dispatch_host_events(batch))
    }

    fn drain_direct_host_events(&mut self) -> bool {
        let (Some(db), Some(inst)) = (self.direct_binding.as_ref(), self.instance.as_mut()) else {
            return false;
        };
        let (dirtied, has_more) = db.queue().drain_with(
            &mut self.direct_scratch,
            inst,
            |inst, req_id, status, payload| inst.dispatch_direct_completion(req_id, status, payload),
            |inst, svc_id, event_id, flags, payload| {
                inst.dispatch_direct_event(svc_id, event_id, flags, payload)
            },
        );
        if has_more && let Some(svc) = self.host_services.as_ref() {
            svc.request_frame_wake();
        }
        dirtied
    }

    fn host_owner_tag(&self) -> u64 {
        self.slot_binding
            .as_ref()
            .map_or(0, |binding| binding.owner_tag())
    }

    fn direct_surface_token(&self) -> SurfaceToken {
        self.direct_binding
            .as_ref()
            .map_or(SurfaceToken::NULL, DirectSurfaceBinding::token)
    }

    fn dispatch_host_event(&mut self, event: &SkiaHostEvent) -> bool {
        let Some(inst) = self.instance.as_mut() else {
            return false;
        };
        match event {
            SkiaHostEvent::ThemeChanged(theme) => {
                let raw = theme.to_repr_c_bytes();
                inst.dispatch_direct_event(
                    NVE_MOD_SYSTEM_ENV_SERVICE_ID,
                    EVENT_THEME_CHANGED,
                    NVE_DIRECT_EVENT_FLAG_RETAINED,
                    &raw,
                )
            }
            #[cfg(test)]
            SkiaHostEvent::SystemEnv { theme, .. } => {
                let raw = theme.to_repr_c_bytes();
                inst.dispatch_direct_event(
                    NVE_MOD_SYSTEM_ENV_SERVICE_ID,
                    EVENT_THEME_CHANGED,
                    NVE_DIRECT_EVENT_FLAG_RETAINED,
                    &raw,
                )
            }
            #[cfg(test)]
            SkiaHostEvent::LocaleChanged(locale) => encode_locale_changed_event(locale)
                .map(|bytes| {
                    inst.dispatch_direct_event(
                        NVE_MOD_SYSTEM_ENV_SERVICE_ID,
                        EVENT_LOCALE_CHANGED,
                        NVE_DIRECT_EVENT_FLAG_RETAINED,
                        &bytes,
                    )
                })
                .unwrap_or(false),
            #[cfg(test)]
            SkiaHostEvent::WindowLifecycle(_) => false,
        }
    }
}
