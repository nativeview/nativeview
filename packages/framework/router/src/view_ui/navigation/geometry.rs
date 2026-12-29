//! Logical drawer placement and physical transforms.

use crate::{EdgeSwipeConfig, SplitColumnWidths, TabBarAdaptation};

/// Which surface moves as a drawer opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawerType {
    /// The panel covers stationary content.
    #[default]
    Front,
    /// The content moves aside, revealing a stationary panel.
    Back,
    /// The panel and content move together.
    Slide,
    /// A docked column with no scrim or dismissal.
    Permanent,
}

/// Logical side of a drawer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawerEdge {
    /// Left in LTR, right in RTL.
    #[default]
    Leading,
    /// Right in LTR, left in RTL.
    Trailing,
}

/// Drawer size, placement and gesture policy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawerConfig {
    /// Presentation on compact windows.
    pub drawer_type: DrawerType,
    /// Logical side.
    pub edge: DrawerEdge,
    /// Requested panel width in logical pixels.
    pub drawer_width_px: f32,
    /// Dock at and above this width. A configured permanent drawer collapses to Front below it.
    pub permanent_breakpoint_px: Option<f32>,
    /// Activation band, motion and scrim settings.
    pub swipe: EdgeSwipeConfig,
}

impl Default for DrawerConfig {
    fn default() -> Self {
        Self {
            drawer_type: DrawerType::Front,
            edge: DrawerEdge::Leading,
            drawer_width_px: SplitColumnWidths::default().sidebar_ideal,
            permanent_breakpoint_px: None,
            swipe: EdgeSwipeConfig::default(),
        }
    }
}

/// Physical coordinates relative to the containing window or pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawerGeometry {
    /// Effective presentation after adaptation.
    pub kind: DrawerType,
    /// Resolved physical edge.
    pub right: bool,
    /// Measured panel width.
    pub width: f32,
    /// Left edge of the drawer.
    pub panel_x: f32,
    /// Left edge of the main content.
    pub content_x: f32,
    /// Width of the main content.
    pub content_width: f32,
    /// Live opacity of the dimming layer.
    pub scrim_alpha: f32,
}

impl DrawerConfig {
    /// Resolve against the actual container. A missing measurement cannot start a drag.
    pub fn geometry(self, viewport: f32, progress: f32, rtl: bool) -> DrawerGeometry {
        let viewport = if viewport.is_finite() {
            viewport.max(0.)
        } else {
            0.
        };
        let requested = self.drawer_width_px;
        let width = if requested.is_finite() && requested > 0. {
            requested.min(viewport)
        } else {
            SplitColumnWidths::default().sidebar_ideal.min(viewport)
        };
        let kind = match self.permanent_breakpoint_px {
            Some(breakpoint_px)
                if (TabBarAdaptation::SidebarAdaptable { breakpoint_px }).is_sidebar(viewport) =>
            {
                DrawerType::Permanent
            }
            Some(_) if self.drawer_type == DrawerType::Permanent => DrawerType::Front,
            _ => self.drawer_type,
        };
        let right = (self.edge == DrawerEdge::Trailing) ^ rtl;
        let sign = if right { -1. } else { 1. };
        let permanent = kind == DrawerType::Permanent;
        let p = if permanent {
            1.
        } else {
            crate::gesture::clamp_unit(progress)
        };
        let anchor = if right { viewport - width } else { 0. };
        let panel_x = if kind == DrawerType::Back {
            anchor
        } else {
            anchor - sign * width * (1. - p)
        };
        let content_x = match kind {
            DrawerType::Permanent if right => 0.,
            DrawerType::Front => 0.,
            _ => sign * width * p,
        };
        DrawerGeometry {
            kind,
            right,
            width,
            panel_x,
            content_x,
            content_width: if permanent {
                viewport - width
            } else {
                viewport
            },
            scrim_alpha: if permanent {
                0.
            } else {
                p * crate::gesture::clamp_unit(self.swipe.scrim_max_alpha)
            },
        }
    }
}
