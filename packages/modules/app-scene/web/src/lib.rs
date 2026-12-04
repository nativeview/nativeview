//! Browser (`wasm32`) and SSR/headless leaf for `nativeview-app-scene`
//! (`NV_MOD_APP_SCENE_SERVICE_ID = 0x001A`, `SLOT_APP_SCENE = 9`).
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
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use nativeview_abi::{NvDirectEventSink, OwnedHostOps, SurfaceId, SurfaceToken};
pub use nativeview_app_scene::{
    box_app_scene_backend_host_ops, AppPresence, AppSceneBackend, AppSceneCapabilities,
    AppSceneEvent, DismissPolicy, DisplayInfo, FlyoutAnchorKind, FlyoutChrome, FlyoutEdge,
    FlyoutReanchorSpec, FlyoutSizing, NvModAppSceneHostOps, SceneState, ScreenRect, Size2f,
    SurfaceBoundsUpdate, SurfaceLifecycleKind, SurfaceMaterial, SurfaceOpenSpec, SurfaceRole,
    TRAY_TOGGLE_DEBOUNCE_MS,
};
use nativeview_app_scene::convert::{
    alloc_surface_id_in, edge_to_interop, map_wm_error, record_flyout_dismissal_in,
    spec_to_presentation, surface_bounds_in,
};
use nativeview_app_scene::{
    emit_app_scene_surface_bounds_changed, emit_app_scene_surface_lifecycle,
    emit_app_scene_surface_state_changed, validate_size2f, validate_surface_open_spec,
};
use nativeview_host_services::ServiceError;
use nativeview_interop::{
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

static NEXT_INSTANCE_ID: AtomicU32 = AtomicU32::new(1);

fn alloc_instance_id() -> u32 {
    loop {
        let id = NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            return id;
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct WebSurfaceEntry {
    pub(crate) key: String,
    pub(crate) title: String,
    pub(crate) singleton: bool,
    pub(crate) hibernate_on_dismiss: bool,
    pub(crate) dismiss: DismissPolicy,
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
    pub(crate) event_sink: Option<NvDirectEventSink>,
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

pub(crate) struct WebSceneInner {
    pub(crate) instance_id: u32,
    pub(crate) driver: Arc<dyn WebSceneDriver>,
    pub(crate) state: Mutex<WebSceneState>,
}

fn active_instances() -> &'static Mutex<HashMap<u32, Weak<WebSceneInner>>> {
    static MAP: OnceLock<Mutex<HashMap<u32, Weak<WebSceneInner>>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn dispatch_native_surface_closed(
    instance_id: u32,
    surface_id_raw: u32,
    dismissed_outside: bool,
) {
    let Some(sid) = SurfaceId::from_raw(surface_id_raw) else {
        return;
    };
    let target = active_instances()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&instance_id)
        .and_then(Weak::upgrade);
    if let Some(inner) = target {
        inner.handle_native_surface_closed(sid, dismissed_outside);
    }
}

/// Web (`wasm32`) / SSR [`AppSceneBackend`] for `hosts/web-shell` Direct-FFI and `ServiceSlots`.
pub struct WebAppScene {
    pub(crate) inner: Arc<WebSceneInner>,
}

impl Default for WebAppScene {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for WebAppScene {
    fn drop(&mut self) {
        active_instances()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.inner.instance_id);
        let owned: Vec<(SurfaceId, SurfaceRole)> = {
            let mut st = self.inner.lock();
            st.event_sink = None;
            st.singletons.clear();
            let list: Vec<_> = st.surfaces.drain().map(|(sid, e)| (sid, e.role)).collect();
            for (sid, _) in &list {
                let _ = st.wm.close_window(*sid);
            }
            let _ = st.wm.drain_events();
            list
        };
        for (sid, role) in owned {
            self.inner.driver.close_surface(sid, role);
        }
        self.inner.driver.close_all();
    }
}

impl WebAppScene {
    /// Creates a [`WebAppScene`] backed by the live browser driver on `wasm32` or the honest
    /// all-`false` [`HeadlessWebSceneDriver`] on SSR/native targets.
    #[must_use]
    pub fn new() -> Self {
        let instance_id = alloc_instance_id();
        #[cfg(target_arch = "wasm32")]
        let driver: Arc<dyn WebSceneDriver> = Arc::new(wasm::BrowserSceneDriver::new(instance_id));
        #[cfg(not(target_arch = "wasm32"))]
        let driver: Arc<dyn WebSceneDriver> = Arc::new(HeadlessWebSceneDriver);
        Self::with_driver_and_id(instance_id, driver)
    }

    /// Creates a headless/SSR instance with honest all-`false` capabilities (even on `wasm32`).
    #[must_use]
    pub fn headless() -> Self {
        Self::with_driver(Arc::new(HeadlessWebSceneDriver))
    }

    /// Creates a [`WebAppScene`] backed by an explicit [`WebSceneDriver`] (unit tests & custom shells).
    #[must_use]
    pub fn with_driver(driver: Arc<dyn WebSceneDriver>) -> Self {
        Self::with_driver_and_id(alloc_instance_id(), driver)
    }

    fn with_driver_and_id(instance_id: u32, driver: Arc<dyn WebSceneDriver>) -> Self {
        let inner = Arc::new(WebSceneInner {
            instance_id,
            driver,
            state: Mutex::new(WebSceneState::default()),
        });
        active_instances()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(instance_id, Arc::downgrade(&inner));
        Self { inner }
    }

    /// Unique instance identifier used to isolate DOM IDs and window names across surfaces.
    #[must_use]
    #[inline]
    pub fn instance_id(&self) -> u32 {
        self.inner.instance_id
    }

    /// Boxes this [`Arc<WebAppScene>`] into Direct-FFI [`OwnedHostOps<NvModAppSceneHostOps>`].
    #[must_use]
    pub fn into_host_ops(self: Arc<Self>) -> OwnedHostOps<NvModAppSceneHostOps> {
        box_app_scene_backend_host_ops(self)
    }

    /// Attaches or clears the Direct-FFI event sink used to emit lifecycle/bounds/state events.
    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        self.inner.lock().event_sink = sink;
    }

    /// Returns the last successfully applied badge label (if any).
    #[must_use]
    pub fn badge(&self) -> Option<String> {
        self.inner.lock().badge.clone()
    }

    /// Returns the current probed [`WebEnvironmentCaps`].
    #[must_use]
    #[inline]
    pub fn environment_caps(&self) -> WebEnvironmentCaps {
        self.inner.driver.environment_caps()
    }

    /// Advances the monotonic clock used by `toggle_surface` debounce checks (tests/hosts).
    pub fn set_clock_ns(&self, now_ns: u64) {
        self.inner.lock().clock_ns = now_ns;
    }

    /// Records a flyout dismissal timestamp for toggle-close debounce suppression.
    pub fn record_flyout_dismissal(&self, anchor_rect: Option<ScreenRect>) {
        let mut st = self.inner.lock();
        let now = st.clock_ns;
        record_flyout_dismissal_in(&mut st.debounce, now, anchor_rect);
    }

    /// Handles an external native browser close (`beforeunload`, PiP `pagehide`/rejection) or
    /// popover light-dismiss (`toggle` -> `closed`), syncing Rust state and emitting events.
    pub fn handle_native_surface_closed(&self, surface_id: SurfaceId, dismissed_outside: bool) {
        self.inner
            .handle_native_surface_closed(surface_id, dismissed_outside);
    }

    /// Applies an intrinsic layout measurement (`NV_IFACE_LAYOUT::measure_surface`) to an
    /// extension popup surface, clamping strictly to browser `800×600` and `[min_size, max_size]`.
    pub fn apply_intrinsic_popup_size(
        &self,
        surface_id: SurfaceId,
        measured: Size2f,
    ) -> Result<Size2f, ServiceError> {
        validate_size2f(measured, "measured")?;
        let caps = self.inner.driver.environment_caps();
        if !caps.is_browser || !caps.is_extension_mode() {
            return Err(ServiceError::Unsupported);
        }
        let (min_size, max_size) = {
            let st = self.inner.lock();
            let Some(entry) = st.surfaces.get(&surface_id) else {
                return Err(ServiceError::InvalidArg(format!(
                    "surface {} not found",
                    surface_id.raw()
                )));
            };
            if !entry.is_extension_popup_surface {
                return Err(ServiceError::Unsupported);
            }
            (entry.min_size, entry.max_size)
        };
        let clamped = clamp_extension_popup_size(measured.width, measured.height, min_size, max_size);
        let applied = self
            .inner
            .driver
            .apply_extension_popup_size(clamped.width, clamped.height)?;
        let sink = {
            let mut st = self.inner.lock();
            let _ = st.wm.set_bounds(
                surface_id,
                WindowRect::new(0.0, 0.0, applied.width, applied.height),
            );
            let _ = st.wm.drain_events();
            st.event_sink
        };
        self.inner.emit_bounds(
            sink,
            surface_id,
            ScreenRect::new(0.0, 0.0, applied.width, applied.height),
        );
        Ok(applied)
    }

    /// Returns the currently tracked logical bounds of `surface_id`, if open.
    #[must_use]
    pub fn surface_bounds(&self, surface_id: SurfaceId) -> Option<ScreenRect> {
        surface_bounds_in(&self.inner.lock().wm, surface_id)
    }

    #[must_use]
    pub fn open_surface_count(&self) -> usize {
        self.inner.lock().wm.open_window_count()
    }
}

impl WebSceneInner {
    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, WebSceneState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn emit_lifecycle(
        &self,
        sink: Option<NvDirectEventSink>,
        sid: SurfaceId,
        kind: SurfaceLifecycleKind,
    ) {
        if let Some(sink) = sink {
            let _ = emit_app_scene_surface_lifecycle(sink, SurfaceToken::NULL, sid.raw(), kind);
        }
    }

    pub(crate) fn emit_state(
        &self,
        sink: Option<NvDirectEventSink>,
        sid: SurfaceId,
        state: SceneState,
    ) {
        if let Some(sink) = sink {
            let _ = emit_app_scene_surface_state_changed(sink, SurfaceToken::NULL, sid.raw(), state);
        }
    }

    pub(crate) fn emit_bounds(
        &self,
        sink: Option<NvDirectEventSink>,
        sid: SurfaceId,
        rect: ScreenRect,
    ) {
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

    pub(crate) fn check_open_capability(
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
                } else if caps.has_popover_api {
                    Ok(())
                } else {
                    Err(ServiceError::Unsupported)
                }
            }
            SurfaceRole::Sheet => Err(ServiceError::Unsupported),
        }
    }

    pub(crate) fn realize_surface(
        &self,
        sid: SurfaceId,
        role: SurfaceRole,
        title: &str,
        bounds: ScreenRect,
        dismiss: DismissPolicy,
        is_ext_popup: bool,
    ) -> Result<(), ServiceError> {
        match role {
            SurfaceRole::Primary => Ok(()),
            SurfaceRole::Secondary | SurfaceRole::FloatingPanel => self
                .driver
                .open_secondary_window(sid, title, bounds.width, bounds.height),
            SurfaceRole::PictureInPicture => {
                self.driver
                    .open_document_pip(sid, title, bounds.width, bounds.height)
            }
            SurfaceRole::AnchoredFlyout => {
                if is_ext_popup {
                    self.driver
                        .apply_extension_popup_size(bounds.width, bounds.height)
                        .map(|_| ())
                } else {
                    self.driver
                        .open_dom_popover(sid, bounds, dismiss == DismissPolicy::Transient)
                }
            }
            SurfaceRole::Sheet => Err(ServiceError::Unsupported),
        }
    }

    pub(crate) fn handle_native_surface_closed(&self, sid: SurfaceId, dismissed_outside: bool) {
        enum Outcome {
            None,
            Hibernated(Option<NvDirectEventSink>),
            Closed(Option<NvDirectEventSink>, Vec<SurfaceId>),
        }

        let outcome = {
            let mut st = self.lock();
            let Some(entry) = st.surfaces.get(&sid).cloned() else {
                return;
            };
            let sink = st.event_sink;
            if dismissed_outside && entry.hibernate_on_dismiss {
                let already = st
                    .wm
                    .get(sid)
                    .is_some_and(|w| w.scene_state == InteropSceneState::Hibernated);
                if already {
                    Outcome::None
                } else {
                    let _ = st.wm.set_scene_state(sid, InteropSceneState::Hibernated);
                    let _ = st.wm.drain_events();
                    let now = st.clock_ns;
                    let bounds = surface_bounds_in(&st.wm, sid);
                    record_flyout_dismissal_in(&mut st.debounce, now, bounds);
                    Outcome::Hibernated(sink)
                }
            } else {
                let closed_ids = st.wm.close_window(sid).unwrap_or_else(|_| vec![sid]);
                let _ = st.wm.drain_events();
                for &cid in &closed_ids {
                    if let Some(removed) = st.surfaces.remove(&cid)
                        && removed.singleton
                    {
                        st.singletons.remove(&removed.key);
                    }
                }
                Outcome::Closed(sink, closed_ids)
            }
        };

        match outcome {
            Outcome::None => {}
            Outcome::Hibernated(sink) => {
                self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::DismissedOutside);
                self.emit_state(sink, sid, SceneState::Hibernated);
                self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::Hibernated);
            }
            Outcome::Closed(sink, closed) => {
                if dismissed_outside {
                    self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::DismissedOutside);
                }
                for cid in closed {
                    self.emit_lifecycle(sink, cid, SurfaceLifecycleKind::Closed);
                }
            }
        }
    }

    pub(crate) fn open_or_reuse(&self, spec: SurfaceOpenSpec) -> Result<SurfaceId, ServiceError> {
        validate_surface_open_spec(&spec)?;
        let caps = self.driver.environment_caps();
        self.check_open_capability(caps, &spec)?;

        // 1. Check singleton reuse under lock.
        let reused = {
            let st = self.lock();
            if spec.singleton
                && let Some(&existing) = st.singletons.get(&spec.surface_key)
                && let Some(entry) = st.surfaces.get(&existing).cloned()
                && st.wm.contains(existing)
            {
                let was_hibernated = st
                    .wm
                    .get(existing)
                    .is_some_and(|w| w.scene_state == InteropSceneState::Hibernated);
                let bounds = surface_bounds_in(&st.wm, existing).unwrap_or(spec.initial_bounds);
                Some((existing, was_hibernated, entry, bounds, st.event_sink))
            } else {
                None
            }
        };
        if let Some((existing, was_hibernated, entry, bounds, sink)) = reused {
            if was_hibernated {
                self.realize_surface(
                    existing,
                    entry.role,
                    &entry.title,
                    bounds,
                    entry.dismiss,
                    entry.is_extension_popup_surface,
                )?;
                let mut st = self.lock();
                st.wm
                    .set_scene_state(existing, InteropSceneState::Normal)
                    .map_err(map_wm_error)?;
                st.wm.focus_window(existing).map_err(map_wm_error)?;
                let _ = st.wm.drain_events();
                let _ = self.driver.focus_surface(existing, entry.role);
                self.emit_state(sink, existing, SceneState::Normal);
                self.emit_lifecycle(sink, existing, SurfaceLifecycleKind::Shown);
                self.emit_lifecycle(sink, existing, SurfaceLifecycleKind::Focused);
            } else {
                {
                    let mut st = self.lock();
                    st.wm.focus_window(existing).map_err(map_wm_error)?;
                    let _ = st.wm.drain_events();
                }
                let _ = self.driver.focus_surface(existing, entry.role);
                self.emit_lifecycle(sink, existing, SurfaceLifecycleKind::Focused);
            }
            return Ok(existing);
        }

        // 2. Compute effective bounds (clamping StatusItem extension popup to 800x600 or DOM popover to display work area).
        let is_ext_popup = spec.role == SurfaceRole::AnchoredFlyout
            && caps.is_extension_mode()
            && spec.anchor_kind == FlyoutAnchorKind::StatusItem;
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
            let mut guard = self.lock();
            let st = &mut *guard;
            let sid = alloc_surface_id_in(&st.wm, &mut st.next_surface_raw)?;
            st.wm.open_window(sid, presentation).map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
            if effective_spec.singleton {
                st.singletons.insert(effective_spec.surface_key.clone(), sid);
            }
            st.surfaces.insert(
                sid,
                WebSurfaceEntry {
                    key: effective_spec.surface_key.clone(),
                    title: effective_spec.title.clone(),
                    singleton: effective_spec.singleton,
                    hibernate_on_dismiss: effective_spec.hibernate_on_dismiss,
                    dismiss: effective_spec.dismiss,
                    role: effective_spec.role,
                    min_size: effective_spec.min_size,
                    max_size: effective_spec.max_size,
                    is_extension_popup_surface: is_ext_popup,
                },
            );
            (sid, st.event_sink)
        };

        // 4. Realize through browser driver; rollback WindowManager reservation on failure.
        let realize_res = self.realize_surface(
            sid,
            effective_spec.role,
            &effective_spec.title,
            effective_bounds,
            effective_spec.dismiss,
            is_ext_popup,
        );
        if let Err(err) = realize_res {
            let mut st = self.lock();
            let _ = st.wm.close_window(sid);
            let _ = st.wm.drain_events();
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
}
