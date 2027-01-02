//! Live screen-coordinate anchor geometry ([`ScreenAnchorRect`]) bridging desktop tray / status
//! bar items into multi-monitor, notch/taskbar-clamped, and RTL-aware flyout & morph placement.

use nativeview_abi::num::{finite_non_neg_f32, finite_or_f32, positive_or_f32};
use nativeview_interop::BarEdge;

use crate::spec::{DisplayInfo, ScreenRect};

/// Live screen-coordinate anchor rect carrying monitor work-area bounds, display scale, bar edge,
/// exactness, and RTL layout direction for cross-surface flyout & detent morph positioning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenAnchorRect {
    pub rect: ScreenRect,
    pub work_area: ScreenRect,
    pub scale_factor: f32,
    pub display_id: u32,
    pub bar_edge: BarEdge,
    pub is_exact: bool,
    pub is_rtl: bool,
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
        let rx = finite_or_f32(rect.x, 0.0);
        let ry = finite_or_f32(rect.y, 0.0);
        let rw = finite_non_neg_f32(rect.width);
        let rh = finite_non_neg_f32(rect.height);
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
        let wx = finite_or_f32(self.work_area.x, 0.0);
        let wy = finite_or_f32(self.work_area.y, 0.0);
        let ww = positive_or_f32(self.work_area.width, 1440.0);
        let wh = positive_or_f32(self.work_area.height, 900.0);
        let rw = finite_non_neg_f32(self.rect.width);
        let rh = finite_non_neg_f32(self.rect.height);
        let rx = finite_or_f32(self.rect.x, wx + (ww - rw) * 0.5);
        let ry = finite_or_f32(self.rect.y, wy);
        Self {
            rect: ScreenRect::new(rx, ry, rw, rh),
            work_area: ScreenRect::new(wx, wy, ww, wh),
            scale_factor: positive_or_f32(self.scale_factor, 1.0),
            display_id: self.display_id,
            bar_edge: self.bar_edge,
            is_exact: self.is_exact,
            is_rtl: self.is_rtl,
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
