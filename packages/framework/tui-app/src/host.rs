//! The hosted app ([`AppHost`]) and the terminal's [`TuiSystemEnv`] Direct-FFI provider.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    ColorScheme, EventBatchBuf, FrameId, KeyOutcome, NvModStatus, OwnedHostOps, SurfaceId,
    SurfaceToken, NV_DIRECT_EVENT_FLAG_RETAINED,
};
use nativeview_backend_tui::terminal::tty::TerminalSize;
use nativeview_backend_tui::{AppTickHooksCompositorHook, TuiBackend};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{HotPatchMsg, RuntimeApp, SharedTickHooks, StoreBackend, StoreWireReplica, TickDemand};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_system_env::{
    emit_system_env_theme_changed, LocaleSnapshot, NvModSystemEnvHostOps, RawThemeSnapshot,
    SystemEnvBackend, SystemEnvService, ThemeSnapshot, EVENT_THEME_CHANGED,
    NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nativeview_tables::tables::core_realization_order;
use nv_runtime::direct::nv_runtime_direct_event_sink;
use nv_runtime::{
    dispatch_with_close_request, resolve_dylib_path, CoreHostServices, InProcessApp, ManagedHotApp,
};

use crate::{TuiAppSource, TuiSystems};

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

/// The app a terminal session shows.
pub(crate) enum AppHost {
    InProcess {
        app: Box<InProcessApp<ReactiveRuntimeApp>>,
        backend: Box<TuiBackend>,
    },
    HotDylib {
        dylib_path: PathBuf,
        app: Box<ManagedHotApp>,
        replica: Box<StoreWireReplica<TuiBackend>>,
    },
}

fn sync_hot_theme(app: &mut ManagedHotApp, snap: ThemeSnapshot) -> bool {
    if app.has_direct_binding() {
        app.drain_direct_host_events()
    } else {
        app.dispatch_direct_event(
            NV_MOD_SYSTEM_ENV_SERVICE_ID,
            EVENT_THEME_CHANGED,
            NV_DIRECT_EVENT_FLAG_RETAINED,
            &snap.to_repr_c_bytes(),
        )
    }
}

impl AppHost {
    pub(crate) fn open(
        source: TuiAppSource,
        systems: TuiSystems,
        cols: u16,
        rows: u16,
        initial_scheme: ColorScheme,
        services: Option<&Arc<CoreHostServices>>,
        launch_props: &[(String, String)],
    ) -> Result<Self, String> {
        let mut backend = TuiBackend::new(cols, rows);
        backend.set_auto_paint(false);
        let _ = backend.set_color_scheme(initial_scheme);
        (systems.register)(&mut backend);
        match source {
            TuiAppSource::InProcess(build) => {
                let app = build();
                let _ = app.set_color_scheme(initial_scheme);
                Ok(Self::in_process(app, backend, services))
            }
            TuiAppSource::Dylib(path) => {
                let tick_hooks = match services {
                    Some(svc) => {
                        let svc = Arc::clone(svc);
                        SharedTickHooks::with_on_wake(Arc::new(move || svc.request_frame_wake()))
                    }
                    None => SharedTickHooks::new(),
                };
                backend.register_frame_hook(AppTickHooksCompositorHook::new(tick_hooks.clone()));
                let mut app = ManagedHotApp::load_with_props(
                    &path,
                    SurfaceId::ROOT,
                    None,
                    launch_props,
                )
                .map_err(|e| format!("failed to load dylib '{}': {e}", path.display()))?;
                if let Some(svc) = services {
                    let _ = app.bind_host_services(Some(Arc::clone(svc)));
                }
                let _ = app.bind_tick_hooks(Some(tick_hooks));
                let replica = Box::new(StoreWireReplica::new(backend, core_realization_order()));
                Ok(Self::HotDylib {
                    dylib_path: path,
                    app: Box::new(app),
                    replica,
                })
            }
        }
    }

    pub(crate) fn in_process(
        app: ReactiveRuntimeApp,
        backend: TuiBackend,
        services: Option<&Arc<CoreHostServices>>,
    ) -> Self {
        let mut app = InProcessApp::new(app, SurfaceId::ROOT);
        if let Some(services) = services {
            let wake = Arc::clone(services);
            app.set_wake(Arc::new(move || wake.request_frame_wake()));
            let _ = app.bind_host_services(Some(Arc::clone(services)));
        }
        Self::InProcess {
            app: Box::new(app),
            backend: Box::new(backend),
        }
    }

    /// Applies a live terminal [`ColorScheme`] transition across [`TuiBackend`]'s `MediaEnv`,
    /// `TuiSystemEnv`, and the hosted app, returning `true`
    /// when a re-render is needed.
    pub(crate) fn apply_color_scheme(
        &mut self,
        scheme: ColorScheme,
        sys_env: &TuiSystemEnv,
    ) -> bool {
        let (snap, env_changed) = sys_env.update_color_scheme(scheme);
        let media_changed = self.backend_mut().set_color_scheme(scheme);
        let app_changed = match self {
            Self::InProcess { app, .. } => app.app().set_color_scheme(scheme),
            Self::HotDylib { app, .. } => env_changed && sync_hot_theme(app, snap),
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
            Self::InProcess { app, backend } => (app.app().surface().store(), backend),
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

    /// Drains queued Direct-FFI completions and push events into the app.
    pub(crate) fn drain_direct_host_events(&mut self) -> bool {
        match self {
            Self::HotDylib { app, .. } => app.drain_direct_host_events(),
            Self::InProcess { app, .. } => app.drain_direct_host_events(),
        }
    }

    /// Drains queued Direct-FFI replies/events and polls ready async tasks (without ticking the
    /// frame clock).
    pub(crate) fn drain_async_and_direct(&mut self) -> bool {
        let direct_dirty = self.drain_direct_host_events();
        match self {
            Self::InProcess { app, .. } => direct_dirty | app.poll_async_work(),
            Self::HotDylib { app, .. } => direct_dirty | app.poll_work(),
        }
    }

    /// Runs the app's frame-clock tick once when [`Self::tick_demand`] is due at `now_ms`.
    pub(crate) fn run_due_tick(&mut self, now_ms: u64) -> bool {
        if !matches!(self.tick_demand(now_ms), TickDemand::NextFrame) {
            return false;
        }
        match self {
            Self::InProcess { app, .. } => app.app_mut().tick(now_ms),
            Self::HotDylib { app, .. } => app.tick(now_ms),
        }
    }

    /// Returns the hosted app's normalized next frame-clock tick demand at `now_ms`.
    pub(crate) fn tick_demand(&self, now_ms: u64) -> TickDemand {
        match self {
            Self::InProcess { app, .. } => app.app().tick_demand(now_ms),
            Self::HotDylib { app, .. } => {
                let hook_demand = app
                    .tick_hooks()
                    .map_or(TickDemand::Idle, |h| h.next_demand(now_ms));
                app.tick_demand(now_ms).merge(hook_demand)
            }
        }
        .normalize()
    }

    pub(crate) fn commit_frame(&mut self, frame_id: FrameId) -> Result<(), String> {
        match self {
            Self::InProcess { app, backend } => app
                .app_mut()
                .commit_to(frame_id, &mut **backend)
                .map(|_| ())
                .map_err(|e| format!("commit failed: {e:?}")),
            Self::HotDylib { app, replica, .. } => {
                let bytes = app.render(frame_id);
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

    /// Emits any pending host-computed edit geometry events (such as caret/selection bounding
    /// rects) from the TUI backend into `batch` and dispatches them to the app.
    pub(crate) fn flush_edit_geometry_events(
        &mut self,
        ts: nativeview_abi::TimestampUs,
        batch: &mut EventBatchBuf,
        close_buf: &mut EventBatchBuf,
    ) -> bool {
        batch.clear();
        {
            let (store, backend) = self.store_and_backend();
            nativeview_backend_tui::RetainedEditHost::sync_edit_geometry_events(
                backend,
                store,
                nativeview_abi::SurfaceId::ROOT,
                ts,
                batch,
            );
        }
        if batch.is_empty() {
            return false;
        }
        self.dispatch_events_with_close(batch, close_buf).0
    }

    pub(crate) fn dispatch_events_with_close(
        &mut self,
        batch: &EventBatchBuf,
        close_buf: &mut EventBatchBuf,
    ) -> (bool, KeyOutcome) {
        match self {
            Self::InProcess { app, backend } => dispatch_with_close_request(
                backend.scene(),
                batch.as_validated(),
                close_buf,
                |part| {
                    let app = app.app_mut();
                    let d = app.dispatch_events(part);
                    let close = app.take_close_request();
                    let outcome = app.take_key_outcome();
                    (d, close, outcome)
                },
            ),
            Self::HotDylib { app, replica, .. } => dispatch_with_close_request(
                replica.backend().scene(),
                batch.as_validated(),
                close_buf,
                |part| {
                    let d = app.dispatch_events(part);
                    let close = app.take_close_request();
                    let outcome = app.take_key_outcome();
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
            app,
            replica,
        } = self
        else {
            return Ok(false);
        };
        match msg {
            HotPatchMsg::SourceEdits { .. } => {
                let bytes = msg.to_bytes().map_err(|e| format!("encode patch: {e:?}"))?;
                Ok(msg.outcome(app.apply_hot_patch(&bytes))?)
            }
            HotPatchMsg::DylibReload {
                generation,
                base_generation,
                dylib_path: raw,
                place_remap,
                ..
            } => {
                let path = if raw.is_empty() {
                    dylib_path.clone()
                } else {
                    resolve_dylib_path(raw)
                };
                app.reload(&path, SurfaceId::ROOT, *generation, *base_generation, place_remap)
                    .map_err(|e| format!("hot reload failed: {e}"))?;
                *dylib_path = path;
                if !app.has_direct_binding() {
                    let _ = sync_hot_theme(app, sys_env.snapshot());
                }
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
