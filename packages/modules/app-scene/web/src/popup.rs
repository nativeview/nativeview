//! Browser extension popup sizing policy (`action.default_popup` documents are capped at 800×600).

use nativeview_app_scene::Size2f;

/// Maximum logical width (CSS px) permitted by Chromium/Firefox/Safari extension popups.
pub const EXTENSION_POPUP_MAX_WIDTH_PX: f32 = 800.0;
/// Maximum logical height (CSS px) permitted by Chromium/Firefox/Safari extension popups.
pub const EXTENSION_POPUP_MAX_HEIGHT_PX: f32 = 600.0;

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
