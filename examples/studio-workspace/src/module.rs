//! Safe `NveApp` module wrapper for Aether Workspace + NVE Studio.

use std::path::Path;
use std::sync::{Arc, Mutex};

use nve_abi::{
    EventBatchBuf, FrameId, HostServiceId, LayoutEvent, NveDirectHostEnv, NveGestureDisposition,
    NveHostCallbacks, NveIntrinsicSize, NvePropsRef, NveSizeConstraints, ScrollEvent, SurfaceId,
    TimestampUs, ValidatedEvents, ROOT_NODE_ID,
};
use nve_desktop_menu::{ContextMenuRequest, DesktopMenuCapabilities};
use nve_dioxus::DioxusSurface;
use nve_engine::{HotPatchMsg, NveApp};
use nve_host_services::ServiceError;
use nve_interop::traits::{ColorScheme, HighContrast, Locale, ReducedMotion, TextScale};
use nve_system_env::SystemEnvEvent;

use crate::direct_host;
use crate::menu::{
    build_studio_menu, studio_panel_checked_patch, studio_view_radio_patches,
};
use crate::persist::{
    PersistConfig, PersistError, PersistOutcome, STUDIO_PERSIST_ENV_VAR, WorkspaceStore,
};
use crate::props::{PropUpdates, apply_prop_updates};
use crate::sdk::{HostEventSyncReport, StudioHostServices};
use crate::state::{ActiveView, LayoutEngineMode, WorkspaceState};
use crate::{build_surface, ui};

/// Safe `NveApp` wrapper exported via `nve_get_interface` for native shells & Tier-2 hot-swap.
pub struct StudioWorkspaceModule {
    surface_id: SurfaceId,
    store: Arc<Mutex<WorkspaceState>>,
    host_services: Arc<StudioHostServices>,
    surface: DioxusSurface,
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
            Arc::new(StudioHostServices::native()),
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
                    Some(var) => eprintln!("[nve-studio-workspace] Warning: persistence ({var}): {msg}"),
                    None => eprintln!("[nve-studio-workspace] Warning: persistence: {msg}"),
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
        let initial = persist_store
            .as_ref()
            .map(|p| p.initial_state().clone())
            .unwrap_or_default();
        let last_reported_layout_engine = initial.current.studio.layout_engine;
        let last_persisted_frame_count = initial.frame_count;
        let store = Arc::new(Mutex::new(initial));
        let surface = build_surface(surface_id, Arc::clone(&store), Arc::clone(&host_services));
        Self {
            surface_id,
            last_reported_layout_engine,
            last_persisted_frame_count,
            store,
            host_services,
            surface,
            mounted: false,
            last_state_buf: Vec::new(),
            last_emitted_events: EventBatchBuf::new(),
            persist_store,
            persist_open_error,
            last_synced_menu_state: None,
        }
    }

    /// Returns the lean `NVE_IFACE_HOST = 5` + `ServiceSlots` handle.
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
                .surface
                .in_root_scope(ui::store::StudioStore::from_root)
        {
            return self.surface.in_root_scope(|| store.update(f));
        }
        let mut guard = self.store.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }

    /// Direct zero-serialization access to the underlying [`DioxusSurface`].
    pub fn surface(&self) -> &DioxusSurface {
        &self.surface
    }

    pub fn surface_mut(&mut self) -> &mut DioxusSurface {
        &mut self.surface
    }

    /// Polls ready Dioxus async tasks against `waker`, returning `true` when dirty.
    pub fn poll_work(&mut self, waker: &core::task::Waker) -> bool {
        self.surface.poll_work(waker)
    }

    /// Reconciles and commits the workspace directly into `backend` via [`nve_engine::StoreBackend`].
    pub fn commit_to<B: nve_engine::StoreBackend>(
        &mut self,
        frame_id: FrameId,
        backend: &mut B,
    ) -> Result<nve_engine::BackendApplyStats, nve_engine::BackendError> {
        let (_, stats) = self.commit_to_timed(frame_id, backend)?;
        Ok(stats)
    }

    /// Timed variant of [`Self::commit_to`] returning `(reconcile_us, stats)`.
    pub fn commit_to_timed<B: nve_engine::StoreBackend>(
        &mut self,
        frame_id: FrameId,
        backend: &mut B,
    ) -> Result<(u64, nve_engine::BackendApplyStats), nve_engine::BackendError> {
        self.mounted = true;
        self.surface.commit_to_timed(frame_id, backend)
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
        let scale_changed = report
            .updated_theme
            .is_some_and(|t| self.surface.set_text_scale(t.font_scale()));
        let changed = report.env_changed()
            && self.update_state(|state| {
                let mut next = state.system_env.clone();
                if let Some(theme) = report.updated_theme {
                    next.theme = theme;
                }
                if let Some(locale) = report.updated_locale {
                    next.locale = locale;
                }
                state.apply_system_env(next)
            });
        changed || scale_changed || report.non_cancelled_responses > 0
    }

    /// Binds or unbinds lean `NVE_IFACE_HOST = 5` callbacks (`SERVICE_WINDOW` / `SERVICE_CHANNEL`).
    pub fn bind_host_sync(&mut self, callbacks: Option<NveHostCallbacks>) -> bool {
        self.host_services.bind_host(callbacks);
        false
    }

    /// Returns the detected native desktop-menu capabilities for the active host.
    pub fn desktop_menu_capabilities(&self) -> DesktopMenuCapabilities {
        direct_host::desktop_menu_capabilities(Some(self.surface.direct_host()), Some(self.host_services.slots()))
    }

    /// Opens a native OS context menu via the unified Direct-FFI bridge or `ServiceSlots`.
    pub fn show_desktop_context_menu(&self, req: ContextMenuRequest) -> bool {
        direct_host::show_desktop_context_menu(Some(self.surface.direct_host()), Some(self.host_services.slots()), req)
    }

    /// Writes `text` to the host clipboard via the unified Direct-FFI bridge or `ServiceSlots`.
    pub fn copy_text(&self, text: &str) -> Result<(), ServiceError> {
        direct_host::copy_text(Some(self.surface.direct_host()), Some(self.host_services.slots()), text)
    }

    /// Reads text from the host clipboard via the unified Direct-FFI bridge or `ServiceSlots`.
    pub fn read_clipboard_text(&self) -> Result<Option<String>, ServiceError> {
        direct_host::read_clipboard_text(Some(self.surface.direct_host()), Some(self.host_services.slots()))
    }

    /// Binds or unbinds `NVE_IFACE_DIRECT_HOST = 6` (`NveDirectHostEnv`) on the single root
    /// [`DioxusSurface::direct_host`] and returns `true` only when visible Studio state changed
    /// or a mounted surface transitioned host bindings.
    pub fn bind_direct_host_sync(&mut self, env: Option<NveDirectHostEnv>) -> bool {
        if self.surface.direct_host().matches_env(env) {
            if env.is_none() {
                let _ = self.surface.bind_direct_host(None);
            }
            return false;
        }
        let had_prev = self.surface.direct_host().peek_env().is_some();
        if self.mounted {
            #[cfg(feature = "filesystem")]
            let prev_direct = self.surface.direct_host().clone();
            self.surface.in_root_scope(|| {
                #[cfg(feature = "filesystem")]
                if had_prev && let Some(ctrl) = direct_host::FsOpController::from_root() {
                    ctrl.cancel_all(&prev_direct);
                }
                if let Some(sync_ctrl) = crate::collab::try_use_studio_sync() {
                    sync_ctrl.set_auth_token(None);
                }
            });
        }
        let is_some = env.is_some();
        let binding_changed = self.surface.bind_direct_host(env);
        if !is_some {
            self.host_services.record_direct_rev_synced(u64::MAX);
            self.last_synced_menu_state = None;
            return self.mounted && (had_prev || binding_changed);
        }
        let rev = self.surface.direct_host().binding_revision();
        self.host_services.record_direct_rev_synced(rev);
        let direct = self.surface.direct_host().clone();
        let services = Arc::clone(&self.host_services);
        let slots = Some(services.slots());
        let fetched_env = direct_host::fetch_system_env(Some(&direct), slots).ok();
        let pending_urls = direct_host::drain_pending_urls(Some(&direct), slots).unwrap_or_default();
        let scale_changed = fetched_env
            .as_ref()
            .is_some_and(|e| self.surface.set_text_scale(e.theme.font_scale()));
        let (state_changed, active_view, panel_open) = self.update_state(|state| {
            let mut changed = fetched_env.is_some_and(|e| state.apply_system_env(e));
            for url in &pending_urls {
                changed |= direct_host::apply_launch_url(state, url);
            }
            (changed, state.current.active_view, state.current.studio.panel_open)
        });
        let caps = direct_host::desktop_menu_capabilities(Some(&direct), slots);
        let items = build_studio_menu(active_view, panel_open, caps.has_app_menu_bar);
        if direct_host::install_desktop_menu(Some(&direct), slots, u64::from(self.surface_id.raw()), items) {
            self.last_synced_menu_state = Some((active_view, panel_open));
        }
        if state_changed {
            self.persist_if_dirty();
        }
        state_changed || scale_changed || (self.mounted && binding_changed)
    }

    /// Two-way incremental sync: pushes O(1) checkbox & radio patches when view or panel changes.
    fn sync_native_menu_state(&mut self) {
        let direct = self.surface.direct_host();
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
        let next = build_surface(self.surface_id, Arc::clone(&self.store), Arc::clone(&self.host_services));
        next.inherit_host_state_from(&self.surface);
        if next.direct_host().peek_env().is_some() {
            self.host_services.record_direct_rev_synced(0);
        }
        self.surface = next;
        self.mounted = false;
        self.last_synced_menu_state = None;
        true
    }
}

impl NveApp for StudioWorkspaceModule {
    /// The native entry point: seeded from the OS appearance and locale until a host binds.
    fn create(surface_id: SurfaceId) -> Self {
        Self::with_services(surface_id, Arc::new(StudioHostServices::native()))
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        self.mounted = true;
        self.surface.render_nve2_slice(frame_id)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut handled_host_event = false;
        for ev in events.iter() {
            if ev.layout_event() == Some(LayoutEvent::Layout)
                && ev.node() == ROOT_NODE_ID
                && ev.width() > 0.0
            {
                handled_host_event |= self.update_state(|state| {
                    let prev_stream_h = state.current.stream.viewport_height;
                    let mask = state.update_viewport_with_mask(ev.width(), ev.height());
                    mask.any_breakpoint_changed()
                        || (state.current.active_view == ActiveView::Stream100k
                            && state.current.stream.viewport_height != prev_stream_h)
                });
            } else if ev.scroll_event() == Some(ScrollEvent::Scroll) {
                handled_host_event |= self.update_state(|state| {
                    let streaming = state.current.active_view == ActiveView::Stream100k;
                    if streaming {
                        let y = ev.y();
                        state.set_stream_scroll_offset(if y.is_finite() && y >= 0.0 {
                            y as u32
                        } else {
                            0
                        });
                    }
                    streaming
                });
            }
        }
        let handled_ui = self.surface.dispatch_events(events);
        if handled_host_event || handled_ui {
            self.sync_native_menu_state();
            self.persist_if_dirty();
        }
        handled_host_event || handled_ui
    }

    fn measure(&mut self, constraints: NveSizeConstraints) -> NveIntrinsicSize {
        let clamp_axis = |min_in: f32, max_in: f32, lo: f32, hi: f32, default: f32| {
            let min_v = min_in.clamp(lo, hi);
            let max_v = if max_in.is_finite() && max_in > 0.0 {
                max_in.min(hi)
            } else {
                default
            };
            if max_v < min_v { max_v } else { max_v.clamp(min_v, hi) }
        };
        NveIntrinsicSize {
            width: clamp_axis(constraints.min_w, constraints.max_w, 320.0, 1280.0, 960.0),
            height: clamp_axis(constraints.min_h, constraints.max_h, 240.0, 840.0, 640.0),
        }
    }

    fn hit_test(&mut self, _x: f32, _y: f32, _pointer_phase: u8) -> NveGestureDisposition {
        NveGestureDisposition::Claim
    }

    fn set_props(&mut self, props: NvePropsRef<'_>) -> bool {
        let opt_i64 = |k: &str| props.get(k).and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)));
        let upd = PropUpdates {
            studio_open: props.get("studioOpen").and_then(|v| v.as_bool()),
            accent: props.get("accent").and_then(|v| v.as_str()),
            layout_engine: props.get("layoutEngine").and_then(|v| v.as_str()),
            view: props.get("view").and_then(|v| v.as_str()),
            route: props.get("route").and_then(|v| v.as_str()),
            viewport_width: props.get("viewportWidth").and_then(|v| v.as_number()),
            viewport_height: props.get("viewportHeight").and_then(|v| v.as_number()),
            stream_scroll_y: opt_i64("streamScrollY").filter(|&n| n >= 0).map(|n| n as u64),
            sync_transport: props.get("syncTransport").and_then(|v| v.as_str()),
            sync_peers: opt_i64("syncPeers").and_then(|n| u16::try_from(n).ok()),
            sync_kbps: props.get("syncKbps").and_then(|v| v.as_number()),
            sync_compression: props.get("syncCompression").and_then(|v| v.as_number()),
            sync_rtt_ms: props.get("syncRttMs").and_then(|v| v.as_number()),
        };
        let changed = self.update_state(|state| apply_prop_updates(state, upd));
        if changed {
            self.sync_native_menu_state();
            self.persist_if_dirty();
        }
        changed
    }

    fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        let current_engine = self
            .store
            .lock()
            .map(|g| g.current.studio.layout_engine)
            .unwrap_or(self.last_reported_layout_engine);
        self.last_emitted_events.clear();
        if current_engine != self.last_reported_layout_engine {
            self.last_reported_layout_engine = current_engine;
            self.last_emitted_events.push_custom(
                self.surface_id,
                ROOT_NODE_ID,
                TimestampUs::ZERO,
                "layout_engine_changed",
                current_engine.as_str().as_bytes(),
            );
        }
        self.last_emitted_events.as_validated()
    }

    fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> bool {
        self.surface.apply_hot_patch(patch)
    }

    fn snapshot_state(&mut self) -> &[u8] {
        self.last_state_buf = self.store.lock().map(|g| g.to_bytes()).unwrap_or_default();
        &self.last_state_buf
    }

    fn restore_state(&mut self, state: &[u8]) {
        let _ = self.try_restore_state(state);
    }

    fn bind_host(&mut self, callbacks: Option<NveHostCallbacks>) {
        let _ = self.bind_host_sync(callbacks);
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        if !batch.is_empty() {
            let (insets_changed, has_other) = self.surface.dispatch_window_inset_events(batch);
            if !has_other {
                return insets_changed;
            }
            let Ok(report) = self.host_services.ingest_host_batch(batch) else {
                return insets_changed;
            };
            let env_applied = self.apply_env_report(report);
            return insets_changed || env_applied;
        }
        let report = self.host_services.drain_system_env_events();
        self.apply_env_report(report)
    }

    fn bind_direct_host(&mut self, env: Option<NveDirectHostEnv>) {
        let _ = self.bind_direct_host_sync(env);
    }

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        let before = self.state_stamp();
        let completed = self
            .surface
            .dispatch_direct_completion(local_req_id, status, payload);
        let mutated = self.state_stamp() != before;
        if mutated {
            self.sync_native_menu_state();
            self.persist_if_dirty();
        }
        completed || mutated
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        let before = self.state_stamp();
        let surface_handled =
            self.surface
                .dispatch_direct_event(service_id, event_id, flags, payload);
        let mut scale_changed = false;
        if !self.mounted {
            let outcome = {
                let mut guard = self.store.lock().unwrap_or_else(|e| e.into_inner());
                direct_host::apply_direct_event_to_state(
                    &mut guard,
                    Some(self.surface.direct_host()),
                    Some(self.host_services.slots()),
                    service_id,
                    event_id,
                    payload,
                )
            };
            if let Some(theme) = outcome.updated_theme {
                scale_changed = self.surface.set_text_scale(theme.font_scale());
            }
        }
        let mutated = self.state_stamp() != before || scale_changed;
        if mutated {
            self.sync_native_menu_state();
            self.persist_if_dirty();
        }
        if direct_host::is_studio_builtin_direct_event(service_id, event_id) {
            mutated
        } else {
            surface_handled || mutated
        }
    }
}
