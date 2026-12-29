//! Browser (`wasm32`) and SSR/headless leaf for `nativeview-app-scene`
//! (`NV_MOD_APP_SCENE_SERVICE_ID = 0x001A`, `SLOT_APP_SCENE = 9`).
//!
//! [`WebAppScene`] runs the platform-neutral surface state machine (`WindowManager`, singletons,
//! toggle debounce, flyout placement, extension popup clamping, shared `validate_*` contract) in
//! Rust and realizes surfaces through a browser host implementing the spec's own
//! `spec::AppSceneBackend`: on `wasm32` the generated `export_app_scene_web_host!` binding
//! (ADR-018) over `js/host.js` (`window.open`, Document PiP, DOM `[popover]`, extension popup
//! document, badges, `window.screen`), elsewhere [`HeadlessBrowser`] (all-`false`, `Unsupported`).
//!
//! The browser host names the surfaces it realizes (`openSurface` returns the id) and reports
//! browser-side closes through its `surfaceLifecycle` event into [`WebAppScene::browser_event_sink`],
//! which routes them back to the owning scene.


mod backend;
mod headless;
mod popup;
mod state;

use std::sync::{Arc, Mutex, PoisonError, Weak};

use nativeview_abi::{HostServiceId, NvDirectEventSink, NvModStatus, OwnedHostOps, SurfaceId, SurfaceToken};
use nativeview_app_scene::convert::{record_flyout_dismissal_in, surface_bounds_in};
use nativeview_app_scene::spec::AppSceneBackend as Browser;
use nativeview_app_scene::{
    box_app_scene_host_ops, validate_size2f, AppSceneEvent, MorphFrame, NvModAppSceneHostOps,
    ScreenAnchorRect, ScreenRect, Size2f, SurfaceLifecycleKind,
};
use nativeview_host_services::ServiceError;
use nativeview_interop::{BarEdge, WindowRect};

pub use headless::HeadlessBrowser;
pub use popup::{clamp_extension_popup_size, EXTENSION_POPUP_MAX_HEIGHT_PX, EXTENSION_POPUP_MAX_WIDTH_PX};

use state::{WebSceneInner, WebSceneState};

nativeview_app_scene::export_app_scene_web_host!(nativeview_app_scene::spec, "/js/host.js");

/// Live scenes, for routing browser-side closes to the scene that tracks the surface.
static SCENES: Mutex<Vec<Weak<WebSceneInner>>> = Mutex::new(Vec::new());

/// Web (`wasm32`) / SSR [`nativeview_app_scene::AppSceneBackend`] for `hosts/web-shell`
/// Direct-FFI and `ServiceSlots`.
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
        SCENES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|w| w.strong_count() > 0 && !std::ptr::eq(w.as_ptr(), Arc::as_ptr(&self.inner)));
        let owned: Vec<SurfaceId> = {
            let mut st = self.inner.lock();
            st.event_sink = None;
            st.singletons.clear();
            let owned: Vec<SurfaceId> = st.surfaces.drain().map(|(sid, _)| sid).collect();
            for &sid in &owned {
                let _ = st.wm.close_window(sid);
            }
            let _ = st.wm.drain_events();
            owned
        };
        self.inner.close_in_browser(&owned);
    }
}

impl WebAppScene {
    /// Creates a [`WebAppScene`] realized by the browser host on `wasm32` (installed now, so its
    /// DOM listeners report into [`Self::browser_event_sink`] from the start) or by
    /// [`HeadlessBrowser`] elsewhere.
    #[must_use]
    pub fn new() -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            Self::with_browser(browser_host())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self::headless()
        }
    }

    /// Creates a headless/SSR instance with honest all-`false` capabilities (even on `wasm32`).
    #[must_use]
    pub fn headless() -> Self {
        Self::with_browser(Arc::new(HeadlessBrowser))
    }

    /// Creates a [`WebAppScene`] realized by `browser`, which must emit browser-side closes into
    /// [`Self::browser_event_sink`] and name its surfaces uniquely across scenes.
    #[must_use]
    pub fn with_browser(browser: Arc<dyn Browser>) -> Self {
        let inner = Arc::new(WebSceneInner { browser, state: Mutex::new(WebSceneState::default()) });
        SCENES.lock().unwrap_or_else(PoisonError::into_inner).push(Arc::downgrade(&inner));
        Self { inner }
    }

    /// The sink a browser host emits `surfaceLifecycle(id, Closed | DismissedOutside)` into when
    /// the browser closed or light-dismissed a surface on its own; routed to the owning scene.
    #[must_use]
    pub fn browser_event_sink() -> NvDirectEventSink {
        NvDirectEventSink { sink_ctx: core::ptr::null_mut(), emit_fn: Some(route_browser_event) }
    }

    /// Boxes this [`Arc<WebAppScene>`] into Direct-FFI [`OwnedHostOps<NvModAppSceneHostOps>`].
    #[must_use]
    pub fn into_host_ops(self: Arc<Self>) -> OwnedHostOps<NvModAppSceneHostOps> {
        box_app_scene_host_ops(self)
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

    /// Applies an intrinsic layout measurement (`NV_IFACE_LAYOUT::measure_surface`) to an
    /// extension popup surface, clamping strictly to browser `800×600` and `[min_size, max_size]`.
    pub fn apply_intrinsic_popup_size(&self, surface_id: SurfaceId, measured: Size2f) -> Result<Size2f, ServiceError> {
        validate_size2f(measured, "measured")?;
        let (min_size, max_size) = {
            let st = self.inner.lock();
            let entry = st.entry(surface_id)?;
            if !entry.is_extension_popup_surface {
                return Err(ServiceError::Unsupported);
            }
            (entry.min_size, entry.max_size)
        };
        let applied = clamp_extension_popup_size(measured.width, measured.height, min_size, max_size);
        let rect = ScreenRect::new(0.0, 0.0, applied.width, applied.height);
        self.inner.browser.set_surface_bounds(surface_id.raw(), rect)?;
        let sink = {
            let mut st = self.inner.lock();
            let _ = st.wm.set_bounds(surface_id, WindowRect::new(0.0, 0.0, applied.width, applied.height));
            let _ = st.wm.drain_events();
            st.event_sink
        };
        self.inner.emit_bounds(sink, surface_id, rect);
        Ok(applied)
    }

    /// Resolves a browser-coordinate anchor rectangle against the active display work area into a
    /// [`ScreenAnchorRect`] ready to drive [`nativeview_app_scene::DetentMorphEngine`] on Web.
    #[must_use]
    pub fn resolve_screen_anchor(
        &self,
        anchor: ScreenRect,
        bar_edge: BarEdge,
        is_rtl: bool,
    ) -> ScreenAnchorRect {
        let displays = self.inner.browser.list_displays().unwrap_or_default();
        ScreenAnchorRect::resolve_from_displays(anchor, &displays, bar_edge, true, is_rtl)
    }

    /// Applies one [`MorphFrame`] produced by [`nativeview_app_scene::DetentMorphEngine`] to a
    /// live Web flyout/popover surface, forwarding bounds, corner radius, and vibrancy alpha to
    /// the browser host and keeping `WindowManager` + tracked morph state in sync.
    pub fn apply_morph_frame(
        &self,
        surface_id: SurfaceId,
        frame: MorphFrame,
    ) -> Result<(), ServiceError> {
        {
            let st = self.inner.lock();
            let _ = st.entry(surface_id)?;
        }
        self.inner.browser.set_surface_bounds(surface_id.raw(), frame.bounds)?;
        let sink = {
            let mut st = self.inner.lock();
            let _ = st.wm.set_bounds(
                surface_id,
                WindowRect::new(
                    frame.bounds.x,
                    frame.bounds.y,
                    frame.bounds.width,
                    frame.bounds.height,
                ),
            );
            let _ = st.wm.drain_events();
            if let Some(entry) = st.surfaces.get_mut(&surface_id) {
                entry.last_morph = Some(frame);
            }
            st.event_sink
        };
        self.inner.emit_bounds(sink, surface_id, frame.bounds);
        Ok(())
    }

    /// Returns the last [`MorphFrame`] applied to `surface_id` (bounds, corner radius, vibrancy, detent).
    #[must_use]
    pub fn surface_morph(&self, surface_id: SurfaceId) -> Option<MorphFrame> {
        self.inner.lock().surfaces.get(&surface_id).and_then(|e| e.last_morph)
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

/// `NvDirectEventSink` behind [`WebAppScene::browser_event_sink`]: a browser-side close of a
/// surface reaches the scene tracking it (`NotFound` when none does).
unsafe extern "C" fn route_browser_event(
    _ctx: *mut core::ffi::c_void,
    _target: SurfaceToken,
    _service: HostServiceId,
    event_id: u32,
    _flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    let payload = if ptr.is_null() || len == 0 {
        &[][..]
    } else {
        // SAFETY: the generated `emit_app_scene_*` helpers pass a payload valid for this call.
        unsafe { core::slice::from_raw_parts(ptr, len) }
    };
    let Some(AppSceneEvent::SurfaceLifecycle { surface_id, kind }) = AppSceneEvent::read_direct(event_id, payload)
    else {
        return NvModStatus::InvalidArg.as_i32();
    };
    let dismissed_outside = match kind {
        SurfaceLifecycleKind::Closed => false,
        SurfaceLifecycleKind::DismissedOutside => true,
        _ => return NvModStatus::InvalidArg.as_i32(),
    };
    let owner = SCENES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter_map(Weak::upgrade)
        .find(|scene| scene.lock().surfaces.contains_key(&surface_id));
    match owner {
        Some(scene) => {
            scene.handle_native_surface_closed(surface_id, dismissed_outside);
            0
        }
        None => NvModStatus::NotFound.as_i32(),
    }
}

/// The page's browser host, created now (its DOM listeners report browser-side closes from the
/// start) and subscribed once to [`WebAppScene::browser_event_sink`] for the life of the wasm
/// instance; a host whose factory fails leaves the scene headless.
#[cfg(target_arch = "wasm32")]
fn browser_host() -> Arc<dyn Browser> {
    thread_local! {
        static ROUTED: Result<nativeview_hybrid_web::EventSubscription, NvModStatus> =
            WebAppSceneHost::subscribe(WebAppScene::browser_event_sink(), SurfaceToken::NULL);
    }
    if ROUTED.with(Result::is_ok) { Arc::new(WebAppSceneHost) } else { Arc::new(HeadlessBrowser) }
}
