//! Browser (`wasm32`) and SSR/headless leaf for `nve-app-scene`
//! (`NVE_MOD_APP_SCENE_SERVICE_ID = 0x001A`, `SLOT_APP_SCENE = 9`).
//!
//! Honestly probes browser extension (`chrome.action`/`browser.action`/popup), Document PiP
//! (`window.documentPictureInPicture`), and Standard Web/PWA (`window.open`, DOM `[popover]`,
//! `navigator.setAppBadge`, `window.screen` + `visualViewport`) capabilities while remaining
//! panic-free with all-`false` / `Unsupported` behavior on SSR/headless non-`wasm32` targets.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod backend;
pub mod driver;
#[cfg(target_arch = "wasm32")]
mod wasm;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use backend::alloc_surface_id;
use nve_abi::{NveDirectEventSink, OwnedHostOps, SurfaceId, SurfaceToken};
pub use nve_app_scene::{
    box_app_scene_backend_host_ops, AppPresence, AppSceneBackend, AppSceneCapabilities,
    AppSceneEvent, DismissPolicy, DisplayInfo, FlyoutAnchorKind, FlyoutChrome, FlyoutEdge,
    FlyoutReanchorSpec, FlyoutSizing, NveModAppSceneHostOps, SceneState, ScreenRect, Size2f,
    SurfaceBoundsUpdate, SurfaceLifecycleKind, SurfaceMaterial, SurfaceOpenSpec, SurfaceRole,
    TRAY_TOGGLE_DEBOUNCE_MS,
};
use nve_app_scene::convert::{
    edge_to_interop, map_wm_error, rect_to_interop, spec_to_presentation,
};
use nve_app_scene::{
    emit_app_scene_surface_bounds_changed, emit_app_scene_surface_lifecycle,
    emit_app_scene_surface_state_changed, validate_size2f, validate_surface_open_spec,
};
use nve_host_services::ServiceError;
use nve_interop::{
    compute_flyout_rect, BarEdge, SceneState as InteropSceneState, ToggleDebounce, WindowManager,
    WindowRect, DEFAULT_FLYOUT_ANCHOR_GAP_PX, DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
};

pub use driver::{
    clamp_extension_popup_size, display_info_from_web_metrics, parse_navigator_badge_count,
    HeadlessWebSceneDriver, WebEnvironmentCaps, WebSceneDriver, EXTENSION_POPUP_MAX_HEIGHT_PX,
    EXTENSION_POPUP_MAX_WIDTH_PX, WEB_CAP_BACKDROP_FILTER, WEB_CAP_BROWSER, WEB_CAP_DOCUMENT_PIP,
    WEB_CAP_EXTENSION_ACTION, WEB_CAP_EXTENSION_POPUP, WEB_CAP_NAVIGATOR_BADGE,
    WEB_CAP_POPOVER_API,
};

#[derive(Debug, Clone)]
pub(crate) struct WebSurfaceEntry {
    pub(crate) key: String,
    pub(crate) singleton: bool,
    pub(crate) hibernate_on_dismiss: bool,
    pub(crate) role: SurfaceRole,
    pub(crate) min_size: Option<Size2f>,
    pub(crate) max_size: Option<Size2f>,
    pub(crate) is_extension_popup_surface: bool,
}

pub(crate) struct WebSceneState {
    pub(crate) wm: WindowManager,
    pub(crate) next_surface_raw: u32,
    pub(crate) surfaces: HashMap<SurfaceId, WebSurfaceEntry>,
    pub(crate) singletons: HashMap<String, SurfaceId>,
    pub(crate) badge: Option<String>,
    pub(crate) debounce: ToggleDebounce,
    pub(crate) clock_ns: u64,
    pub(crate) event_sink: Option<NveDirectEventSink>,
}

impl Default for WebSceneState {
    fn default() -> Self {
        Self {
            wm: WindowManager::new(),
            next_surface_raw: 1,
            surfaces: HashMap::new(),
            singletons: HashMap::new(),
            badge: None,
            debounce: ToggleDebounce::new(TRAY_TOGGLE_DEBOUNCE_MS),
            clock_ns: 0,
            event_sink: None,
        }
    }
}

/// Web (`wasm32`) / SSR [`AppSceneBackend`] for `hosts/web-shell` Direct-FFI and `ServiceSlots`.
pub struct WebAppScene {
    driver: Arc<dyn WebSceneDriver>,
    state: Mutex<WebSceneState>,
}

impl Default for WebAppScene {
    fn default() -> Self {
        Self::new()
    }
}

impl WebAppScene {
    /// Creates a [`WebAppScene`] backed by the live browser driver on `wasm32` or the honest
    /// all-`false` [`HeadlessWebSceneDriver`] on SSR/native targets.
    #[must_use]
    pub fn new() -> Self {
        #[cfg(target_arch = "wasm32")]
        let driver: Arc<dyn WebSceneDriver> = Arc::new(wasm::BrowserSceneDriver);
        #[cfg(not(target_arch = "wasm32"))]
        let driver: Arc<dyn WebSceneDriver> = Arc::new(HeadlessWebSceneDriver);
        Self::with_driver(driver)
    }

    /// Creates a headless/SSR instance with honest all-`false` capabilities (even on `wasm32`).
    #[must_use]
    pub fn headless() -> Self {
        Self::with_driver(Arc::new(HeadlessWebSceneDriver))
    }

    /// Creates a [`WebAppScene`] backed by an explicit [`WebSceneDriver`] (unit tests & custom shells).
    #[must_use]
    pub fn with_driver(driver: Arc<dyn WebSceneDriver>) -> Self {
        Self {
            driver,
            state: Mutex::new(WebSceneState::default()),
        }
    }

    /// Boxes this [`Arc<WebAppScene>`] into Direct-FFI [`OwnedHostOps<NveModAppSceneHostOps>`].
    #[must_use]
    pub fn into_host_ops(self: Arc<Self>) -> OwnedHostOps<NveModAppSceneHostOps> {
        box_app_scene_backend_host_ops(self)
    }

    /// Attaches or clears the Direct-FFI event sink used to emit lifecycle/bounds/state events.
    pub fn set_event_sink(&self, sink: Option<NveDirectEventSink>) {
        self.lock().event_sink = sink;
    }

    /// Returns the last successfully applied badge label (if any).
    #[must_use]
    pub fn badge(&self) -> Option<String> {
        self.lock().badge.clone()
    }

    /// Returns the current probed [`WebEnvironmentCaps`].
    #[must_use]
    #[inline]
    pub fn environment_caps(&self) -> WebEnvironmentCaps {
        self.driver.environment_caps()
    }

    /// Advances the monotonic clock used by `toggle_surface` debounce checks (tests/hosts).
    pub fn set_clock_ns(&self, now_ns: u64) {
        self.lock().clock_ns = now_ns;
    }

    /// Records a flyout dismissal timestamp for toggle-close debounce suppression.
    pub fn record_flyout_dismissal(&self, anchor_rect: Option<ScreenRect>) {
        let mut st = self.lock();
        let now = st.clock_ns;
        st.debounce
            .record_dismissal(now, anchor_rect.map(rect_to_interop));
    }

    /// Applies an intrinsic layout measurement (`NVE_IFACE_LAYOUT::measure_surface`) to an
    /// extension popup surface, clamping strictly to browser `800×600` and `[min_size, max_size]`.
    pub fn apply_intrinsic_popup_size(
        &self,
        surface_id: SurfaceId,
        measured: Size2f,
    ) -> Result<Size2f, ServiceError> {
        validate_size2f(measured, "measured")?;
        let caps = self.driver.environment_caps();
        if !caps.is_browser || !caps.is_extension_mode() {
            return Err(ServiceError::Unsupported);
        }
        let (min_size, max_size) = {
            let st = self.lock();
            let Some(entry) = st.surfaces.get(&surface_id) else {
                return Err(ServiceError::InvalidArg(format!(
                    "surface {} not found",
                    surface_id.raw()
                )));
            };
            (entry.min_size, entry.max_size)
        };
        let clamped = clamp_extension_popup_size(measured.width, measured.height, min_size, max_size);
        let applied = self
            .driver
            .apply_extension_popup_size(clamped.width, clamped.height)?;
        let sink = {
            let mut st = self.lock();
            let _ = st.wm.set_bounds(
                surface_id,
                WindowRect::new(0.0, 0.0, applied.width, applied.height),
            );
            st.event_sink
        };
        if let Some(sink) = sink {
            let _ = emit_app_scene_surface_bounds_changed(
                sink,
                SurfaceToken::NULL,
                SurfaceBoundsUpdate {
                    surface_id: surface_id.raw(),
                    x: 0.0,
                    y: 0.0,
                    width: applied.width,
                    height: applied.height,
                    scale_factor: 1.0,
                },
            );
        }
        Ok(applied)
    }

    /// Returns the currently tracked logical bounds of `surface_id`, if open.
    #[must_use]
    pub fn surface_bounds(&self, surface_id: SurfaceId) -> Option<ScreenRect> {
        let st = self.lock();
        st.wm.get(surface_id).map(|w| {
            let b = w.descriptor.bounds;
            ScreenRect::new(b.x, b.y, b.width, b.height)
        })
    }

    #[must_use]
    pub fn open_surface_count(&self) -> usize {
        self.lock().wm.open_window_count()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, WebSceneState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn emit_lifecycle(&self, sink: Option<NveDirectEventSink>, sid: SurfaceId, kind: SurfaceLifecycleKind) {
        if let Some(sink) = sink {
            let _ = emit_app_scene_surface_lifecycle(sink, SurfaceToken::NULL, sid.raw(), kind);
        }
    }

    fn emit_state(&self, sink: Option<NveDirectEventSink>, sid: SurfaceId, state: SceneState) {
        if let Some(sink) = sink {
            let _ = emit_app_scene_surface_state_changed(sink, SurfaceToken::NULL, sid.raw(), state);
        }
    }

    fn emit_bounds(&self, sink: Option<NveDirectEventSink>, sid: SurfaceId, rect: ScreenRect) {
        if let Some(sink) = sink {
            let _ = emit_app_scene_surface_bounds_changed(
                sink,
                SurfaceToken::NULL,
                SurfaceBoundsUpdate {
                    surface_id: sid.raw(),
                    x: rect.x,
                    y: rect.y,
                    width: rect.width,
                    height: rect.height,
                    scale_factor: 1.0,
                },
            );
        }
    }

    fn check_open_capability(
        &self,
        caps: WebEnvironmentCaps,
        spec: &SurfaceOpenSpec,
    ) -> Result<(), ServiceError> {
        if !caps.is_browser {
            return Err(ServiceError::Unsupported);
        }
        let app_caps = caps.to_app_scene_capabilities();
        match spec.role {
            SurfaceRole::Primary => Ok(()),
            SurfaceRole::Secondary | SurfaceRole::FloatingPanel => {
                if app_caps.supports_multi_surface {
                    Ok(())
                } else {
                    Err(ServiceError::Unsupported)
                }
            }
            SurfaceRole::PictureInPicture => {
                if app_caps.supports_pip {
                    Ok(())
                } else {
                    Err(ServiceError::Unsupported)
                }
            }
            SurfaceRole::AnchoredFlyout => {
                if spec.anchor_kind == FlyoutAnchorKind::StatusItem {
                    if app_caps.supports_status_item_anchor {
                        Ok(())
                    } else {
                        Err(ServiceError::Unsupported)
                    }
                } else if app_caps.supports_anchored_flyout {
                    Ok(())
                } else {
                    Err(ServiceError::Unsupported)
                }
            }
            SurfaceRole::Sheet => Err(ServiceError::Unsupported),
        }
    }

    fn open_or_reuse(&self, spec: SurfaceOpenSpec) -> Result<SurfaceId, ServiceError> {
        validate_surface_open_spec(&spec)?;
        let caps = self.driver.environment_caps();
        self.check_open_capability(caps, &spec)?;

        // 1. Check singleton reuse under lock.
        let reused = {
            let mut st = self.lock();
            if spec.singleton
                && let Some(&existing) = st.singletons.get(&spec.surface_key)
                && st.wm.contains(existing)
            {
                let was_hibernated = st
                    .wm
                    .get(existing)
                    .is_some_and(|w| w.scene_state == InteropSceneState::Hibernated);
                if was_hibernated {
                    st.wm
                        .set_scene_state(existing, InteropSceneState::Normal)
                        .map_err(map_wm_error)?;
                }
                st.wm.focus_window(existing).map_err(map_wm_error)?;
                let role = st
                    .surfaces
                    .get(&existing)
                    .map(|e| e.role)
                    .unwrap_or(spec.role);
                Some((existing, was_hibernated, role, st.event_sink))
            } else {
                None
            }
        };
        if let Some((existing, was_hibernated, role, sink)) = reused {
            let _ = self.driver.focus_surface(existing, role);
            if was_hibernated {
                self.emit_state(sink, existing, SceneState::Normal);
                self.emit_lifecycle(sink, existing, SurfaceLifecycleKind::Shown);
            }
            self.emit_lifecycle(sink, existing, SurfaceLifecycleKind::Focused);
            return Ok(existing);
        }

        // 2. Compute effective bounds (clamping extension popup to 800x600 or DOM popover to display work area).
        let is_ext_popup = spec.role == SurfaceRole::AnchoredFlyout && caps.is_extension_mode();
        let mut effective_bounds = spec.initial_bounds;
        if is_ext_popup {
            let clamped = clamp_extension_popup_size(
                spec.initial_bounds.width,
                spec.initial_bounds.height,
                spec.min_size,
                spec.max_size,
            );
            effective_bounds = ScreenRect::new(0.0, 0.0, clamped.width, clamped.height);
        } else if spec.role == SurfaceRole::AnchoredFlyout
            && let Some(anchor) = spec.anchor_rect
        {
            let work = self
                .driver
                .list_displays()
                .ok()
                .and_then(|d| d.into_iter().next())
                .map(|d| WindowRect::new(d.work_x, d.work_y, d.work_width, d.work_height))
                .unwrap_or(WindowRect::new(0.0, 0.0, 1280.0, 800.0));
            let placed = compute_flyout_rect(
                WindowRect::new(anchor.x, anchor.y, anchor.width, anchor.height),
                spec.initial_bounds.width,
                spec.initial_bounds.height,
                work,
                edge_to_interop(spec.preferred_edge),
                BarEdge::Unknown,
                DEFAULT_FLYOUT_ANCHOR_GAP_PX,
                DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
            );
            effective_bounds = ScreenRect::new(placed.x, placed.y, placed.width, placed.height);
        }

        // 3. Reserve SurfaceId synchronously in WindowManager before invoking driver.
        let mut effective_spec = spec;
        effective_spec.initial_bounds = effective_bounds;
        let presentation = spec_to_presentation(&effective_spec)?;
        let (sid, sink) = {
            let mut st = self.lock();
            let sid = alloc_surface_id(&mut st)?;
            st.wm.open_window(sid, presentation).map_err(map_wm_error)?;
            if effective_spec.singleton {
                st.singletons.insert(effective_spec.surface_key.clone(), sid);
            }
            st.surfaces.insert(
                sid,
                WebSurfaceEntry {
                    key: effective_spec.surface_key.clone(),
                    singleton: effective_spec.singleton,
                    hibernate_on_dismiss: effective_spec.hibernate_on_dismiss,
                    role: effective_spec.role,
                    min_size: effective_spec.min_size,
                    max_size: effective_spec.max_size,
                    is_extension_popup_surface: is_ext_popup,
                },
            );
            (sid, st.event_sink)
        };

        // 4. Realize through browser driver; rollback WindowManager reservation on failure.
        let realize_res = match effective_spec.role {
            SurfaceRole::Primary => Ok(()),
            SurfaceRole::Secondary | SurfaceRole::FloatingPanel => self.driver.open_secondary_window(
                sid,
                &effective_spec.title,
                effective_bounds.width,
                effective_bounds.height,
            ),
            SurfaceRole::PictureInPicture => self.driver.open_document_pip(
                sid,
                &effective_spec.title,
                effective_bounds.width,
                effective_bounds.height,
            ),
            SurfaceRole::AnchoredFlyout => {
                if is_ext_popup {
                    self.driver
                        .apply_extension_popup_size(effective_bounds.width, effective_bounds.height)
                        .map(|_| ())
                } else {
                    self.driver.open_dom_popover(
                        sid,
                        effective_bounds,
                        effective_spec.dismiss == DismissPolicy::Transient,
                    )
                }
            }
            SurfaceRole::Sheet => Err(ServiceError::Unsupported),
        };

        if let Err(err) = realize_res {
            let mut st = self.lock();
            let _ = st.wm.close_window(sid);
            if let Some(removed) = st.surfaces.remove(&sid)
                && removed.singleton
            {
                st.singletons.remove(&removed.key);
            }
            return Err(err);
        }

        self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::Opened);
        Ok(sid)
    }

    fn close_or_hibernate(&self, sid: SurfaceId, force: bool) -> Result<(), ServiceError> {
        enum Action {
            AlreadyHibernated,
            Hibernated(Option<NveDirectEventSink>, SurfaceRole),
            CloseRequested(Option<NveDirectEventSink>, bool),
            Closed(Option<NveDirectEventSink>, Vec<(SurfaceId, SurfaceRole)>),
        }

        let action = {
            let mut st = self.lock();
            let Some(entry) = st.surfaces.get(&sid).cloned() else {
                return Err(ServiceError::InvalidArg(format!(
                    "surface {} not found",
                    sid.raw()
                )));
            };
            let sink = st.event_sink;
            if !force && entry.hibernate_on_dismiss {
                let already = st
                    .wm
                    .get(sid)
                    .is_some_and(|w| w.scene_state == InteropSceneState::Hibernated);
                if already {
                    Action::AlreadyHibernated
                } else {
                    st.wm
                        .set_scene_state(sid, InteropSceneState::Hibernated)
                        .map_err(map_wm_error)?;
                    Action::Hibernated(sink, entry.role)
                }
            } else if !force {
                let emitted = st.wm.request_close(sid).map_err(map_wm_error)?;
                Action::CloseRequested(sink, emitted)
            } else {
                let closed_ids = st.wm.close_window(sid).map_err(map_wm_error)?;
                let mut closed = Vec::with_capacity(closed_ids.len());
                for cid in closed_ids {
                    let role = if let Some(removed) = st.surfaces.remove(&cid) {
                        if removed.singleton {
                            st.singletons.remove(&removed.key);
                        }
                        removed.role
                    } else {
                        entry.role
                    };
                    closed.push((cid, role));
                }
                Action::Closed(sink, closed)
            }
        };

        match action {
            Action::AlreadyHibernated => Ok(()),
            Action::Hibernated(sink, role) => {
                self.driver.close_surface(sid, role);
                self.emit_state(sink, sid, SceneState::Hibernated);
                self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::Hibernated);
                Ok(())
            }
            Action::CloseRequested(sink, emitted) => {
                if emitted {
                    self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::CloseRequested);
                }
                Ok(())
            }
            Action::Closed(sink, closed) => {
                for (cid, role) in closed {
                    self.driver.close_surface(cid, role);
                    self.emit_lifecycle(sink, cid, SurfaceLifecycleKind::Closed);
                }
                Ok(())
            }
        }
    }
}
