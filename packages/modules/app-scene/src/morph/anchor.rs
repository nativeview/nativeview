//! Live screen-coordinate anchor geometry ([`ScreenAnchorRect`]) bridging desktop tray / status
//! bar items into multi-monitor, notch/taskbar-clamped, and RTL-aware flyout & morph placement.

use core::mem::{offset_of, size_of};

use nativeview_interop::BarEdge;

use crate::spec::{DisplayInfo, ScreenRect};

/// Live screen-coordinate anchor rect carrying monitor work-area bounds, display scale, bar edge,
/// exactness, and RTL layout direction for cross-surface flyout & detent morph positioning.
///
/// Matches `nativeview_desktop_menu::ScreenAnchorRect` byte-for-byte (44-byte `#[repr(C)]` POD).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenAnchorRect {
    pub rect: ScreenRect,
    pub work_area: ScreenRect,
    pub scale_factor: f32,
    pub display_id: u32,
    pub bar_edge: BarEdge,
    pub is_exact: bool,
    pub is_rtl: bool,
    /// Explicit padding byte (always `0`) for canonical 44-byte C-ABI parity with `desktop-menu`.
    pub reserved: u8,
}

const _: () = {
    assert!(size_of::<ScreenAnchorRect>() == 44);
    assert!(offset_of!(ScreenAnchorRect, work_area) == 16);
    assert!(offset_of!(ScreenAnchorRect, scale_factor) == 32);
    assert!(offset_of!(ScreenAnchorRect, display_id) == 36);
    assert!(offset_of!(ScreenAnchorRect, bar_edge) == 40);
    assert!(offset_of!(ScreenAnchorRect, is_exact) == 41);
    assert!(offset_of!(ScreenAnchorRect, is_rtl) == 42);
    assert!(offset_of!(ScreenAnchorRect, reserved) == 43);
};

#[inline]
pub(super) fn sanitize_f(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

#[inline]
pub(super) fn sanitize_pos(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { fallback }
}

#[inline]
pub(super) fn sanitize_non_neg(v: f32) -> f32 {
    if v.is_finite() && v >= 0.0 { v } else { 0.0 }
}

impl ScreenAnchorRect {
    /// Builds a [`ScreenAnchorRect`] from explicit coordinates, monitor work area, scale, and flags.
    #[must_use]
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn from_raw(
        rect: ScreenRect,
        work_area: ScreenRect,
        scale_factor: f32,
        display_id: u32,
        bar_edge: BarEdge,
        is_exact: bool,
        is_rtl: bool,
    ) -> Self {
        Self {
            rect,
            work_area,
            scale_factor,
            display_id,
            bar_edge,
            is_exact,
            is_rtl,
            reserved: 0,
        }
        .sanitized()
    }

    /// Builds a [`ScreenAnchorRect`] from a Web DOM anchor element (`getBoundingClientRect`) and
    /// browser viewport dimensions (`window.innerWidth`, `window.innerHeight`, `devicePixelRatio`).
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
        Self::from_raw(
            ScreenRect::new(x, y, width, height),
            ScreenRect::new(0.0, 0.0, viewport_width, viewport_height),
            device_pixel_ratio,
            1,
            bar_edge,
            true,
            is_rtl,
        )
    }

    /// Resolves the hosting [`DisplayInfo`] for `rect` (supporting multi-monitor negative origins,
    /// macOS notch/menu-bar work areas, and Windows taskbars) into a [`ScreenAnchorRect`].
    #[must_use]
    pub fn resolve_from_displays(
        rect: ScreenRect,
        displays: &[DisplayInfo],
        bar_edge: BarEdge,
        is_exact: bool,
        is_rtl: bool,
    ) -> Self {
        let rx = sanitize_f(rect.x, 0.0);
        let ry = sanitize_f(rect.y, 0.0);
        let rw = sanitize_non_neg(rect.width);
        let rh = sanitize_non_neg(rect.height);
        let cx = rx + rw * 0.5;
        let cy = ry + rh * 0.5;
        let chosen = displays
            .iter()
            .find(|d| {
                cx >= d.bounds_x
                    && cx <= d.bounds_x + d.bounds_width
                    && cy >= d.bounds_y
                    && cy <= d.bounds_y + d.bounds_height
            })
            .or_else(|| displays.iter().find(|d| d.is_primary))
            .or_else(|| displays.first());
        match chosen {
            Some(d) => Self::from_raw(
                ScreenRect::new(rx, ry, rw, rh),
                ScreenRect::new(d.work_x, d.work_y, d.work_width, d.work_height),
                d.scale_factor,
                d.display_id,
                bar_edge,
                is_exact,
                is_rtl,
            ),
            None => Self::from_raw(
                ScreenRect::new(rx, ry, rw, rh),
                ScreenRect::new(0.0, 25.0, 1440.0, 875.0),
                1.0,
                0,
                bar_edge,
                is_exact,
                is_rtl,
            ),
        }
    }

    /// Returns a sanitized copy with guaranteed finite coordinates, positive work area and scale.
    #[must_use]
    #[inline]
    pub fn sanitized(self) -> Self {
        let wx = sanitize_f(self.work_area.x, 0.0);
        let wy = sanitize_f(self.work_area.y, 0.0);
        let ww = sanitize_pos(self.work_area.width, 1440.0);
        let wh = sanitize_pos(self.work_area.height, 900.0);
        let rw = sanitize_non_neg(self.rect.width);
        let rh = sanitize_non_neg(self.rect.height);
        let rx = sanitize_f(self.rect.x, wx + (ww - rw) * 0.5);
        let ry = sanitize_f(self.rect.y, wy);
        Self {
            rect: ScreenRect::new(rx, ry, rw, rh),
            work_area: ScreenRect::new(wx, wy, ww, wh),
            scale_factor: sanitize_pos(self.scale_factor, 1.0),
            display_id: self.display_id,
            bar_edge: self.bar_edge,
            is_exact: self.is_exact,
            is_rtl: self.is_rtl,
            reserved: 0,
        }
    }

    /// Mirrors the anchor horizontally inside its display work area and toggles `is_rtl`.
    #[must_use]
    #[inline]
    pub fn mirrored_rtl(self) -> Self {
        let mut s = self.sanitized();
        let right = s.work_area.x + s.work_area.width;
        s.rect.x = right - (s.rect.x - s.work_area.x) - s.rect.width;
        s.is_rtl = !s.is_rtl;
        s
    }
}
