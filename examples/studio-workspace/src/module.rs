//! Safe `NveApp` module wrapper for Aether Workspace + NVE Studio.

use std::path::Path;
use std::sync::{Arc, Mutex};

use nve_abi::{
    EventBatchBuf, FrameId, HostServiceId, InteractionEvent, LayoutEvent, NveDirectHostEnv,
    NveGestureDisposition, NveHostCallbacks, NveIntrinsicSize, NvePropsRef, NveSizeConstraints,
    ScrollEvent, SurfaceId, TextInputEvent, TimestampUs, ValidatedEvents, ROOT_NODE_ID,
};
use nve_desktop_menu::{DesktopMenuCapabilities, DesktopMenuEvent};
use nve_dioxus::DioxusSurface;
use nve_engine::{HotPatchMsg, NveApp};
use nve_system_env::SystemEnvEvent;

use crate::menu::{
    apply_studio_menu_action, build_studio_menu, studio_panel_checked_patch,
    studio_view_radio_patches,
};

use crate::persist::{
    PersistConfig, PersistError, PersistOutcome, STUDIO_PERSIST_ENV_VAR, WorkspaceStore,
};
use crate::props::{PropUpdates, apply_prop_updates};
use crate::sdk::{HostEventSyncReport, StudioHostServices};
use crate::state::{ActiveView, ChannelKind, LayoutEngineMode, WorkspaceState};
use crate::ui_palette::dispatch_keydown;
use crate::{create_surface, ui};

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
                if let Some(var) = env_var {
                    eprintln!(
                        "[nve-studio-workspace] Warning: failed to open persistence store ({var}): {msg}"
                    );
                } else {
                    eprintln!(
                        "[nve-studio-workspace] Warning: failed to open persistence store: {msg}"
                    );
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
        Self {
            surface_id,
            last_reported_layout_engine: initial.current.studio.layout_engine,
            last_persisted_frame_count: initial.frame_count,
            store: Arc::new(Mutex::new(initial)),
            host_services,
            surface: create_surface(surface_id),
            mounted: false,
            last_state_buf: Vec::new(),
            last_emitted_events: EventBatchBuf::new(),
            persist_store,
            persist_open_error,
            last_synced_menu_state: None,
        }
    }

    /// Returns the dual-mode host service handle (`FfiHostServices` + `MemoryHostServices`).
    pub fn host_services(&self) -> &Arc<StudioHostServices> {
        &self.host_services
    }

    pub fn persist_store(&self) -> Option<&WorkspaceStore> {
        self.persist_store.as_ref()
    }

    /// Returns the diagnostic error string if opening `STUDIO_PERSIST_ENV_VAR` failed (e.g. newer
    /// on-disk schema or I/O error), so failures are never silently swallowed.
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

    /// Mutates the authoritative state. Once the surface is mounted this goes through its
    /// [`ui::store::StudioStore`], which republishes only the changed domains, so host events,
    /// props, and theme changes re-render just their subscribers and never rebuild the surface.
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

    /// Polls ready Dioxus async tasks (such as `<RoomProvider>`'s `DioxusSyncBridge` wake loop)
    /// against `waker`, returning `true` when dirty state requires a frame commit.
    pub fn poll_work(&mut self, waker: &core::task::Waker) -> bool {
        self.surface.poll_work(waker)
    }

    /// Reconciles and commits the workspace directly into `backend` via [`nve_engine::StoreBackend`]
    /// with zero wire encode/decode overhead.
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
        if !self.mounted {
            ui::set_pending_store(Arc::clone(&self.store));
            ui::set_pending_host_services(Arc::clone(&self.host_services));
            self.mounted = true;
            let res = self.surface.commit_to_timed(frame_id, backend);
            ui::clear_pending_store();
            ui::clear_pending_host_services();
            res
        } else {
            self.surface.commit_to_timed(frame_id, backend)
        }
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
        changed || report.non_cancelled_responses > 0
    }

    /// Binds or unbinds lean `NVE_IFACE_HOST = 5` callbacks (`SERVICE_WINDOW` / `SERVICE_CHANNEL`).
    pub fn bind_host_sync(&mut self, callbacks: Option<NveHostCallbacks>) -> bool {
        self.host_services.bind_host(callbacks);
        false
    }

    /// Returns the detected native desktop-menu capabilities for the active host.
    pub fn desktop_menu_capabilities(&self) -> DesktopMenuCapabilities {
        self.host_services.desktop_menu_capabilities()
    }

    /// Binds or unbinds `NVE_IFACE_DIRECT_HOST = 6` (`NveDirectHostEnv`) and returns `true` only
    /// when syncing the live host environment actually mutated Studio's state.
    pub fn bind_direct_host_sync(&mut self, env: Option<NveDirectHostEnv>) -> bool {
        let is_some = env.is_some();
        self.surface.bind_direct_host(env);
        let host_services = Arc::clone(&self.host_services);
        self.surface.in_root_scope(|| {
            host_services.bind_direct_host(env);
        });
        if !is_some {
            return false;
        }
        let services = Arc::clone(&self.host_services);
        let (env_changed, active_view, panel_open) = self.update_state(|state| {
            let changed = state.sync_system_env(&services);
            (changed, state.current.active_view, state.current.studio.panel_open)
        });
        let caps = self.host_services.desktop_menu_capabilities();
        let items = build_studio_menu(active_view, panel_open, caps.has_app_menu_bar);
        if self
            .host_services
            .install_desktop_menu(u64::from(self.surface_id.raw()), items)
        {
            self.last_synced_menu_state = Some((active_view, panel_open));
        }
        env_changed
    }

    /// Two-way incremental sync: pushes O(1) checkbox & radio patches whenever Studio's active
    /// view or inspector panel changes (from UI clicks, keyboard shortcuts, props, or menu actions).
    fn sync_native_menu_state(&mut self) {
        let caps = self.host_services.desktop_menu_capabilities();
        if !(caps.has_app_menu_bar || caps.has_window_menu_bar) {
            return;
        }
        let (active_view, panel_open) = {
            let guard = self.store.lock().unwrap_or_else(|e| e.into_inner());
            (guard.current.active_view, guard.current.studio.panel_open)
        };
        let prev = self.last_synced_menu_state;
        if prev == Some((active_view, panel_open)) {
            return;
        }
        if prev.is_none_or(|(_, p)| p != panel_open) {
            let _ = self
                .host_services
                .update_desktop_menu_item(studio_panel_checked_patch(panel_open));
        }
        if prev.is_none_or(|(v, _)| v != active_view) {
            for patch in studio_view_radio_patches(active_view) {
                let _ = self.host_services.update_desktop_menu_item(patch);
            }
        }
        self.last_synced_menu_state = Some((active_view, panel_open));
    }

    /// Restores workspace state from binary [`WorkspaceState`] snapshot bytes; returns `false` if corrupt or
    /// version-mismatched. The whole state is replaced, so the surface remounts from it.
    pub fn try_restore_state(&mut self, state: &[u8]) -> bool {
        let Some(restored) = WorkspaceState::from_bytes(state) else {
            return false;
        };
        *self.store.lock().unwrap_or_else(|e| e.into_inner()) = restored;
        let next = create_surface(self.surface_id);
        next.inherit_host_state_from(&self.surface);
        self.surface = next;
        self.mounted = false;
        true
    }
}

impl NveApp for StudioWorkspaceModule {
    /// The native entry point: seeded from the OS appearance and locale until a host binds.
    fn create(surface_id: SurfaceId) -> Self {
        Self::with_services(surface_id, Arc::new(StudioHostServices::native()))
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        if !self.mounted {
            ui::set_pending_store(Arc::clone(&self.store));
            ui::set_pending_host_services(Arc::clone(&self.host_services));
            self.mounted = true;
            let slice = self.surface.render_nve2_slice(frame_id);
            ui::clear_pending_store();
            ui::clear_pending_host_services();
            slice
        } else {
            self.surface.render_nve2_slice(frame_id)
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut handled_host_event = false;
        for ev in events.iter() {
            handled_host_event |= if ev.layout_event() == Some(LayoutEvent::Layout)
                && ev.node() == ROOT_NODE_ID
                && ev.width() > 0.0
            {
                self.update_state(|state| {
                    let prev_stream_h = state.current.stream.viewport_height;
                    let mask = state.update_viewport_with_mask(ev.width(), ev.height());
                    mask.any_breakpoint_changed()
                        || (state.current.active_view == ActiveView::Stream100k
                            && state.current.stream.viewport_height != prev_stream_h)
                })
            } else if ev.scroll_event() == Some(ScrollEvent::Scroll) {
                self.update_state(|state| {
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
                })
            } else if ev.interaction() == Some(InteractionEvent::KeyDown) && !ev.key().is_empty() {
                self.update_state(|state| {
                    dispatch_keydown(state, ev.key(), ev.has_primary_modifier())
                })
            } else if ev.text_input() == Some(TextInputEvent::Submit) {
                self.update_state(submit_active_composer)
            } else {
                false
            };
        }
        let handled_ui = self.surface.dispatch_events(events);
        if handled_host_event || handled_ui {
            self.sync_native_menu_state();
            self.persist_if_dirty();
        }
        handled_host_event || handled_ui
    }

    fn measure(&mut self, constraints: NveSizeConstraints) -> NveIntrinsicSize {
        let min_w = constraints.min_w.clamp(320.0, 1280.0);
        let max_w = if constraints.max_w.is_finite() && constraints.max_w > 0.0 {
            constraints.max_w.min(1280.0)
        } else {
            960.0
        };
        let w = if max_w < min_w {
            max_w
        } else {
            max_w.clamp(min_w, 1280.0)
        };

        let min_h = constraints.min_h.clamp(240.0, 840.0);
        let max_h = if constraints.max_h.is_finite() && constraints.max_h > 0.0 {
            constraints.max_h.min(840.0)
        } else {
            640.0
        };
        let h = if max_h < min_h {
            max_h
        } else {
            max_h.clamp(min_h, 840.0)
        };

        NveIntrinsicSize {
            width: w,
            height: h,
        }
    }

    fn hit_test(&mut self, _x: f32, _y: f32, _pointer_phase: u8) -> NveGestureDisposition {
        NveGestureDisposition::Claim
    }

    fn set_props(&mut self, props: NvePropsRef<'_>) -> bool {
        let upd = PropUpdates {
            studio_open: props.get("studioOpen").and_then(|v| v.as_bool()),
            accent: props.get("accent").and_then(|v| v.as_str()),
            layout_engine: props.get("layoutEngine").and_then(|v| v.as_str()),
            view: props.get("view").and_then(|v| v.as_str()),
            route: props.get("route").and_then(|v| v.as_str()),
            viewport_width: props.get("viewportWidth").and_then(|v| v.as_number()),
            viewport_height: props.get("viewportHeight").and_then(|v| v.as_number()),
            stream_scroll_y: props
                .get("streamScrollY")
                .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
                .filter(|&n| n >= 0)
                .map(|n| n as u64),
            sync_transport: props.get("syncTransport").and_then(|v| v.as_str()),
            sync_peers: props
                .get("syncPeers")
                .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
                .and_then(|n| u16::try_from(n).ok()),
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
            return insets_changed || self.apply_env_report(report);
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
        if self
            .surface
            .dispatch_direct_completion(local_req_id, status, payload)
        {
            return true;
        }
        let host_services = Arc::clone(&self.host_services);
        self.surface.in_root_scope(|| {
            host_services.dispatch_direct_completion(local_req_id, status, payload)
        })
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        let surface_handled =
            self.surface
                .dispatch_direct_event(service_id, event_id, flags, payload);
        let report = self
            .host_services
            .dispatch_direct_event(service_id, event_id, flags, payload);
        if let Some(DesktopMenuEvent::MenuAction { item_id, .. }) = report.desktop_menu_event {
            let mutated = self.update_state(|state| apply_studio_menu_action(state, item_id));
            if mutated {
                self.sync_native_menu_state();
                self.persist_if_dirty();
            }
            return surface_handled || mutated;
        }
        surface_handled || self.apply_env_report(report)
    }
}

/// Host `Submit` (Return key): runs the open palette's selection, else submits the active view's
/// composer. Returns `true` when something was submitted.
fn submit_active_composer(state: &mut WorkspaceState) -> bool {
    if state.palette.open {
        return state.execute_palette_selected();
    }
    match state.current.active_view {
        ActiveView::Board => state.submit_new_task_draft(),
        ActiveView::ChannelEngineering => state.submit_channel_draft(ChannelKind::Engineering),
        ActiveView::ChannelDesign => state.submit_channel_draft(ChannelKind::Design),
        ActiveView::Docs if state.current.doc_editing_block_id.is_some() => {
            state.commit_doc_block_edit()
        }
        ActiveView::Docs => state.submit_new_doc_block_draft(),
        _ => false,
    }
}
