//! Production Rust [`AppSceneBackend`] coordinator ([`HostAppScene`]) combining single-source
//! [`nativeview_interop::WindowManager`], zero-alloc [`nativeview_interop::compute_flyout_rect`] /
//! [`nativeview_interop::ToggleDebounce`], and canonical OS [`NativeAppScenePlatform`] primitives.
//!
//! Shared by `hosts/skia-shell` and headless integration tests so hosts stay thin and within
//! `[INV:host-prod-loc-ratchet]`.

mod backend;
mod flyout;
mod types;

pub use types::{
    AppSceneCommand, AppSceneCommandSink, DisplayId, OsCloseAction, ResolvedStatusAnchor,
    StatusItemAnchorResolver,
};

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use nativeview_abi::{NvDirectEventSink, SurfaceId, SurfaceToken};
use nativeview_host_services::ServiceError;
use nativeview_interop::{
    SceneState as InteropSceneState, SurfacePresentation, ToggleDebounce, WindowError,
    WindowLifecycleState, WindowManager,
};

use crate::convert::{
    map_wm_error, presence_from_interop, presence_to_interop, rect_to_interop,
};
use crate::spec::{
    emit_app_scene_presence_changed, emit_app_scene_surface_bounds_changed,
    emit_app_scene_surface_lifecycle, emit_app_scene_surface_state_changed, AppPresence,
    SceneState, ScreenRect, SurfaceBoundsUpdate, SurfaceLifecycleKind, SurfaceOpenSpec,
    SurfaceRole,
};
use crate::native::NativeAppScenePlatform;
use crate::policy::TRAY_TOGGLE_DEBOUNCE_MS;

#[derive(Debug, Clone)]
pub(super) struct ManagedSurface {
    pub(super) key: String,
    pub(super) singleton: bool,
    pub(super) hibernate_on_dismiss: bool,
    pub(super) role: SurfaceRole,
    pub(super) spec: SurfaceOpenSpec,
    pub(super) last_anchor_rect: Option<ScreenRect>,
    pub(super) scale_factor: f32,
}

pub(super) struct CoordinatorState {
    pub(super) wm: WindowManager,
    pub(super) requested_presence: AppPresence,
    pub(super) presence_set_by_app: bool,
    next_surface_raw: u32,
    pub(super) surfaces: HashMap<SurfaceId, ManagedSurface>,
    pub(super) singletons: HashMap<String, SurfaceId>,
    pub(super) debounce: ToggleDebounce,
    queued_commands: VecDeque<AppSceneCommand>,
    pub(super) quit_requested: bool,
    started_at: Instant,
    synthetic_now_ns: Option<u64>,
}

impl CoordinatorState {
    fn new() -> Self {
        Self {
            wm: WindowManager::new(),
            requested_presence: AppPresence::Standard,
            presence_set_by_app: false,
            next_surface_raw: 2,
            surfaces: HashMap::new(),
            singletons: HashMap::new(),
            debounce: ToggleDebounce::new(TRAY_TOGGLE_DEBOUNCE_MS),
            queued_commands: VecDeque::new(),
            quit_requested: false,
            started_at: Instant::now(),
            synthetic_now_ns: None,
        }
    }

    #[inline]
    pub(super) fn drain_wm_events(&mut self) {
        let _ = self.wm.drain_events();
    }

    pub(super) fn now_ns(&self) -> u64 {
        self.synthetic_now_ns
            .unwrap_or_else(|| self.started_at.elapsed().as_nanos().min(u64::MAX as u128) as u64)
    }

    fn alloc_surface_id(&mut self) -> Result<SurfaceId, ServiceError> {
        loop {
            let raw = self.next_surface_raw;
            self.next_surface_raw = self
                .next_surface_raw
                .checked_add(1)
                .ok_or_else(|| ServiceError::InternalError("surface_id space exhausted".into()))?;
            if let Some(sid) = SurfaceId::from_raw(raw)
                && !self.wm.contains(sid)
            {
                return Ok(sid);
            }
        }
    }

    fn record_closed(&mut self, closed: &[SurfaceId]) -> bool {
        for &cid in closed {
            if let Some(removed) = self.surfaces.remove(&cid)
                && removed.singleton
            {
                self.singletons.remove(&removed.key);
            }
        }
        !closed.is_empty() && self.surfaces.is_empty()
    }

    pub(super) fn has_promoting_window(&self) -> bool {
        self.wm.effective_presence() == nativeview_interop::AppPresence::Standard
    }
}

/// Production [`AppSceneBackend`] shared by `hosts/skia-shell` and tests.
pub struct HostAppScene {
    pub(super) platform: Arc<NativeAppScenePlatform>,
    sink: Mutex<NvDirectEventSink>,
    anchor_resolver: Mutex<Option<StatusItemAnchorResolver>>,
    command_sink: Mutex<Option<AppSceneCommandSink>>,
    state: Mutex<CoordinatorState>,
}

impl std::fmt::Debug for HostAppScene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostAppScene").finish()
    }
}

impl HostAppScene {
    pub fn new(sink: NvDirectEventSink) -> Arc<Self> {
        Self::with_platform(Arc::new(NativeAppScenePlatform::new(sink)), sink)
    }

    pub fn with_platform(
        platform: Arc<NativeAppScenePlatform>,
        sink: NvDirectEventSink,
    ) -> Arc<Self> {
        Arc::new(Self {
            platform,
            sink: Mutex::new(sink),
            anchor_resolver: Mutex::new(None),
            command_sink: Mutex::new(None),
            state: Mutex::new(CoordinatorState::new()),
        })
    }

    #[inline]
    pub fn platform(&self) -> &Arc<NativeAppScenePlatform> {
        &self.platform
    }

    pub fn set_event_sink(&self, sink: NvDirectEventSink) {
        *self.sink.lock().unwrap_or_else(PoisonError::into_inner) = sink;
        self.platform.set_event_sink(sink);
    }

    pub fn set_anchor_resolver(&self, resolver: Option<StatusItemAnchorResolver>) {
        *self
            .anchor_resolver
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = resolver;
    }

    pub(super) fn resolve_status_anchor(&self, tray_id: u32) -> Option<ResolvedStatusAnchor> {
        let resolver = self
            .anchor_resolver
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        resolver.and_then(|f| f(tray_id))
    }

    pub fn set_command_sink(&self, sink: AppSceneCommandSink) {
        let pending: Vec<AppSceneCommand> = {
            let mut sink_g = self
                .command_sink
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *sink_g = Some(Arc::clone(&sink));
            self.lock().queued_commands.drain(..).collect()
        };
        for cmd in pending {
            sink(cmd);
        }
    }

    pub fn drain_queued_commands(&self) -> Vec<AppSceneCommand> {
        self.lock().queued_commands.drain(..).collect()
    }

    /// Registers a host-created root/controller surface (`Headless` or `PrimaryWindow`) without
    /// queueing an `OpenSurface` command. Preserves app-selected presence if `set_app_presence`
    /// already ran prior to boot registration.
    pub fn register_initial_surface(
        &self,
        surface_id: SurfaceId,
        key: impl Into<String>,
        presentation: SurfacePresentation,
        presence: AppPresence,
    ) -> Result<(), ServiceError> {
        let key_str = key.into();
        let is_headless = matches!(presentation, SurfacePresentation::Headless);
        let (requested, has_promo) = {
            let mut st = self.lock();
            if !st.presence_set_by_app {
                st.requested_presence = presence;
                st.wm.set_presence(presence_to_interop(presence));
            }
            st.wm
                .open_window(surface_id, presentation.clone())
                .map_err(map_wm_error)?;
            st.drain_wm_events();
            let (role, bounds) = match &presentation {
                SurfacePresentation::PrimaryWindow(d) => (
                    SurfaceRole::Primary,
                    ScreenRect::new(d.bounds.x, d.bounds.y, d.bounds.width, d.bounds.height),
                ),
                _ => (SurfaceRole::Primary, ScreenRect::new(0.0, 0.0, 1.0, 1.0)),
            };
            let spec = SurfaceOpenSpec::primary(key_str.clone(), "", bounds.width, bounds.height);
            st.surfaces.insert(
                surface_id,
                ManagedSurface {
                    key: key_str.clone(),
                    singleton: !is_headless,
                    hibernate_on_dismiss: false,
                    role,
                    spec,
                    last_anchor_rect: None,
                    scale_factor: 1.0,
                },
            );
            if !is_headless {
                st.singletons.insert(key_str, surface_id);
            }
            (st.requested_presence, st.has_promoting_window())
        };
        let _ = self.platform.set_app_presence(requested, has_promo);
        self.emit_presence(requested);
        Ok(())
    }

    pub fn should_exit_on_last_window_closed(&self) -> bool {
        self.lock().wm.should_exit_on_last_window_closed()
    }

    pub fn effective_presence(&self) -> AppPresence {
        presence_from_interop(self.lock().wm.effective_presence())
    }

    pub fn requested_presence(&self) -> AppPresence {
        self.lock().requested_presence
    }

    pub fn quit_requested(&self) -> bool {
        self.lock().quit_requested
    }

    pub fn active_modal_blocker(&self, surface_id: SurfaceId) -> Option<SurfaceId> {
        self.lock().wm.active_modal_blocker(surface_id)
    }

    pub fn window_bounds(&self, surface_id: SurfaceId) -> Option<ScreenRect> {
        self.lock().wm.get(surface_id).map(|w| {
            let b = w.descriptor.bounds;
            ScreenRect::new(b.x, b.y, b.width, b.height)
        })
    }

    pub fn is_surface_open(&self, surface_id: SurfaceId) -> bool {
        self.lock().wm.contains(surface_id)
    }

    pub fn is_close_pending(&self, surface_id: SurfaceId) -> bool {
        self.lock()
            .wm
            .get(surface_id)
            .is_some_and(|w| w.lifecycle == WindowLifecycleState::ClosePending)
    }

    pub fn open_surface_count(&self) -> usize {
        self.lock().wm.open_window_count()
    }

    pub fn wm_pending_events_len(&self) -> usize {
        self.lock().wm.pending_event_count()
    }

    pub fn surface_spec(&self, surface_id: SurfaceId) -> Option<SurfaceOpenSpec> {
        self.lock().surfaces.get(&surface_id).map(|e| e.spec.clone())
    }

    /// Overrides the monotonic clock (nanoseconds) for deterministic debounce tests.
    pub fn set_synthetic_clock_ns(&self, now_ns: Option<u64>) {
        self.lock().synthetic_now_ns = now_ns;
    }

    /// Handles an OS close button click on `surface_id` (modal check, hibernate-on-dismiss, or
    /// `request_close` + `CloseRequested` event emission).
    pub fn request_os_close(&self, surface_id: SurfaceId) -> OsCloseAction {
        let mut emit_hibernated = false;
        let mut emit_close_req = false;
        let mut promo: Option<(AppPresence, bool)> = None;
        let action = {
            let mut st = self.lock();
            if let Some(modal) = st.wm.active_modal_blocker(surface_id) {
                return OsCloseAction::BlockedByModal(modal);
            }
            let Some(entry) = st.surfaces.get(&surface_id).cloned() else {
                return OsCloseAction::Ignore;
            };
            if entry.hibernate_on_dismiss {
                let already = st
                    .wm
                    .get(surface_id)
                    .is_some_and(|w| w.scene_state == InteropSceneState::Hibernated);
                if !already {
                    let _ = st
                        .wm
                        .set_scene_state(surface_id, InteropSceneState::Hibernated);
                    st.drain_wm_events();
                    emit_hibernated = true;
                    promo = Some((st.requested_presence, st.has_promoting_window()));
                }
                OsCloseAction::Hibernate
            } else {
                match st.wm.request_close(surface_id) {
                    Ok(true) => {
                        st.drain_wm_events();
                        emit_close_req = true;
                        OsCloseAction::CloseRequested
                    }
                    Ok(false) | Err(_) => {
                        st.drain_wm_events();
                        OsCloseAction::Ignore
                    }
                }
            }
        };
        if emit_hibernated {
            if let Some((req, has_promo)) = promo {
                let _ = self.platform.set_app_presence(req, has_promo);
            }
            self.emit_state(surface_id, SceneState::Hibernated);
            self.emit_lifecycle(surface_id, SurfaceLifecycleKind::Hibernated);
        } else if emit_close_req {
            self.emit_lifecycle(surface_id, SurfaceLifecycleKind::CloseRequested);
        }
        action
    }

    /// Handles a transient flyout dismissal (outside click, blur, or unconsumed Escape):
    /// arms `ToggleDebounce` only when `!by_escape` and `click_point` is `None` (blur) or inside
    /// the flyout's anchor rect, transitions to `Hibernated` (or closes), updates `Adaptive`
    /// presence, and returns the resulting command to execute on the OS window.
    pub fn handle_transient_dismiss(
        &self,
        surface_id: SurfaceId,
        by_escape: bool,
        click_point: Option<(f32, f32)>,
    ) -> Option<AppSceneCommand> {
        let (cmd, dismiss_kind, hibernated, closed_ids, promo_update, clear_progress) = {
            let mut st = self.lock();
            let entry = st.surfaces.get(&surface_id)?.clone();
            if entry.role != SurfaceRole::AnchoredFlyout {
                return None;
            }
            let now_ns = st.now_ns();
            if !by_escape {
                let anchor_opt = entry.last_anchor_rect.or(entry.spec.anchor_rect);
                let should_debounce = match click_point {
                    None => true,
                    Some((cx, cy)) => {
                        anchor_opt.is_some_and(|a| flyout::rect_contains_point(a, cx, cy))
                    }
                };
                if should_debounce {
                    st.debounce
                        .record_dismissal(now_ns, anchor_opt.map(rect_to_interop));
                }
            }
            let dismiss_kind = if by_escape {
                SurfaceLifecycleKind::DismissedEscape
            } else {
                SurfaceLifecycleKind::DismissedOutside
            };
            if entry.hibernate_on_dismiss {
                let already = st
                    .wm
                    .get(surface_id)
                    .is_some_and(|w| w.scene_state == InteropSceneState::Hibernated);
                if already {
                    return None;
                }
                let _ = st
                    .wm
                    .set_scene_state(surface_id, InteropSceneState::Hibernated);
                st.drain_wm_events();
                let promo = (st.requested_presence, st.has_promoting_window());
                (
                    AppSceneCommand::HibernateSurface { surface_id },
                    dismiss_kind,
                    true,
                    Vec::new(),
                    promo,
                    false,
                )
            } else {
                let closed = st.wm.close_window(surface_id).unwrap_or_default();
                st.drain_wm_events();
                let clear_progress = st.record_closed(&closed);
                let promo = (st.requested_presence, st.has_promoting_window());
                (
                    AppSceneCommand::CloseSurface {
                        surface_id,
                        closed_ids: closed.clone(),
                    },
                    dismiss_kind,
                    false,
                    closed,
                    promo,
                    clear_progress,
                )
            }
        };
        if clear_progress { self.platform.set_app_progress(crate::AppProgress::Clear); }
        self.emit_lifecycle(surface_id, dismiss_kind);
        if hibernated {
            self.emit_state(surface_id, SceneState::Hibernated);
            self.emit_lifecycle(surface_id, SurfaceLifecycleKind::Hibernated);
        } else {
            for cid in closed_ids {
                self.emit_lifecycle(cid, SurfaceLifecycleKind::Closed);
            }
        }
        let _ = self.platform.set_app_presence(promo_update.0, promo_update.1);
        Some(cmd)
    }

    /// Notifies the coordinator that an OS window was closed externally.
    pub fn on_os_surface_closed(&self, surface_id: SurfaceId) -> Vec<SurfaceId> {
        let (closed, promo, clear_progress) = {
            let mut st = self.lock();
            let closed = st.wm.close_window(surface_id).unwrap_or_default();
            st.drain_wm_events();
            let clear_progress = st.record_closed(&closed);
            (closed, (st.requested_presence, st.has_promoting_window()), clear_progress)
        };
        if clear_progress { self.platform.set_app_progress(crate::AppProgress::Clear); }
        for &cid in &closed {
            self.emit_lifecycle(cid, SurfaceLifecycleKind::Closed);
        }
        let _ = self.platform.set_app_presence(promo.0, promo.1);
        closed
    }

    /// Notifies the coordinator that an OS window gained or lost focus.
    /// Returns `Err(modal_child)` if focus is blocked by an active modal child.
    pub fn on_os_surface_focused(
        &self,
        surface_id: SurfaceId,
        focused: bool,
    ) -> Result<(), SurfaceId> {
        {
            let mut st = self.lock();
            if !st.surfaces.contains_key(&surface_id) {
                return Ok(());
            }
            if focused {
                match st.wm.focus_window(surface_id) {
                    Ok(()) => st.drain_wm_events(),
                    Err(WindowError::BlockedByModalChild { modal_child, .. }) => {
                        st.drain_wm_events();
                        return Err(modal_child);
                    }
                    Err(_) => {
                        st.drain_wm_events();
                        return Ok(());
                    }
                }
            }
        }
        self.emit_lifecycle(
            surface_id,
            if focused {
                SurfaceLifecycleKind::Focused
            } else {
                SurfaceLifecycleKind::Blurred
            },
        );
        Ok(())
    }

    pub fn on_os_surface_bounds_changed(
        &self,
        surface_id: SurfaceId,
        bounds: ScreenRect,
        scale_factor: f32,
    ) {
        let safe_scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        let updated = {
            let mut st = self.lock();
            if st
                .wm
                .set_bounds_with_scale(surface_id, rect_to_interop(bounds), safe_scale)
                .is_err()
            {
                st.drain_wm_events();
                return;
            }
            st.drain_wm_events();
            if let Some(entry) = st.surfaces.get_mut(&surface_id) {
                entry.scale_factor = safe_scale;
            }
            true
        };
        if updated {
            self.emit_bounds(SurfaceBoundsUpdate {
                surface_id: surface_id.raw(),
                x: bounds.x,
                y: bounds.y,
                width: bounds.width,
                height: bounds.height,
                scale_factor: safe_scale,
            });
        }
    }

    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, CoordinatorState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn current_sink(&self) -> NvDirectEventSink {
        *self.sink.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn emit_lifecycle(&self, sid: SurfaceId, kind: SurfaceLifecycleKind) {
        let sink = self.current_sink();
        if sink.emit_fn.is_some() {
            let _ = emit_app_scene_surface_lifecycle(sink, SurfaceToken::NULL, sid.raw(), kind);
        }
    }

    pub(super) fn emit_bounds(&self, update: SurfaceBoundsUpdate) {
        let sink = self.current_sink();
        if sink.emit_fn.is_some() {
            let _ = emit_app_scene_surface_bounds_changed(sink, SurfaceToken::NULL, update);
        }
    }

    pub(super) fn emit_state(&self, sid: SurfaceId, state: SceneState) {
        let sink = self.current_sink();
        if sink.emit_fn.is_some() {
            let _ = emit_app_scene_surface_state_changed(sink, SurfaceToken::NULL, sid.raw(), state);
        }
    }

    pub(super) fn emit_presence(&self, presence: AppPresence) {
        let sink = self.current_sink();
        if sink.emit_fn.is_some() {
            let _ = emit_app_scene_presence_changed(sink, SurfaceToken::NULL, presence);
        }
    }

    pub(super) fn dispatch_command(&self, cmd: AppSceneCommand) {
        let sink = self
            .command_sink
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(cb) = sink {
            cb(cmd);
        } else {
            self.lock().queued_commands.push_back(cmd);
        }
    }

}
