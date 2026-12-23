//! Hosted NV app wrapper (`AppHost`) and live terminal [`TuiSystemEnv`] Direct-FFI provider.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    ColorScheme, EventBatchBuf, FrameId, KeyOutcome, NvDirectHostEnv, NvHostCallbacks, NvModStatus,
    OwnedHostOps, SurfaceId, SurfaceToken, NV_DIRECT_EVENT_FLAG_RETAINED,
};
use nativeview_backend_tui::terminal::tty::TerminalSize;
use nativeview_backend_tui::{AppTickHooksCompositorHook, TuiBackend};
use nativeview_engine::loader::HotAppInstance;
use nativeview_engine::{HotPatchMsg, SharedTickHooks, StoreBackend, StoreWireReplica, TickDemand};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_system_env::{
    emit_system_env_theme_changed, LocaleSnapshot, NvModSystemEnvHostOps, RawThemeSnapshot,
    SystemEnvBackend, SystemEnvService, ThemeSnapshot, EVENT_THEME_CHANGED,
    NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nativeview_tables::tables::core_realization_order;
use nativeview_view::ReactiveSurface;
use nv_runtime::direct::nv_runtime_direct_event_sink;
use nv_runtime::{
    dispatch_with_close_request, resolve_dylib_path, with_mount_prop_entries, CoreHostServices,
    HostBindingState,
};

use crate::cli::LaunchTarget;
use crate::demo::{build_demo_surface, DemoThemeHandle};

/// Live terminal [`SystemEnvBackend`] publishing OSC 11 / DEC mode 2031 dark/light polarity via
/// global Direct-FFI [`SystemEnvService`] ops and `EVENT_THEME_CHANGED`.
pub(crate) struct TuiSystemEnv {
    theme: Mutex<ThemeSnapshot>,
}

impl TuiSystemEnv {
    pub(crate) fn new(initial: ColorScheme) -> Self {
        Self {
            theme: Mutex::new(ThemeSnapshot {
                color_scheme: Some(initial),
                ..ThemeSnapshot::default()
            }),
        }
    }

    pub(crate) fn snapshot(&self) -> ThemeSnapshot {
        *self.theme.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn update_color_scheme(&self, scheme: ColorScheme) -> (ThemeSnapshot, bool) {
        let mut guard = self.theme.lock().unwrap_or_else(|e| e.into_inner());
        let changed = guard.color_scheme != Some(scheme);
        guard.color_scheme = Some(scheme);
        let snap = *guard;
        drop(guard);
        if changed {
            let _ = emit_system_env_theme_changed(
                nv_runtime_direct_event_sink(),
                SurfaceToken::NULL,
                RawThemeSnapshot::from(snap),
            );
        }
        (snap, changed)
    }
}

impl SystemEnvBackend for TuiSystemEnv {
    fn get_theme(&self) -> Result<RawThemeSnapshot, NvModStatus> {
        Ok(RawThemeSnapshot::from(self.snapshot()))
    }

    fn get_locale(&self) -> Result<LocaleSnapshot, NvModStatus> {
        Ok(LocaleSnapshot::default())
    }
}

pub(crate) struct SystemEnvOpsGuard {
    ops: OwnedHostOps<NvModSystemEnvHostOps>,
}

impl Drop for SystemEnvOpsGuard {
    fn drop(&mut self) {
        self.ops.unregister_global();
    }
}

pub(crate) fn register_global_system_env(env: &Arc<TuiSystemEnv>) -> SystemEnvOpsGuard {
    let service = SystemEnvService::new(Arc::clone(env));
    let ops = service.host_ops();
    let _ = ops.register_global();
    let initial = env.snapshot();
    let _ = emit_system_env_theme_changed(
        nv_runtime_direct_event_sink(),
        SurfaceToken::NULL,
        RawThemeSnapshot::from(initial),
    );
    SystemEnvOpsGuard { ops }
}

/// Backing NV app hosted by the TUI shell.
pub(crate) enum AppHost {
    InProcess {
        surface: Box<ReactiveSurface>,
        demo_theme: DemoThemeHandle,
        backend: Box<TuiBackend>,
    },
    HotDylib {
        dylib_path: PathBuf,
        // Drop order is load-bearing: `instance` MUST drop before `bindings` so the dylib
        // never observes dangling `host_ctx`, `env_ctx`, or wake `ctx` pointers.
        instance: Box<HotAppInstance>,
        replica: Box<StoreWireReplica<TuiBackend>>,
        bindings: HostBindingState,
        tick_hooks: SharedTickHooks,
        launch_props: Vec<(String, String)>,
    },
}

fn bind_hot_interfaces(
    inst: &mut HotAppInstance,
    cb: Option<NvHostCallbacks>,
    env: Option<NvDirectHostEnv>,
) -> bool {
    if let Some(cb) = cb { let _ = inst.bind_host(Some(cb)); }
    if let Some(env) = env { let _ = inst.bind_direct_host(Some(env)); }
    true
}

fn sync_hot_theme(
    instance: &mut HotAppInstance,
    bindings: &mut HostBindingState,
    snap: ThemeSnapshot,
) -> bool {
    if bindings.has_direct() {
        drain_hot_direct(instance, bindings)
    } else {
        instance.dispatch_direct_event(
            NV_MOD_SYSTEM_ENV_SERVICE_ID,
            EVENT_THEME_CHANGED,
            NV_DIRECT_EVENT_FLAG_RETAINED,
            &snap.to_repr_c_bytes(),
        )
    }
}

fn drain_hot_direct(instance: &mut HotAppInstance, bindings: &mut HostBindingState) -> bool {
    bindings.drain_direct(
        Some(instance),
        HotAppInstance::dispatch_direct_completion,
        HotAppInstance::dispatch_direct_event,
    )
}

fn unbind_hot_instance(instance: &mut HotAppInstance, bindings: &mut HostBindingState) {
    bindings.unbind_active(
        instance,
        // SAFETY: Unregistering clears and drains any in-flight wake before `bindings` drops.
        |inst, cb, ctx| unsafe { let _ = inst.set_wake_callback(cb, ctx); },
        |inst| { let _ = inst.bind_direct_host(None); let _ = inst.bind_host(None); },
    );
}

impl Drop for AppHost {
    fn drop(&mut self) {
        if let Self::HotDylib { instance, bindings, .. } = self {
            unbind_hot_instance(instance, bindings);
        }
    }
}

fn apply_launch_props_to_dylib(instance: &mut HotAppInstance, props: &[(String, String)]) {
    let _ = with_mount_prop_entries("", &[], props, |entries| instance.set_props(entries));
}

impl AppHost {
    pub(crate) fn open(
        target: &LaunchTarget,
        cols: u16,
        rows: u16,
        initial_scheme: ColorScheme,
        services: Option<&Arc<CoreHostServices>>,
        launch_props: &[(String, String)],
    ) -> Result<Self, String> {
        let mut backend = TuiBackend::new(cols, rows);
        backend.set_auto_paint(false);
        let _ = backend.set_color_scheme(initial_scheme);
        crate::systems::register_tui_systems(&mut backend);
        match target {
            LaunchTarget::Demo => {
                let (surface, demo_theme) = build_demo_surface(SurfaceId::ROOT, initial_scheme);
                Ok(Self::InProcess {
                    surface: Box::new(surface),
                    demo_theme,
                    backend: Box::new(backend),
                })
            }
            LaunchTarget::Dylib(path) => {
                // Declare `bindings` BEFORE `instance` so any panic unwind drops `instance`
                // (unbinding and destroying the dylib) strictly before freeing its host bindings.
                let mut bindings = HostBindingState::default();
                let tick_hooks = match services {
                    Some(svc) => {
                        let svc = Arc::clone(svc);
                        SharedTickHooks::with_on_wake(Arc::new(move || svc.request_frame_wake()))
                    }
                    None => SharedTickHooks::new(),
                };
                backend.register_frame_hook(AppTickHooksCompositorHook::new(tick_hooks.clone()));
                let mut instance = Box::new(
                    HotAppInstance::load(path, SurfaceId::ROOT, 1, None)
                        .map_err(|e| format!("failed to load dylib '{}': {e}", path.display()))?,
                );
                bindings.bind_with_caps(
                    SurfaceId::ROOT,
                    services.cloned(),
                    instance.has_host_interface(),
                    instance.has_direct_host_interface(),
                    Some(&mut *instance),
                    bind_hot_interfaces,
                );
                // SAFETY: `bindings` outlives `instance` and clears the callback in `Drop` / reload.
                bindings.install_wake(|cb, ctx| unsafe { instance.set_wake_callback(cb, ctx) });
                let _ = instance.bind_tick_hooks(Some(tick_hooks.clone()));
                apply_launch_props_to_dylib(&mut instance, launch_props);
                let replica = Box::new(StoreWireReplica::new(backend, core_realization_order()));
                Ok(Self::HotDylib {
                    dylib_path: path.clone(),
                    instance,
                    replica,
                    bindings,
                    tick_hooks,
                    launch_props: launch_props.to_vec(),
                })
            }
        }
    }

    /// Applies a live terminal [`ColorScheme`] transition across [`TuiBackend`]'s `MediaEnv`,
    /// `TuiSystemEnv`, and the hosted app (`ReactiveSurface` / `HotAppInstance`), returning `true`
    /// when a re-render is needed.
    pub(crate) fn apply_color_scheme(
        &mut self,
        scheme: ColorScheme,
        sys_env: &TuiSystemEnv,
    ) -> bool {
        let (snap, env_changed) = sys_env.update_color_scheme(scheme);
        let media_changed = self.backend_mut().set_color_scheme(scheme);
        let app_changed = match self {
            Self::InProcess {
                surface,
                demo_theme,
                ..
            } => demo_theme.set_color_scheme(surface, scheme),
            Self::HotDylib { instance, bindings, .. } => {
                env_changed && sync_hot_theme(instance, bindings, snap)
            }
        };
        env_changed || media_changed || app_changed
    }

    pub(crate) fn backend(&self) -> &TuiBackend {
        match self {
            Self::InProcess { backend, .. } => backend,
            Self::HotDylib { replica, .. } => replica.backend(),
        }
    }

    pub(crate) fn backend_mut(&mut self) -> &mut TuiBackend {
        match self {
            Self::InProcess { backend, .. } => backend,
            Self::HotDylib { replica, .. } => replica.backend_mut(),
        }
    }

    pub(crate) fn store_and_backend(&mut self) -> (&NodeStore, &mut TuiBackend) {
        match self {
            Self::InProcess {
                surface, backend, ..
            } => (surface.store(), backend),
            Self::HotDylib { replica, .. } => replica.store_and_backend_mut(),
        }
    }

    pub(crate) fn resize_and_recommit(&mut self, size: TerminalSize) -> Result<(), String> {
        let (store, backend) = self.store_and_backend();
        backend.apply_terminal_size(size);
        let empty = ChangeSet::default();
        backend
            .commit(store, &empty)
            .map(|_| ())
            .map_err(|e| format!("resize commit failed: {e:?}"))
    }

    pub(crate) fn ensure_painted(&mut self) {
        let (store, backend) = self.store_and_backend();
        backend.ensure_painted_with_store(store);
    }

    /// Drains queued Direct-FFI completions and push events into a hosted `HotDylib`.
    pub(crate) fn drain_direct_host_events(&mut self) -> bool {
        match self {
            Self::HotDylib {
                instance, bindings, ..
            } => drain_hot_direct(instance, bindings),
            Self::InProcess { .. } => false,
        }
    }

    /// Drains queued Direct-FFI replies/events and polls ready async tasks (without ticking the
    /// frame clock).
    pub(crate) fn drain_async_and_direct(&mut self) -> bool {
        let direct_dirty = self.drain_direct_host_events();
        match self {
            Self::InProcess { .. } => direct_dirty,
            Self::HotDylib { instance, .. } => direct_dirty | instance.poll_work(),
        }
    }

    /// Runs the app's frame-clock tick once when [`Self::tick_demand`] is due at `now_ms`.
    pub(crate) fn run_due_tick(&mut self, now_ms: u64) -> bool {
        if !matches!(self.tick_demand(now_ms), TickDemand::NextFrame) {
            return false;
        }
        match self {
            Self::InProcess { surface, .. } => surface.tick(now_ms),
            Self::HotDylib { instance, .. } => instance.tick(now_ms),
        }
    }

    /// Returns the hosted app's normalized next frame-clock tick demand at `now_ms`.
    pub(crate) fn tick_demand(&self, now_ms: u64) -> TickDemand {
        match self {
            Self::InProcess { surface, .. } => surface.tick_demand(now_ms),
            Self::HotDylib {
                instance,
                tick_hooks,
                ..
            } => instance
                .tick_demand(now_ms)
                .merge(tick_hooks.next_demand(now_ms)),
        }
        .normalize()
    }

    pub(crate) fn commit_frame(&mut self, frame_id: FrameId) -> Result<(), String> {
        match self {
            Self::InProcess {
                surface, backend, ..
            } => surface
                .commit_to(frame_id, &mut **backend)
                .map(|_| ())
                .map_err(|e| format!("commit failed: {e:?}")),
            Self::HotDylib {
                instance, replica, ..
            } => {
                let bytes = instance.render(frame_id);
                if bytes.is_empty() {
                    replica
                        .commit_changes(&ChangeSet::default())
                        .map(|_| ())
                        .map_err(|e| format!("clean frame commit failed: {e:?}"))
                } else {
                    replica
                        .submit_nv02_frame(bytes)
                        .map(|_| ())
                        .map_err(|e| format!("wire frame submit failed: {e:?}"))
                }
            }
        }
    }

    pub(crate) fn dispatch_events_with_close(
        &mut self,
        batch: &EventBatchBuf,
        close_buf: &mut EventBatchBuf,
    ) -> (bool, KeyOutcome) {
        match self {
            Self::InProcess {
                surface, backend, ..
            } => dispatch_with_close_request(
                backend.scene(),
                batch.as_validated(),
                close_buf,
                |part| {
                    let d = surface.dispatch_events(part);
                    let close = surface.take_close_request();
                    let outcome = surface.take_key_outcome();
                    (d, close, outcome)
                },
            ),
            Self::HotDylib {
                instance, replica, ..
            } => dispatch_with_close_request(
                replica.backend().scene(),
                batch.as_validated(),
                close_buf,
                |part| {
                    let d = instance.dispatch_events(part);
                    let close = instance.take_close_request();
                    let outcome = instance.take_key_outcome();
                    (d, close, outcome)
                },
            ),
        }
    }

    pub(crate) fn apply_hot_patch(
        &mut self,
        msg: &HotPatchMsg,
        sys_env: &TuiSystemEnv,
    ) -> Result<bool, String> {
        let Self::HotDylib {
            dylib_path,
            instance,
            replica,
            bindings,
            tick_hooks,
            launch_props,
        } = self
        else {
            return Ok(false);
        };
        match msg {
            HotPatchMsg::TemplatePatch { .. } => {
                let bytes = msg.to_bytes().map_err(|e| format!("encode patch: {e:?}"))?;
                Ok(instance.apply_hot_patch(&bytes))
            }
            HotPatchMsg::DylibReload {
                generation,
                dylib_path: raw,
                ..
            } => {
                let path = if raw.is_empty() {
                    dylib_path.clone()
                } else {
                    resolve_dylib_path(raw)
                };
                let prior = instance.snapshot_state().to_vec();
                let next_gen = (*generation).max(instance.generation().saturating_add(1));
                // Declare candidate binding holders BEFORE `next` so any panic unwind drops
                // `next` (unbinding/destroying the candidate dylib) strictly before its bindings.
                let (mut next_slot, mut next_direct, mut next_wake);
                let mut next =
                    HotAppInstance::load(&path, SurfaceId::ROOT, next_gen, Some(&prior))
                        .map_err(|e| format!("hot reload failed: {e}"))?;
                (next_slot, next_direct) = bindings.next_bindings_with_caps(
                    SurfaceId::ROOT,
                    next.has_host_interface(),
                    next.has_direct_host_interface(),
                );
                bind_hot_interfaces(
                    &mut next,
                    next_slot.as_ref().map(|b| b.callbacks()),
                    next_direct.as_ref().map(|b| b.env()),
                );
                // SAFETY: `next_wake` stays alive in `bindings` (or local before `next` drops)
                // until cleared via `set_wake_callback(None, null_mut())`.
                next_wake = bindings.prepare_wake(|cb, ctx| unsafe { next.set_wake_callback(cb, ctx) });
                apply_launch_props_to_dylib(&mut next, launch_props);
                unbind_hot_instance(instance, bindings);
                let (old_slot, old_direct) =
                    bindings.swap_active(next_slot.take(), next_direct.take(), next_wake.take());
                let old = std::mem::replace(&mut **instance, next);
                drop(old);
                let _ = instance.bind_tick_hooks(Some(tick_hooks.clone()));
                HostBindingState::discard_pair(bindings.services(), old_slot, old_direct);
                *dylib_path = path;
                let _ = sync_hot_theme(instance, bindings, sys_env.snapshot());
                replica.reset();
                Ok(true)
            }
            HotPatchMsg::DevStatus { .. }
            | HotPatchMsg::ReloadAck { .. }
            | HotPatchMsg::ClientHello { .. }
            | HotPatchMsg::DebugRequest { .. }
            | HotPatchMsg::DebugResponse { .. } => Ok(false),
        }
    }
}
