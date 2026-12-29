//! The platform-neutral surface state machine of [`crate::WebAppScene`] (`WindowManager`, singletons,
//! toggle debounce, flyout placement) and the calls it makes into the browser realization.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nativeview_abi::{NvDirectEventSink, SurfaceId, SurfaceToken};
use nativeview_app_scene::convert::{
    edge_to_interop, map_wm_error, record_flyout_dismissal_in, spec_to_presentation,
    surface_bounds_in,
};
use nativeview_app_scene::spec::AppSceneBackend as Browser;
use nativeview_app_scene::{
    emit_app_scene_surface_bounds_changed, emit_app_scene_surface_lifecycle,
    emit_app_scene_surface_state_changed, validate_surface_open_spec, FlyoutAnchorKind, MorphFrame,
    SceneState, ScreenRect, Size2f, SurfaceBoundsUpdate, SurfaceLifecycleKind, SurfaceOpenSpec,
    SurfaceRole, TRAY_TOGGLE_DEBOUNCE_MS,
};
use nativeview_host_services::ServiceError;
use nativeview_interop::{
    compute_flyout_rect, BarEdge, SceneState as InteropSceneState, ToggleDebounce, WindowManager,
    WindowRect, DEFAULT_FLYOUT_ANCHOR_GAP_PX, DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
};

use crate::popup::clamp_extension_popup_size;

/// Work area used to place flyouts when the browser reports no display.
const FALLBACK_WORK_AREA: WindowRect = WindowRect::new(0.0, 0.0, 1280.0, 800.0);

#[derive(Debug, Clone)]
pub(crate) struct WebSurfaceEntry {
    pub(crate) key: String,
    pub(crate) singleton: bool,
    pub(crate) hibernate_on_dismiss: bool,
    pub(crate) role: SurfaceRole,
    pub(crate) min_size: Option<Size2f>,
    pub(crate) max_size: Option<Size2f>,
    pub(crate) is_extension_popup_surface: bool,
    pub(crate) last_morph: Option<MorphFrame>,
}

pub(crate) struct WebSceneState {
    pub(crate) wm: WindowManager,
    pub(crate) surfaces: HashMap<SurfaceId, WebSurfaceEntry>,
    pub(crate) singletons: HashMap<String, SurfaceId>,
    pub(crate) badge: Option<String>,
    pub(crate) debounce: ToggleDebounce,
    pub(crate) clock_ns: u64,
    pub(crate) event_sink: Option<NvDirectEventSink>,
}

impl Default for WebSceneState {
    fn default() -> Self {
        Self {
            wm: WindowManager::new(),
            surfaces: HashMap::new(),
            singletons: HashMap::new(),
            badge: None,
            debounce: ToggleDebounce::new(TRAY_TOGGLE_DEBOUNCE_MS),
            clock_ns: 0,
            event_sink: None,
        }
    }
}

impl WebSceneState {
    /// Forgets `sid` (and its singleton key); returns its role if it was tracked.
    pub(crate) fn forget(&mut self, sid: SurfaceId) -> Option<SurfaceRole> {
        let removed = self.surfaces.remove(&sid)?;
        if removed.singleton {
            self.singletons.remove(&removed.key);
        }
        Some(removed.role)
    }

    pub(crate) fn entry(&self, sid: SurfaceId) -> Result<&WebSurfaceEntry, ServiceError> {
        self.surfaces.get(&sid).ok_or_else(|| not_found(sid))
    }

    pub(crate) fn is_hibernated(&self, sid: SurfaceId) -> bool {
        self.wm.get(sid).is_some_and(|w| w.scene_state == InteropSceneState::Hibernated)
    }
}

pub(crate) fn not_found(sid: SurfaceId) -> ServiceError {
    ServiceError::InvalidArg(format!("surface {} not found", sid.raw()))
}

/// The state machine plus the browser realization it drives (`WebAppSceneHost` on `wasm32`).
pub(crate) struct WebSceneInner {
    pub(crate) browser: Arc<dyn Browser>,
    pub(crate) state: Mutex<WebSceneState>,
}

impl WebSceneInner {
    pub(crate) fn lock(&self) -> MutexGuard<'_, WebSceneState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn emit_lifecycle(&self, sink: Option<NvDirectEventSink>, sid: SurfaceId, kind: SurfaceLifecycleKind) {
        if let Some(sink) = sink {
            let _ = emit_app_scene_surface_lifecycle(sink, SurfaceToken::NULL, sid.raw(), kind);
        }
    }

    pub(crate) fn emit_state(&self, sink: Option<NvDirectEventSink>, sid: SurfaceId, state: SceneState) {
        if let Some(sink) = sink {
            let _ = emit_app_scene_surface_state_changed(sink, SurfaceToken::NULL, sid.raw(), state);
        }
    }

    pub(crate) fn emit_bounds(&self, sink: Option<NvDirectEventSink>, sid: SurfaceId, rect: ScreenRect) {
        if let Some(sink) = sink {
            let update = SurfaceBoundsUpdate {
                surface_id: sid.raw(),
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
                scale_factor: 1.0,
            };
            let _ = emit_app_scene_surface_bounds_changed(sink, SurfaceToken::NULL, update);
        }
    }

    /// Work area of the primary display, for flyout placement.
    pub(crate) fn work_area(&self) -> WindowRect {
        self.browser
            .list_displays()
            .ok()
            .and_then(|d| d.into_iter().next())
            .map_or(FALLBACK_WORK_AREA, |d| WindowRect::new(d.work_x, d.work_y, d.work_width, d.work_height))
    }

    /// Closes the browser side of surfaces the state machine already forgot.
    pub(crate) fn close_in_browser(&self, sids: &[SurfaceId]) {
        for sid in sids {
            let _ = self.browser.close_surface(sid.raw(), true);
        }
    }

    /// A browser-side close (popup / PiP window gone, popover light-dismissed) routed back from the
    /// host's `surfaceLifecycle` event: hibernates or closes the surface and emits its events.
    pub(crate) fn handle_native_surface_closed(&self, sid: SurfaceId, dismissed_outside: bool) {
        let (sink, closed) = {
            let mut st = self.lock();
            let Some(entry) = st.surfaces.get(&sid).cloned() else { return };
            let sink = st.event_sink;
            if dismissed_outside && entry.hibernate_on_dismiss {
                if st.is_hibernated(sid) {
                    return;
                }
                let _ = st.wm.set_scene_state(sid, InteropSceneState::Hibernated);
                let _ = st.wm.drain_events();
                let now = st.clock_ns;
                let bounds = surface_bounds_in(&st.wm, sid);
                record_flyout_dismissal_in(&mut st.debounce, now, bounds);
                drop(st);
                self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::DismissedOutside);
                self.emit_state(sink, sid, SceneState::Hibernated);
                self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::Hibernated);
                return;
            }
            let closed = st.wm.close_window(sid).unwrap_or_else(|_| vec![sid]);
            let _ = st.wm.drain_events();
            for &cid in &closed {
                st.forget(cid);
            }
            (sink, closed)
        };
        // Drops the host's record of `sid` and closes the browser windows of its child surfaces.
        self.close_in_browser(&closed);
        if dismissed_outside {
            self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::DismissedOutside);
        }
        for cid in closed {
            self.emit_lifecycle(sink, cid, SurfaceLifecycleKind::Closed);
        }
    }

    /// Wakes a hibernated surface: the browser re-realizes it, then the window manager follows.
    fn wake(&self, sid: SurfaceId, sink: Option<NvDirectEventSink>) -> Result<(), ServiceError> {
        self.browser.set_surface_state(sid.raw(), SceneState::Normal)?;
        {
            let mut st = self.lock();
            st.wm.set_scene_state(sid, InteropSceneState::Normal).map_err(map_wm_error)?;
            st.wm.focus_window(sid).map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
        }
        let _ = self.browser.focus_surface(sid.raw());
        self.emit_state(sink, sid, SceneState::Normal);
        self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::Shown);
        self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::Focused);
        Ok(())
    }

    /// Bounds a new surface opens with: extension popups clamp to 800×600, anchored flyouts are
    /// placed against their anchor inside the display work area.
    fn effective_bounds(&self, spec: &SurfaceOpenSpec, is_ext_popup: bool) -> ScreenRect {
        if is_ext_popup {
            let c = clamp_extension_popup_size(
                spec.initial_bounds.width,
                spec.initial_bounds.height,
                spec.min_size,
                spec.max_size,
            );
            return ScreenRect::new(0.0, 0.0, c.width, c.height);
        }
        let (SurfaceRole::AnchoredFlyout, Some(anchor)) = (spec.role, spec.anchor_rect) else {
            return spec.initial_bounds;
        };
        let placed = compute_flyout_rect(
            WindowRect::new(anchor.x, anchor.y, anchor.width, anchor.height),
            spec.initial_bounds.width,
            spec.initial_bounds.height,
            self.work_area(),
            edge_to_interop(spec.preferred_edge),
            BarEdge::Unknown,
            DEFAULT_FLYOUT_ANCHOR_GAP_PX,
            DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
        );
        ScreenRect::new(placed.x, placed.y, placed.width, placed.height)
    }

    pub(crate) fn open_or_reuse(&self, mut spec: SurfaceOpenSpec) -> Result<SurfaceId, ServiceError> {
        validate_surface_open_spec(&spec)?;

        let reused = {
            let st = self.lock();
            spec.singleton
                .then(|| st.singletons.get(&spec.surface_key).copied())
                .flatten()
                .filter(|&sid| st.wm.contains(sid))
                .map(|sid| (sid, st.is_hibernated(sid), st.event_sink))
        };
        if let Some((sid, was_hibernated, sink)) = reused {
            if was_hibernated {
                self.wake(sid, sink)?;
            } else {
                {
                    let mut st = self.lock();
                    st.wm.focus_window(sid).map_err(map_wm_error)?;
                    let _ = st.wm.drain_events();
                }
                let _ = self.browser.focus_surface(sid.raw());
                self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::Focused);
            }
            return Ok(sid);
        }

        // A status-item flyout the browser accepts is the extension popup document itself.
        let is_ext_popup =
            spec.role == SurfaceRole::AnchoredFlyout && spec.anchor_kind == FlyoutAnchorKind::StatusItem;
        spec.initial_bounds = self.effective_bounds(&spec, is_ext_popup);
        let presentation = spec_to_presentation(&spec)?;
        let entry = WebSurfaceEntry {
            key: spec.surface_key.clone(),
            singleton: spec.singleton,
            hibernate_on_dismiss: spec.hibernate_on_dismiss,
            role: spec.role,
            min_size: spec.min_size,
            max_size: spec.max_size,
            is_extension_popup_surface: is_ext_popup,
            last_morph: None,
        };

        // The browser realizes the surface and names it; the window manager then tracks that id.
        let raw = self.browser.open_surface(spec)?;
        let sid = SurfaceId::from_raw(raw)
            .ok_or_else(|| ServiceError::InternalError("browser host returned surface id 0".to_owned()))?;
        let sink = {
            let mut st = self.lock();
            if st.wm.contains(sid) {
                return Err(ServiceError::InternalError(format!("browser host reused surface id {raw}")));
            }
            if let Err(err) = st.wm.open_window(sid, presentation) {
                drop(st);
                self.close_in_browser(&[sid]);
                return Err(map_wm_error(err));
            }
            let _ = st.wm.drain_events();
            if entry.singleton {
                st.singletons.insert(entry.key.clone(), sid);
            }
            st.surfaces.insert(sid, entry);
            st.event_sink
        };
        self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::Opened);
        Ok(sid)
    }

    pub(crate) fn close_or_hibernate(&self, sid: SurfaceId, force: bool) -> Result<(), ServiceError> {
        let mut st = self.lock();
        let entry = st.entry(sid)?.clone();
        let sink = st.event_sink;
        if !force && entry.hibernate_on_dismiss {
            if st.is_hibernated(sid) {
                return Ok(());
            }
            st.wm.set_scene_state(sid, InteropSceneState::Hibernated).map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
            drop(st);
            let _ = self.browser.set_surface_state(sid.raw(), SceneState::Hibernated);
            self.emit_state(sink, sid, SceneState::Hibernated);
            self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::Hibernated);
        } else if !force {
            let emitted = st.wm.request_close(sid).map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
            drop(st);
            if emitted {
                self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::CloseRequested);
            }
        } else {
            let closed = st.wm.close_window(sid).map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
            for &cid in &closed {
                st.forget(cid);
            }
            drop(st);
            self.close_in_browser(&closed);
            for cid in closed {
                self.emit_lifecycle(sink, cid, SurfaceLifecycleKind::Closed);
            }
        }
        Ok(())
    }
}
