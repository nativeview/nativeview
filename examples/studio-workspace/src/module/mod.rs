//! Safe `NvApp` module wrapper for Aether Workspace + NV Studio.

mod app;

use std::path::Path;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    EventBatchBuf, FrameId, NvDirectHostEnv, NvHostCallbacks, SurfaceId,
};
use nativeview_app::{DirectEventBus, DirectHostHandle, ReactiveRuntimeApp};
use nativeview_desktop_menu::{ContextMenuRequest, DesktopMenuCapabilities};
use nativeview_host_services::ServiceError;
use nativeview_interop::traits::{
    ColorScheme, HighContrast, Locale, ReactiveTraitStore, ReducedMotion, TextScale,
};
use nativeview_system_env::SystemEnvEvent;
use nativeview_view::ReactiveSurface;

use crate::direct_host;
use crate::menu::{
    build_studio_menu, studio_panel_checked_patch, studio_view_radio_patches,
};
use crate::persist::{
    PersistConfig, PersistError, PersistOutcome, STUDIO_PERSIST_ENV_VAR, WorkspaceStore,
};
use crate::sdk::{HostEventSyncReport, StudioHostServices, StudioSystemEnv};
use crate::traits::{ModuleEnvironment, publish_host_traits};
use crate::state::{ActiveView, LayoutEngineMode, WorkspaceState};
use crate::{build_surface, ui};

/// Safe `NvApp` wrapper exported via `nv_get_interface` for native shells & Tier-2 hot-swap.
pub struct StudioWorkspaceModule {
    surface_id: SurfaceId,
    store: Arc<Mutex<WorkspaceState>>,
    host_services: Arc<StudioHostServices>,
    app: ReactiveRuntimeApp,
    mounted: bool,
    last_reported_layout_engine: LayoutEngineMode,
    last_state_buf: Vec<u8>,
    last_emitted_events: EventBatchBuf,
    persist_store: Option<WorkspaceStore>,
    persist_open_error: Option<String>,
    last_persisted_frame_count: u64,
    last_synced_menu_state: Option<(ActiveView, bool)>,
}

impl StudioWorkspaceModule {
    /// Creates a `StudioWorkspaceModule` backed by an explicit local persistence directory.
    pub fn create_with_persist_dir(
        surface_id: SurfaceId,
        dir: impl AsRef<Path>,
    ) -> Result<Self, PersistError> {
        Self::create_with_persist_config(surface_id, dir, PersistConfig::default())
    }

    /// Creates a `StudioWorkspaceModule` backed by an explicit local persistence directory and config.
    pub fn create_with_persist_config(
        surface_id: SurfaceId,
        dir: impl AsRef<Path>,
        config: PersistConfig,
    ) -> Result<Self, PersistError> {
        let persist = WorkspaceStore::open_with_config(dir, config)?;
        Ok(Self::assemble(
            surface_id,
            Arc::new(StudioHostServices::new()),
            Some(persist),
            None,
        ))
    }

    /// A module over `host_services` (e.g. [`StudioHostServices::new`] for deterministic headless
    /// runs), persisting where [`STUDIO_PERSIST_ENV_VAR`] points when it is set.
    pub fn with_services(surface_id: SurfaceId, host_services: Arc<StudioHostServices>) -> Self {
        Self::from_persist_result(
            surface_id,
            host_services,
            WorkspaceStore::open_from_env(),
            Some(STUDIO_PERSIST_ENV_VAR),
        )
    }

    /// A module over `host_services` that attempts to open local persistence at `dir`, surfacing
    /// any open failure via [`Self::persist_open_error`] instead of aborting construction.
    pub fn with_services_and_persist_dir(
        surface_id: SurfaceId,
        host_services: Arc<StudioHostServices>,
        dir: impl AsRef<Path>,
    ) -> Self {
        Self::from_persist_result(
            surface_id,
            host_services,
            Some(WorkspaceStore::open(dir)),
            None,
        )
    }

    fn from_persist_result(
        surface_id: SurfaceId,
        host_services: Arc<StudioHostServices>,
        open_res: Option<Result<WorkspaceStore, PersistError>>,
        env_var: Option<&str>,
    ) -> Self {
        let (persist_store, persist_open_error) = match open_res {
            Some(Ok(store)) => (Some(store), None),
            Some(Err(err)) => {
                let msg = err.to_string();
                #[cfg(not(target_arch = "wasm32"))]
                match env_var {
                    Some(var) => eprintln!("[nativeview-studio-workspace] Warning: persistence ({var}): {msg}"),
                    None => eprintln!("[nativeview-studio-workspace] Warning: persistence: {msg}"),
                }
                #[cfg(target_arch = "wasm32")]
                let _ = env_var;
                (None, Some(msg))
            }
            None => (None, None),
        };
        Self::assemble(surface_id, host_services, persist_store, persist_open_error)
    }

    fn assemble(
        surface_id: SurfaceId,
        host_services: Arc<StudioHostServices>,
        persist_store: Option<WorkspaceStore>,
        persist_open_error: Option<String>,
    ) -> Self {
        let mut initial = persist_store
            .as_ref()
            .map(|p| p.initial_state().clone())
            .unwrap_or_default();
        initial.sync_system_env(None, &host_services);
        let last_reported_layout_engine = initial.current.studio.layout_engine;
        let last_persisted_frame_count = initial.frame_count;
        let store = Arc::new(Mutex::new(initial));
        let app = build_surface(surface_id, Arc::clone(&store), Arc::clone(&host_services))
            .with_context(ModuleEnvironment);
        let initial = store.lock().unwrap_or_else(|e| e.into_inner());
        publish_host_traits(app.traits(), initial.trait_store(), true, true);
        drop(initial);
        Self {
            surface_id,
            last_reported_layout_engine,
            last_persisted_frame_count,
            store,
            host_services,
            app,
            mounted: false,
            last_state_buf: Vec::new(),
            last_emitted_events: EventBatchBuf::new(),
            persist_store,
            persist_open_error,
            last_synced_menu_state: None,
        }
    }

    /// Returns the lean `NV_IFACE_HOST = 5` + `ServiceSlots` handle.
    pub fn host_services(&self) -> &Arc<StudioHostServices> {
        &self.host_services
    }

    pub fn persist_store(&self) -> Option<&WorkspaceStore> {
        self.persist_store.as_ref()
    }

    /// Returns the diagnostic error string if opening `STUDIO_PERSIST_ENV_VAR` failed.
    pub fn persist_open_error(&self) -> Option<&str> {
        self.persist_open_error.as_deref()
    }

    pub fn persist_now(&mut self) -> Option<Result<PersistOutcome, PersistError>> {
        self.persist_store.as_ref()?;
        let snapshot = self.state_snapshot();
        self.last_persisted_frame_count = snapshot.frame_count;
        self.persist_store
            .as_mut()
            .map(|store| store.save(&snapshot))
    }

    fn persist_if_dirty(&mut self) {
        if self.persist_store.is_none() {
            return;
        }
        let snapshot = {
            let guard = self.store.lock().unwrap_or_else(|e| e.into_inner());
            if guard.frame_count == self.last_persisted_frame_count {
                return;
            }
            guard.clone()
        };
        if let Some(persist) = self.persist_store.as_mut()
            && persist.save(&snapshot).is_ok()
        {
            self.last_persisted_frame_count = snapshot.frame_count;
        }
    }

    /// Cheap O(1) state-mutation stamp covering frame count, history commits, and env traits.
    fn state_stamp(&self) -> (u64, u64, u64) {
        let g = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let ts = &g.trait_store.0;
        let env_rev = ts.revision::<ColorScheme>()
            .wrapping_add(ts.revision::<Locale>())
            .wrapping_add(ts.revision::<TextScale>())
            .wrapping_add(ts.revision::<HighContrast>())
            .wrapping_add(ts.revision::<ReducedMotion>());
        (g.frame_count, g.commit_seq, env_rev)
    }

    /// Mutates the authoritative state. Once mounted this routes through `StudioStore` so only
    /// affected domain subscribers re-render.
    fn update_state<R>(&mut self, f: impl FnOnce(&mut WorkspaceState) -> R) -> R {
        if self.mounted
            && let Some(store) = self
                .app
                .in_root_scope(ui::store::StudioStore::from_root)
        {
            return self.app.in_root_scope(|| store.update(f));
        }
        let mut guard = self.store.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }

    /// Direct zero-serialization access to the underlying [`ReactiveSurface`].
    pub fn surface(&self) -> &ReactiveSurface {
        self.app.surface()
    }

    pub fn surface_mut(&mut self) -> &mut ReactiveSurface {
        self.app.surface_mut()
    }

    /// Direct access to the owning [`ReactiveRuntimeApp`].
    pub fn runtime_app(&self) -> &ReactiveRuntimeApp {
        &self.app
    }

    pub fn runtime_app_mut(&mut self) -> &mut ReactiveRuntimeApp {
        &mut self.app
    }

    /// Root `NV_IFACE_DIRECT_HOST = 6` binding handle.
    pub fn direct_host(&self) -> &DirectHostHandle {
        self.app.direct_host()
    }

    /// Root Direct-FFI push-event bus.
    pub fn direct_events(&self) -> &DirectEventBus {
        self.app.direct_events()
    }

    /// Root [`ReactiveTraitStore`] shared with mounted Studio components.
    pub fn traits(&self) -> &ReactiveTraitStore {
        self.app.traits()
    }

    /// Reconciles and commits the workspace directly into `backend` via [`nativeview_engine::StoreBackend`].
    pub fn commit_to<B: nativeview_engine::StoreBackend>(
        &mut self,
        frame_id: FrameId,
        backend: &mut B,
    ) -> Result<nativeview_engine::BackendApplyStats, nativeview_engine::BackendError> {
        let (_, stats) = self.commit_to_timed(frame_id, backend)?;
        Ok(stats)
    }

    /// Timed variant of [`Self::commit_to`] returning `(reconcile_us, stats)`.
    pub fn commit_to_timed<B: nativeview_engine::StoreBackend>(
        &mut self,
        frame_id: FrameId,
        backend: &mut B,
    ) -> Result<(u64, nativeview_engine::BackendApplyStats), nativeview_engine::BackendError> {
        self.mounted = true;
        self.app.commit_to_timed(frame_id, backend)
    }

    pub fn state_snapshot(&self) -> WorkspaceState {
        self.store
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }

    /// Applies direct typed [`SystemEnvEvent`]s into the studio store with zero byte serialization.
    pub fn dispatch_system_env_events(&mut self, events: &[SystemEnvEvent]) -> bool {
        let report = self.host_services.dispatch_system_env_events(events);
        self.apply_env_report(report)
    }

    fn apply_env_report(&mut self, report: HostEventSyncReport) -> bool {
        let responses = report.non_cancelled_responses;
        let changed = report.env_changed() && {
            let traits = self.app.traits().clone();
            self.update_state(|state| report.apply_to(state, &traits))
        };
        changed || responses > 0
    }

    /// Binds or unbinds lean `NV_IFACE_HOST = 5` callbacks (`SERVICE_WINDOW` / `SERVICE_CHANNEL`).
    pub fn bind_host_sync(&mut self, callbacks: Option<NvHostCallbacks>) -> bool {
        self.host_services.bind_host(callbacks);
        false
    }

    /// Returns the detected native desktop-menu capabilities for the active host.
    pub fn desktop_menu_capabilities(&self) -> DesktopMenuCapabilities {
        direct_host::desktop_menu_capabilities(Some(self.app.direct_host()), Some(self.host_services.slots()))
    }

    /// Opens a native OS context menu via the unified Direct-FFI bridge or `ServiceSlots`.
    pub fn show_desktop_context_menu(&self, req: ContextMenuRequest) -> bool {
        direct_host::show_desktop_context_menu(Some(self.app.direct_host()), Some(self.host_services.slots()), req)
    }

    /// Writes `text` to the host clipboard via the unified Direct-FFI bridge or `ServiceSlots`.
    pub fn copy_text(&self, text: &str) -> Result<(), ServiceError> {
        direct_host::copy_text(Some(self.app.direct_host()), Some(self.host_services.slots()), text)
    }

    /// Reads text from the host clipboard via the unified Direct-FFI bridge or `ServiceSlots`.
    pub fn read_clipboard_text(&self) -> Result<Option<String>, ServiceError> {
        direct_host::read_clipboard_text(Some(self.app.direct_host()), Some(self.host_services.slots()))
    }

    /// Binds or unbinds `NV_IFACE_DIRECT_HOST = 6` (`NvDirectHostEnv`) on the single root
    /// [`ReactiveRuntimeApp::direct_host`] and returns `true` only when visible Studio state changed
    /// or a mounted surface transitioned host bindings.
    pub fn bind_direct_host_sync(&mut self, env: Option<NvDirectHostEnv>) -> bool {
        if self.app.direct_host().matches_env(env) {
            return false;
        }
        let _ = self.app.bind_direct_host_sync(env);
        let rev = env.map(|_| self.app.direct_host().binding_revision());
        let mounted = self.mounted;
        self.app.in_root_scope(|| {
            if mounted {
                direct_host::release_host_bound_state();
            }
            direct_host::LaunchUrlSync::from_root().record(rev);
        });
        if rev.is_none() {
            self.last_synced_menu_state = None;
            return self.mounted;
        }
        let direct = self.app.direct_host().clone();
        let services = Arc::clone(&self.host_services);
        let slots = Some(services.slots());
        let fetched_env = direct_host::fetch_system_env(Some(&direct), slots).ok();
        let pending_urls = direct_host::drain_pending_urls(Some(&direct), slots);
        let traits = self.app.traits().clone();
        let (env_changed, url_changed, active_view, panel_open, frame_count) = self.update_state(|state| {
            let env_changed = fetched_env.is_some_and(|env| {
                let changed = state.apply_system_env(env);
                publish_host_traits(&traits, state.trait_store(), true, true) || changed
            });
            let mut url_changed = false;
            for url in &pending_urls {
                url_changed |= direct_host::apply_launch_url(state, url);
            }
            (env_changed, url_changed, state.current.active_view, state.current.studio.panel_open, state.frame_count)
        });
        let caps = direct_host::desktop_menu_capabilities(Some(&direct), slots);
        let items = build_studio_menu(active_view, panel_open, caps.has_app_menu_bar);
        if direct_host::install_desktop_menu(Some(&direct), slots, self.surface_id.raw(), items) {
            self.last_synced_menu_state = Some((active_view, panel_open));
        }
        if url_changed {
            self.persist_if_dirty();
        } else if env_changed {
            self.last_persisted_frame_count = frame_count;
        }
        env_changed || url_changed || self.mounted
    }

    /// Two-way incremental sync: pushes O(1) checkbox & radio patches when view or panel changes.
    fn sync_native_menu_state(&mut self) {
        let direct = self.app.direct_host();
        let slots = Some(self.host_services.slots());
        let caps = direct_host::desktop_menu_capabilities(Some(direct), slots);
        if !(caps.has_app_menu_bar || caps.has_window_menu_bar) {
            return;
        }
        let (active_view, panel_open) = {
            let g = self.store.lock().unwrap_or_else(|e| e.into_inner());
            (g.current.active_view, g.current.studio.panel_open)
        };
        let prev = self.last_synced_menu_state;
        if prev == Some((active_view, panel_open)) {
            return;
        }
        if prev.is_none_or(|(_, p)| p != panel_open) {
            let _ = direct_host::update_desktop_menu_item(Some(direct), slots, studio_panel_checked_patch(panel_open));
        }
        if prev.is_none_or(|(v, _)| v != active_view) {
            for patch in studio_view_radio_patches(active_view) {
                let _ = direct_host::update_desktop_menu_item(Some(direct), slots, patch);
            }
        }
        self.last_synced_menu_state = Some((active_view, panel_open));
    }

    /// Restores workspace state from binary [`WorkspaceState`] snapshot bytes; returns `false` if
    /// corrupt or version-mismatched. Rebuilds the surface while preserving live host state.
    pub fn try_restore_state(&mut self, state: &[u8]) -> bool {
        let Some(restored) = WorkspaceState::from_bytes(state) else { return false };
        *self.store.lock().unwrap_or_else(|e| e.into_inner()) = restored;
        let mut next = build_surface(self.surface_id, Arc::clone(&self.store), Arc::clone(&self.host_services))
            .with_context(ModuleEnvironment);
        next.inherit_host_state_from(&mut self.app);
        // The inherited binding's launch URL was already applied; restored state must win.
        let rev = next.direct_host().peek_env().map(|_| next.direct_host().binding_revision());
        next.in_root_scope(|| direct_host::LaunchUrlSync::from_root().record(rev));
        self.app = next;
        self.mounted = false;
        self.last_synced_menu_state = None;
        true
    }
}

impl HostEventSyncReport {
    pub(crate) fn apply_to(self, state: &mut WorkspaceState, traits: &ReactiveTraitStore) -> bool {
        let theme = self.updated_theme.is_some();
        let locale = self.updated_locale.is_some();
        let changed = if self.updated_theme.is_some_and(|t| t != state.system_env.theme)
            || self.updated_locale.as_ref().is_some_and(|l| *l != state.system_env.locale)
        {
            state.apply_system_env(StudioSystemEnv {
                theme: self.updated_theme.unwrap_or(state.system_env.theme),
                locale: self.updated_locale.unwrap_or_else(|| state.system_env.locale.clone()),
            })
        } else {
            false
        };
        publish_host_traits(traits, state.trait_store(), theme, locale) || changed
    }
}
