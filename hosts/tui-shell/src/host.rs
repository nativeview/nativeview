//! Hosted NV app wrapper (`AppHost`) and live terminal [`TuiSystemEnv`] Direct-FFI provider.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    ColorScheme, EventBatchBuf, FrameId, KeyOutcome, NvMapEntry, NvModStatus, NvStrSlice, NvValue,
    OwnedHostOps, SurfaceId, SurfaceToken, NV_DIRECT_EVENT_FLAG_RETAINED,
};
use nativeview_backend_tui::terminal::tty::TerminalSize;
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::loader::HotAppInstance;
use nativeview_engine::{HotPatchMsg, StoreBackend, StoreWireReplica};
use nativeview_store::{ChangeSet, NodeStore, RealizationOrder};
use nativeview_system_env::{
    emit_system_env_theme_changed, LocaleSnapshot, NvModSystemEnvHostOps, RawThemeSnapshot,
    SystemEnvBackend, SystemEnvService, ThemeSnapshot, EVENT_THEME_CHANGED,
    NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nativeview_view::ReactiveSurface;
use nv_runtime::direct::nv_runtime_direct_event_sink;
use nv_runtime::{
    dispatch_with_close_request, resolve_dylib_path, CoreHostServices, SlotHostBinding,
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
        instance: Box<HotAppInstance>,
        replica: Box<StoreWireReplica<TuiBackend>>,
        slot_binding: Option<Arc<SlotHostBinding>>,
        launch_props: Vec<(String, String)>,
    },
}

impl Drop for AppHost {
    fn drop(&mut self) {
        if let Self::HotDylib { instance, .. } = self {
            let _ = instance.bind_host(None);
        }
    }
}

pub(crate) fn dispatch_theme_snapshot_to_dylib(
    instance: &mut HotAppInstance,
    snap: ThemeSnapshot,
) -> bool {
    instance.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &snap.to_repr_c_bytes(),
    )
}

fn apply_launch_props_to_dylib(instance: &mut HotAppInstance, props: &[(String, String)]) {
    if props.is_empty() {
        return;
    }
    let entries: Vec<NvMapEntry> = props
        .iter()
        .map(|(k, v)| NvMapEntry {
            key: NvStrSlice::from_str(k),
            value: NvValue::from_str(v),
        })
        .collect();
    let _ = instance.set_props(&entries);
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
                let mut instance = Box::new(
                    HotAppInstance::load(path, SurfaceId::ROOT, 1, None)
                        .map_err(|e| format!("failed to load dylib '{}': {e}", path.display()))?,
                );
                apply_launch_props_to_dylib(&mut instance, launch_props);
                let slot_binding = services.map(|svc| {
                    let binding = svc.new_slot_binding();
                    let _ = instance.bind_host(Some(binding.callbacks()));
                    binding
                });
                let replica = Box::new(StoreWireReplica::new(backend, RealizationOrder::default()));
                Ok(Self::HotDylib {
                    dylib_path: path.clone(),
                    instance,
                    replica,
                    slot_binding,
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
            Self::HotDylib { instance, .. } => {
                if env_changed {
                    dispatch_theme_snapshot_to_dylib(instance, snap)
                } else {
                    false
                }
            }
        };
        if media_changed && !app_changed {
            let (store, backend) = self.store_and_backend();
            let empty = ChangeSet::default();
            let _ = backend.commit(store, &empty);
        }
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
                replica
                    .submit_nv02_frame(bytes)
                    .map(|_| ())
                    .map_err(|e| format!("wire frame submit failed: {e:?}"))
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
            slot_binding,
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
                let mut next =
                    HotAppInstance::load(&path, SurfaceId::ROOT, next_gen, Some(&prior))
                        .map_err(|e| format!("hot reload failed: {e}"))?;
                let _ = instance.bind_host(None);
                if let Some(binding) = slot_binding.as_ref() {
                    let _ = next.bind_host(Some(binding.callbacks()));
                }
                apply_launch_props_to_dylib(&mut next, launch_props);
                let _ = dispatch_theme_snapshot_to_dylib(&mut next, sys_env.snapshot());
                **instance = next;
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
