//! Mode B (docked right/bottom, default) & Mode A (detached pop-out) layout geometry helpers.
//!
//! Keeps host split-surface math single-sourced across Skia desktop, Web DOM, and future native
//! hosts so the inspected app surface and isolated DevTools surface never overlap or leak nodes
//! into each other's `NodeStore`.

use nativeview_engine::LayoutRect;

/// Default logical width (in px) for a right-docked Mode B DevTools drawer.
pub const DEFAULT_DOCK_RIGHT_WIDTH: f32 = 420.0;
/// Default logical height (in px) for a bottom-docked Mode B DevTools drawer.
pub const DEFAULT_DOCK_BOTTOM_HEIGHT: f32 = 300.0;
/// Logical thickness (in px) of the resizable split divider between app and docked DevTools.
pub const DOCK_DIVIDER_THICKNESS: f32 = 4.0;
/// Minimum logical extent reserved for the inspected app viewport when docked.
pub const MIN_APP_EXTENT: f32 = 220.0;
/// Minimum logical extent reserved for the docked DevTools drawer.
pub const MIN_PANEL_EXTENT: f32 = 240.0;

/// Active presentation mode of the DevTools UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DevToolsDockMode {
    /// Mode B (default): docked on the right side of the app window.
    #[default]
    Right,
    /// Mode B: docked along the bottom edge of the app window.
    Bottom,
    /// Mode A: detached pop-out OS window or standalone browser tab/popup.
    Detached,
}

impl DevToolsDockMode {
    /// Parses a CLI / URL dock mode string (`"right"`, `"bottom"`, `"detached"` / `"popout"`).
    pub fn parse(raw: &str) -> Option<Self> {
        const NAMES: [(&str, DevToolsDockMode); 10] = [
            ("right", DevToolsDockMode::Right),
            ("dock", DevToolsDockMode::Right),
            ("docked", DevToolsDockMode::Right),
            ("b", DevToolsDockMode::Right),
            ("bottom", DevToolsDockMode::Bottom),
            ("detached", DevToolsDockMode::Detached),
            ("popout", DevToolsDockMode::Detached),
            ("pop-out", DevToolsDockMode::Detached),
            ("window", DevToolsDockMode::Detached),
            ("a", DevToolsDockMode::Detached),
        ];
        nativeview_abi::lookup_ignore_ascii_case(&NAMES, raw.trim())
    }

    /// Canonical lowercase name of this dock mode.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Detached => "detached",
        }
    }

    /// Returns `true` when DevTools renders inside the same host window as the inspected app.
    #[inline]
    pub const fn is_docked(self) -> bool {
        !matches!(self, Self::Detached)
    }
}

/// Partitioned logical rectangles for a host window hosting both an inspected app and a Mode B
/// docked DevTools surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockSplitRects {
    /// Logical viewport rectangle assigned to the inspected app surface.
    pub app: LayoutRect,
    /// Logical divider hit-rect between app and DevTools (`None` when detached).
    pub divider: Option<LayoutRect>,
    /// Logical viewport rectangle assigned to the isolated DevTools surface (`None` when detached).
    pub panel: Option<LayoutRect>,
}

impl DockSplitRects {
    /// Computes clamped split rectangles for a host window of `(window_w, window_h)` logical px.
    pub fn compute(
        window_w: f32,
        window_h: f32,
        mode: DevToolsDockMode,
        requested_panel_extent: f32,
    ) -> Self {
        let w = window_w.max(1.0);
        let h = window_h.max(1.0);
        match mode {
            DevToolsDockMode::Detached => Self {
                app: LayoutRect {
                    x: 0.0,
                    y: 0.0,
                    width: w,
                    height: h,
                },
                divider: None,
                panel: None,
            },
            DevToolsDockMode::Right => {
                let div = DOCK_DIVIDER_THICKNESS.min((w * 0.05).max(1.0));
                let avail = (w - div).max(2.0);
                let max_panel = (avail - MIN_APP_EXTENT).max(avail * 0.45);
                let min_panel = MIN_PANEL_EXTENT.min(max_panel);
                let panel_w = requested_panel_extent.clamp(min_panel, max_panel).round();
                let app_w = (w - div - panel_w).max(1.0);
                Self {
                    app: LayoutRect {
                        x: 0.0,
                        y: 0.0,
                        width: app_w,
                        height: h,
                    },
                    divider: Some(LayoutRect {
                        x: app_w,
                        y: 0.0,
                        width: div,
                        height: h,
                    }),
                    panel: Some(LayoutRect {
                        x: app_w + div,
                        y: 0.0,
                        width: (w - app_w - div).max(1.0),
                        height: h,
                    }),
                }
            }
            DevToolsDockMode::Bottom => {
                let div = DOCK_DIVIDER_THICKNESS.min((h * 0.05).max(1.0));
                let avail = (h - div).max(2.0);
                let max_panel = (avail - MIN_APP_EXTENT).max(avail * 0.45);
                let min_panel = MIN_PANEL_EXTENT.min(max_panel);
                let panel_h = requested_panel_extent.clamp(min_panel, max_panel).round();
                let app_h = (h - div - panel_h).max(1.0);
                Self {
                    app: LayoutRect {
                        x: 0.0,
                        y: 0.0,
                        width: w,
                        height: app_h,
                    },
                    divider: Some(LayoutRect {
                        x: 0.0,
                        y: app_h,
                        width: w,
                        height: div,
                    }),
                    panel: Some(LayoutRect {
                        x: 0.0,
                        y: app_h + div,
                        width: w,
                        height: (h - app_h - div).max(1.0),
                    }),
                }
            }
        }
    }

    /// Returns `true` if logical point `(x, y)` lies inside `rect`.
    #[inline]
    pub fn contains(rect: LayoutRect, x: f32, y: f32) -> bool {
        x >= rect.x && y >= rect.y && x < rect.x + rect.width && y < rect.y + rect.height
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_split_clamps_right_bottom_and_detached() {
        let right = DockSplitRects::compute(1200.0, 800.0, DevToolsDockMode::Right, 420.0);
        assert_eq!(right.app.width, 776.0);
        assert_eq!(right.divider.unwrap().x, 776.0);
        assert_eq!(right.panel.unwrap().x, 780.0);
        assert_eq!(right.panel.unwrap().width, 420.0);

        let bottom = DockSplitRects::compute(1000.0, 700.0, DevToolsDockMode::Bottom, 300.0);
        assert_eq!(bottom.app.height, 396.0);
        assert_eq!(bottom.panel.unwrap().y, 400.0);
        assert_eq!(bottom.panel.unwrap().height, 300.0);

        let detached = DockSplitRects::compute(1000.0, 700.0, DevToolsDockMode::Detached, 420.0);
        assert_eq!(detached.app.width, 1000.0);
        assert!(detached.panel.is_none());
        assert!(detached.divider.is_none());
    }
}
