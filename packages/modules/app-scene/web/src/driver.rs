//! Platform driver abstraction and pure Web geometry/capability helpers for `nativeview-app-scene-web`.

use nativeview_abi::SurfaceId;
use nativeview_app_scene::{AppSceneCapabilities, DisplayInfo, ScreenRect, Size2f, SurfaceRole};
use nativeview_host_services::ServiceError;

/// Maximum logical width (CSS px) permitted by Chromium/Firefox/Safari extension popups.
pub const EXTENSION_POPUP_MAX_WIDTH_PX: f32 = 800.0;
/// Maximum logical height (CSS px) permitted by Chromium/Firefox/Safari extension popups.
pub const EXTENSION_POPUP_MAX_HEIGHT_PX: f32 = 600.0;

/// Bitmask bit: live browser DOM `window` + `document` present.
pub const WEB_CAP_BROWSER: u32 = 1 << 0;
/// Bitmask bit: `chrome.action` or `browser.action` extension API present.
pub const WEB_CAP_EXTENSION_ACTION: u32 = 1 << 1;
/// Bitmask bit: running inside an extension popup document (`chrome-extension://` / `moz-extension://` / `safari-web-extension://`).
pub const WEB_CAP_EXTENSION_POPUP: u32 = 1 << 2;
/// Bitmask bit: `window.documentPictureInPicture.requestWindow` present.
pub const WEB_CAP_DOCUMENT_PIP: u32 = 1 << 3;
/// Bitmask bit: `navigator.setAppBadge` present.
pub const WEB_CAP_NAVIGATOR_BADGE: u32 = 1 << 4;
/// Bitmask bit: HTML Popover API (`HTMLElement.prototype.showPopover`) present.
pub const WEB_CAP_POPOVER_API: u32 = 1 << 5;
/// Bitmask bit: CSS `backdrop-filter` supported.
pub const WEB_CAP_BACKDROP_FILTER: u32 = 1 << 6;

/// Snapshot of live Web/Extension runtime feature flags probed from JS or injected in tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WebEnvironmentCaps {
    pub is_browser: bool,
    pub has_extension_action: bool,
    pub is_extension_popup: bool,
    pub has_document_pip: bool,
    pub has_navigator_badge: bool,
    pub has_popover_api: bool,
    pub has_backdrop_filter: bool,
}

impl WebEnvironmentCaps {
    /// Decodes the compact bitmask returned by JS capability probing (zero allocations).
    #[must_use]
    #[inline]
    pub const fn from_bits(bits: u32) -> Self {
        Self {
            is_browser: (bits & WEB_CAP_BROWSER) != 0,
            has_extension_action: (bits & WEB_CAP_EXTENSION_ACTION) != 0,
            is_extension_popup: (bits & WEB_CAP_EXTENSION_POPUP) != 0,
            has_document_pip: (bits & WEB_CAP_DOCUMENT_PIP) != 0,
            has_navigator_badge: (bits & WEB_CAP_NAVIGATOR_BADGE) != 0,
            has_popover_api: (bits & WEB_CAP_POPOVER_API) != 0,
            has_backdrop_filter: (bits & WEB_CAP_BACKDROP_FILTER) != 0,
        }
    }

    /// Returns true when running in a browser extension context (`chrome.action` / `browser.action` / popup).
    #[must_use]
    #[inline]
    pub const fn is_extension_mode(self) -> bool {
        self.has_extension_action || self.is_extension_popup
    }

    /// Converts probed Web environment capabilities into honest [`AppSceneCapabilities`] (zero allocations).
    #[must_use]
    #[inline]
    pub const fn to_app_scene_capabilities(self) -> AppSceneCapabilities {
        if !self.is_browser {
            return AppSceneCapabilities {
                supports_multi_surface: false,
                supports_accessory_mode: false,
                supports_anchored_flyout: false,
                supports_status_item_anchor: false,
                supports_global_positioning: false,
                supports_sheet: false,
                supports_pip: false,
                supports_backdrop_material: false,
                supports_app_badge: false,
                reserved0: 0,
                reserved1: 0,
                reserved2: 0,
            };
        }
        let extension = self.is_extension_mode();
        AppSceneCapabilities {
            supports_multi_surface: true,
            supports_accessory_mode: false,
            supports_anchored_flyout: extension || self.has_popover_api,
            supports_status_item_anchor: extension,
            supports_global_positioning: false,
            supports_sheet: false,
            supports_pip: self.has_document_pip,
            supports_backdrop_material: self.has_backdrop_filter,
            supports_app_badge: extension || self.has_navigator_badge,
            reserved0: 0,
            reserved1: 0,
            reserved2: 0,
        }
    }
}

/// Clamps an extension popup's requested or measured logical size to `[min_size, min(max_size, 800x600)]`.
#[must_use]
#[inline]
pub fn clamp_extension_popup_size(
    width: f32,
    height: f32,
    min_size: Option<Size2f>,
    max_size: Option<Size2f>,
) -> Size2f {
    let min_w = min_size
        .map(|s| s.width.clamp(1.0, EXTENSION_POPUP_MAX_WIDTH_PX))
        .unwrap_or(1.0);
    let min_h = min_size
        .map(|s| s.height.clamp(1.0, EXTENSION_POPUP_MAX_HEIGHT_PX))
        .unwrap_or(1.0);
    let max_w = max_size
        .map(|s| s.width.min(EXTENSION_POPUP_MAX_WIDTH_PX))
        .unwrap_or(EXTENSION_POPUP_MAX_WIDTH_PX)
        .max(min_w);
    let max_h = max_size
        .map(|s| s.height.min(EXTENSION_POPUP_MAX_HEIGHT_PX))
        .unwrap_or(EXTENSION_POPUP_MAX_HEIGHT_PX)
        .max(min_h);
    let safe_w = if width.is_finite() { width } else { min_w };
    let safe_h = if height.is_finite() { height } else { min_h };
    Size2f::new(safe_w.clamp(min_w, max_w), safe_h.clamp(min_h, max_h))
}

/// Maximum integer safely representable in IEEE-754 double precision (`Number.MAX_SAFE_INTEGER`).
const JS_MAX_SAFE_INTEGER: u64 = (1u64 << 53) - 1;

/// Parses a non-negative integer badge count safe for `navigator.setAppBadge(count)`.
/// Returns `None` for non-numeric indicator badges or values exceeding JS `Number.MAX_SAFE_INTEGER`
/// (which fall back to flag-only `navigator.setAppBadge()`).
#[must_use]
#[inline]
pub fn parse_navigator_badge_count(label: &str) -> Option<u64> {
    let trimmed = label.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u64>().ok().filter(|&n| n <= JS_MAX_SAFE_INTEGER)
}

/// Pure constructor converting `window.screen`, `window.visualViewport`, and `devicePixelRatio`
/// metrics into a canonical [`DisplayInfo`].
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn display_info_from_web_metrics(
    screen_w: f32,
    screen_h: f32,
    avail_x: f32,
    avail_y: f32,
    avail_w: f32,
    avail_h: f32,
    vv_x: f32,
    vv_y: f32,
    vv_w: f32,
    vv_h: f32,
    dpr: f32,
) -> DisplayInfo {
    let bounds_w = if screen_w.is_finite() && screen_w > 0.0 { screen_w } else { 1024.0 };
    let bounds_h = if screen_h.is_finite() && screen_h > 0.0 { screen_h } else { 768.0 };
    let has_vv = vv_w.is_finite() && vv_h.is_finite() && vv_w > 0.0 && vv_h > 0.0;
    let has_avail = avail_w.is_finite() && avail_h.is_finite() && avail_w > 0.0 && avail_h > 0.0;
    let (work_x, work_y, work_w, work_h) = if has_vv {
        (
            if vv_x.is_finite() { vv_x } else { 0.0 },
            if vv_y.is_finite() { vv_y } else { 0.0 },
            vv_w,
            vv_h,
        )
    } else if has_avail {
        (
            if avail_x.is_finite() { avail_x } else { 0.0 },
            if avail_y.is_finite() { avail_y } else { 0.0 },
            avail_w,
            avail_h,
        )
    } else {
        (0.0, 0.0, bounds_w, bounds_h)
    };
    let scale = if dpr.is_finite() && dpr > 0.0 { dpr } else { 1.0 };
    DisplayInfo {
        display_id: 1,
        bounds_x: 0.0,
        bounds_y: 0.0,
        bounds_width: bounds_w,
        bounds_height: bounds_h,
        work_x,
        work_y,
        work_width: work_w,
        work_height: work_h,
        scale_factor: scale,
        is_primary: true,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
    }
}

/// Host-side Web platform driver backing [`crate::WebAppScene`] (browser JS on `wasm32`,
/// honest headless driver on SSR/native, or injectable mock in unit tests).
pub trait WebSceneDriver: Send + Sync {
    fn environment_caps(&self) -> WebEnvironmentCaps;
    fn set_badge(&self, label: Option<&str>) -> Result<(), ServiceError>;
    fn apply_extension_popup_size(&self, width: f32, height: f32) -> Result<Size2f, ServiceError>;
    fn open_secondary_window(
        &self,
        surface_id: SurfaceId,
        title: &str,
        width: f32,
        height: f32,
    ) -> Result<(), ServiceError>;
    fn open_document_pip(
        &self,
        surface_id: SurfaceId,
        title: &str,
        width: f32,
        height: f32,
    ) -> Result<(), ServiceError>;
    fn open_dom_popover(
        &self,
        surface_id: SurfaceId,
        bounds: ScreenRect,
        transient: bool,
    ) -> Result<(), ServiceError>;
    fn close_surface(&self, surface_id: SurfaceId, role: SurfaceRole);
    /// Closes and removes all platform handles owned by this driver instance on teardown.
    fn close_all(&self) {}
    fn focus_surface(&self, surface_id: SurfaceId, role: SurfaceRole) -> Result<(), ServiceError>;
    fn set_surface_title(
        &self,
        surface_id: SurfaceId,
        role: SurfaceRole,
        title: &str,
    ) -> Result<(), ServiceError>;
    fn set_surface_bounds(
        &self,
        surface_id: SurfaceId,
        role: SurfaceRole,
        bounds: ScreenRect,
    ) -> Result<ScreenRect, ServiceError>;
    fn list_displays(&self) -> Result<Vec<DisplayInfo>, ServiceError>;
}

/// Honest non-browser driver for SSR and headless non-`wasm32` hosts (zero panics).
#[derive(Debug, Default, Clone, Copy)]
pub struct HeadlessWebSceneDriver;

impl WebSceneDriver for HeadlessWebSceneDriver {
    #[inline]
    fn environment_caps(&self) -> WebEnvironmentCaps {
        WebEnvironmentCaps::default()
    }

    fn set_badge(&self, _label: Option<&str>) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }

    fn apply_extension_popup_size(&self, _width: f32, _height: f32) -> Result<Size2f, ServiceError> {
        Err(ServiceError::Unsupported)
    }

    fn open_secondary_window(
        &self,
        _surface_id: SurfaceId,
        _title: &str,
        _width: f32,
        _height: f32,
    ) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }

    fn open_document_pip(
        &self,
        _surface_id: SurfaceId,
        _title: &str,
        _width: f32,
        _height: f32,
    ) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }

    fn open_dom_popover(
        &self,
        _surface_id: SurfaceId,
        _bounds: ScreenRect,
        _transient: bool,
    ) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }

    fn close_surface(&self, _surface_id: SurfaceId, _role: SurfaceRole) {}

    fn focus_surface(
        &self,
        _surface_id: SurfaceId,
        _role: SurfaceRole,
    ) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }

    fn set_surface_title(
        &self,
        _surface_id: SurfaceId,
        _role: SurfaceRole,
        _title: &str,
    ) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }

    fn set_surface_bounds(
        &self,
        _surface_id: SurfaceId,
        _role: SurfaceRole,
        _bounds: ScreenRect,
    ) -> Result<ScreenRect, ServiceError> {
        Err(ServiceError::Unsupported)
    }

    fn list_displays(&self) -> Result<Vec<DisplayInfo>, ServiceError> {
        Err(ServiceError::Unsupported)
    }
}
