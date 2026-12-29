//! Cross-surface screen-coordinate anchor bridge exposing live `NSStatusItem` / tray icon
//! geometry together with display scale and monitor work-area bounds for `app-scene` flyouts
//! and multi-detent menu-bar morphs.

use core::mem::{offset_of, size_of};

use nativeview_abi::NvModStatus;

use crate::{BarEdge, DesktopMenuBackend, TrayAnchorRect};

/// Live screen-coordinate anchor rectangle for a desktop status item / tray icon, carrying
/// display scale, monitor work-area bounds, bar edge, exactness, and RTL layout direction.
///
/// Matches `nativeview_app_scene::ScreenAnchorRect` byte-for-byte (44-byte `#[repr(C)]` POD).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenAnchorRect {
    /// Left edge of the anchor in logical screen coordinates.
    pub x: f32,
    /// Top edge of the anchor in logical screen coordinates.
    pub y: f32,
    /// Logical width of the anchor.
    pub width: f32,
    /// Logical height of the anchor.
    pub height: f32,
    /// Left edge of the hosting display's usable work area (excluding menu bar / dock / taskbar).
    pub work_x: f32,
    /// Top edge of the hosting display's usable work area.
    pub work_y: f32,
    /// Width of the hosting display's usable work area.
    pub work_width: f32,
    /// Height of the hosting display's usable work area.
    pub work_height: f32,
    /// Display backing scale factor (e.g. `2.0` on Retina).
    pub scale_factor: f32,
    /// Identifier of the display hosting the anchor.
    pub display_id: u32,
    /// Screen edge where the menu bar / taskbar holding the icon sits.
    pub bar_edge: BarEdge,
    /// `true` when the OS reported an exact screen rect (`false` on Wayland approximate fallback).
    pub is_exact: bool,
    /// `true` when the active user interface layout direction is right-to-left.
    pub is_rtl: bool,
    /// Explicit padding byte (always `0`) for canonical 44-byte C-ABI parity with `app-scene`.
    pub reserved: u8,
}

const _: () = {
    assert!(size_of::<ScreenAnchorRect>() == 44);
    assert!(offset_of!(ScreenAnchorRect, work_x) == 16);
    assert!(offset_of!(ScreenAnchorRect, scale_factor) == 32);
    assert!(offset_of!(ScreenAnchorRect, display_id) == 36);
    assert!(offset_of!(ScreenAnchorRect, bar_edge) == 40);
    assert!(offset_of!(ScreenAnchorRect, is_exact) == 41);
    assert!(offset_of!(ScreenAnchorRect, is_rtl) == 42);
    assert!(offset_of!(ScreenAnchorRect, reserved) == 43);
};

#[inline]
fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

#[inline]
fn positive_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { fallback }
}

#[inline]
fn non_neg_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v >= 0.0 { v } else { fallback }
}

impl ScreenAnchorRect {
    /// Constructs a sanitized [`ScreenAnchorRect`] from a [`TrayAnchorRect`] and its monitor's
    /// usable work area `(work_x, work_y, work_width, work_height)` plus RTL layout flag.
    #[must_use]
    #[inline]
    pub fn from_tray_anchor(
        anchor: TrayAnchorRect,
        work_area: (f32, f32, f32, f32),
        is_rtl: bool,
    ) -> Self {
        Self {
            x: anchor.x,
            y: anchor.y,
            width: anchor.width,
            height: anchor.height,
            work_x: work_area.0,
            work_y: work_area.1,
            work_width: work_area.2,
            work_height: work_area.3,
            scale_factor: anchor.scale_factor,
            display_id: anchor.display_id,
            bar_edge: anchor.bar_edge,
            is_exact: anchor.is_exact,
            is_rtl,
            reserved: 0,
        }
        .sanitized()
    }

    /// Constructs a [`ScreenAnchorRect`] from a Web DOM anchor element (`getBoundingClientRect`)
    /// and viewport dimensions (`window.innerWidth`, `window.innerHeight`, `devicePixelRatio`).
    #[must_use]
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn from_dom_viewport(
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        viewport_width: f32,
        viewport_height: f32,
        device_pixel_ratio: f32,
        is_rtl: bool,
    ) -> Self {
        let bar_edge = if y <= viewport_height * 0.25 {
            BarEdge::Top
        } else if y + height >= viewport_height * 0.75 {
            BarEdge::Bottom
        } else {
            BarEdge::Unknown
        };
        Self {
            x,
            y,
            width,
            height,
            work_x: 0.0,
            work_y: 0.0,
            work_width: viewport_width,
            work_height: viewport_height,
            scale_factor: device_pixel_ratio,
            display_id: 1,
            bar_edge,
            is_exact: true,
            is_rtl,
            reserved: 0,
        }
        .sanitized()
    }

    /// Returns a copy with all coordinates, dimensions, and scale factor guaranteed finite and
    /// valid (`work_width > 0`, `work_height > 0`, `scale_factor > 0`, `width >= 0`, `height >= 0`).
    #[must_use]
    #[inline]
    pub fn sanitized(self) -> Self {
        let work_x = finite_or(self.work_x, 0.0);
        let work_y = finite_or(self.work_y, 0.0);
        let work_width = positive_or(self.work_width, 1440.0);
        let work_height = positive_or(self.work_height, 900.0);
        let width = non_neg_or(self.width, 0.0);
        let height = non_neg_or(self.height, 0.0);
        let x = finite_or(self.x, work_x + (work_width - width) * 0.5);
        let y = finite_or(self.y, work_y);
        let scale_factor = positive_or(self.scale_factor, 1.0);
        Self {
            x,
            y,
            width,
            height,
            work_x,
            work_y,
            work_width,
            work_height,
            scale_factor,
            display_id: self.display_id,
            bar_edge: self.bar_edge,
            is_exact: self.is_exact,
            is_rtl: self.is_rtl,
            reserved: 0,
        }
    }

    /// Center point `(cx, cy)` of the anchor in logical screen coordinates.
    #[must_use]
    #[inline]
    pub fn center(self) -> (f32, f32) {
        let s = self.sanitized();
        (s.x + s.width * 0.5, s.y + s.height * 0.5)
    }

    /// Returns a copy with the anchor horizontally mirrored inside `[work_x, work_x + work_width]`
    /// and its `is_rtl` flag toggled, preserving exact distance from the opposite screen edge.
    #[must_use]
    #[inline]
    pub fn mirrored_rtl(self) -> Self {
        let mut s = self.sanitized();
        let right = s.work_x + s.work_width;
        s.x = right - (s.x - s.work_x) - s.width;
        s.is_rtl = !s.is_rtl;
        s
    }

    /// Clamps the anchor's X span horizontally into `[work_x, work_x + work_width]` while keeping
    /// its bar-edge Y coordinate intact (so top menu-bar / bottom taskbar anchors remain flush
    /// with their OS bar).
    #[must_use]
    #[inline]
    pub fn clamped_to_work_area(self) -> Self {
        let mut s = self.sanitized();
        let max_x = (s.work_x + s.work_width - s.width).max(s.work_x);
        s.x = s.x.clamp(s.work_x, max_x);
        if matches!(s.bar_edge, BarEdge::Left | BarEdge::Right | BarEdge::Unknown) {
            let max_y = (s.work_y + s.work_height - s.height).max(s.work_y);
            s.y = s.y.clamp(s.work_y, max_y);
        }
        s
    }
}

/// Queries `backend` for `tray_id`'s live screen anchor and enriches it with the hosting
/// monitor's usable work area and RTL direction.
pub fn resolve_screen_anchor(
    backend: &dyn DesktopMenuBackend,
    tray_id: u32,
    work_area: (f32, f32, f32, f32),
    is_rtl: bool,
) -> Result<Option<ScreenAnchorRect>, NvModStatus> {
    let maybe = backend.get_tray_anchor_rect(tray_id)?;
    Ok(maybe.map(|anchor| ScreenAnchorRect::from_tray_anchor(anchor, work_area, is_rtl)))
}
