//! Zero-allocation dock target geometry ([`SheetDockRect`]) and closed-form morph frame
//! computation ([`SheetMorphFrame`]) for dockable sheets.
//!
//! When a sheet is configured as dockable, dragging past the dismiss threshold or invoking
//! [`SheetState::dock`] transitions `progress` smoothly toward `0.0` while morphing the sheet's
//! outer box, continuous squircle corners, and header/dock-preview cross-fade opacities directly
//! into the docked anchor rectangle instead of sliding off-screen.

use nativeview_physics::SpringState;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::Side;

use super::edge::MIN_SHEET_EXTENT_PX;
use super::state::{AxisLock, EPS, SheetLifecycleState, SheetState};

/// How a sheet transitions when opening from `progress == 0.0` or closing to `progress == 0.0`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SheetCloseKind {
    /// Slides on/off the anchored viewport edge (standard sheet dismiss/open).
    #[default]
    Edge = 0,
    /// Morphs from/into the docked anchor rectangle ([`SheetDockRect`]).
    Dock = 1,
}

/// Viewport-space rectangle and corner radius describing a sheet's open or docked resting bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetDockRect {
    /// Left edge in logical viewport pixels.
    pub x: f32,
    /// Top edge in logical viewport pixels.
    pub y: f32,
    /// Width in logical viewport pixels.
    pub width: f32,
    /// Height in logical viewport pixels.
    pub height: f32,
    /// Continuous corner radius in logical pixels (all four corners when docked; the two inner
    /// viewport-facing corners when open against a screen edge).
    pub corner_radius: f32,
}

impl SheetDockRect {
    /// Creates a new [`SheetDockRect`], sanitizing non-finite or negative dimensions.
    #[inline]
    pub fn new(x: f32, y: f32, width: f32, height: f32, corner_radius: f32) -> Self {
        Self {
            x: if x.is_finite() { x } else { 0.0 },
            y: if y.is_finite() { y } else { 0.0 },
            width: if width.is_finite() {
                width.max(0.0)
            } else {
                0.0
            },
            height: if height.is_finite() {
                height.max(0.0)
            } else {
                0.0
            },
            corner_radius: if corner_radius.is_finite() {
                corner_radius.max(0.0)
            } else {
                0.0
            },
        }
    }

    /// Computes the canonical open edge-anchored sheet rectangle inside `(viewport_w, viewport_h)`.
    #[inline]
    pub fn for_open_edge(
        side: Side,
        viewport_w: f32,
        viewport_h: f32,
        extent_px: f32,
        corner_radius: f32,
    ) -> Self {
        Self::for_open_floating_edge(side, viewport_w, viewport_h, extent_px, 0.0, corner_radius)
    }

    /// Computes the canonical open floating edge-anchored sheet rectangle inside
    /// `(viewport_w, viewport_h)`, inset by `inset_px` on the three anchored viewport edges.
    #[inline]
    pub fn for_open_floating_edge(
        side: Side,
        viewport_w: f32,
        viewport_h: f32,
        extent_px: f32,
        inset_px: f32,
        corner_radius: f32,
    ) -> Self {
        let vw = if viewport_w.is_finite() {
            viewport_w.max(1.0)
        } else {
            1200.0
        };
        let vh = if viewport_h.is_finite() {
            viewport_h.max(1.0)
        } else {
            800.0
        };
        let ext = if extent_px.is_finite() {
            extent_px.max(1.0)
        } else {
            400.0
        };
        let inset = if inset_px.is_finite() {
            inset_px.max(0.0)
        } else {
            0.0
        };
        match side {
            Side::Bottom => {
                let w = (vw - 2.0 * inset).max(1.0);
                let h = ext.min((vh - inset).max(1.0));
                let x = inset.min((vw - w) * 0.5).max(0.0);
                let y = (vh - inset - h).max(0.0);
                Self::new(x, y, w, h, corner_radius)
            }
            Side::Top => {
                let w = (vw - 2.0 * inset).max(1.0);
                let h = ext.min((vh - inset).max(1.0));
                let x = inset.min((vw - w) * 0.5).max(0.0);
                let y = inset.min((vh - h).max(0.0));
                Self::new(x, y, w, h, corner_radius)
            }
            Side::Left => {
                let h = (vh - 2.0 * inset).max(1.0);
                let w = ext.min((vw - inset).max(1.0));
                let x = inset.min((vw - w).max(0.0));
                let y = inset.min((vh - h) * 0.5).max(0.0);
                Self::new(x, y, w, h, corner_radius)
            }
            Side::Right => {
                let h = (vh - 2.0 * inset).max(1.0);
                let w = ext.min((vw - inset).max(1.0));
                let x = (vw - inset - w).max(0.0);
                let y = inset.min((vh - h) * 0.5).max(0.0);
                Self::new(x, y, w, h, corner_radius)
            }
        }
    }

    /// Returns `true` when this rectangle has strictly positive width and height.
    #[inline]
    pub fn is_valid(&self) -> bool {
        self.width > 0.5 && self.height > 0.5
    }
}

/// Interpolated geometry, per-corner squircle radii, and cross-fade opacities for one frame of a
/// dockable sheet morph. Pure value type; zero heap allocations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetMorphFrame {
    /// `true` while geometry is actively morphing between the dock target and open sheet (`0 < p < 1`).
    pub morphing: bool,
    /// `true` while the real docked anchor view should stay visually hidden (sheet is open or in flight).
    pub hide_dock_source: bool,
    /// Left origin in viewport logical pixels.
    pub x: f32,
    /// Top origin in viewport logical pixels.
    pub y: f32,
    /// Outer panel width in viewport logical pixels.
    pub width: f32,
    /// Outer panel height in viewport logical pixels.
    pub height: f32,
    /// Continuous squircle corner radii in clockwise order: `[top_left, top_right, bottom_right, bottom_left]`.
    pub corner_radii: [f32; 4],
    /// Outer panel opacity (`0.0..=1.0`; fades with `progress` under reduced motion).
    pub panel_opacity: f32,
    /// Opacity of the full sheet chrome/content (`0.0` near dock -> `1.0` once open).
    pub content_opacity: f32,
    /// Opacity of the docked-bar preview overlay (`1.0` at dock -> `0.0` mid-flight).
    pub dock_preview_opacity: f32,
}

use nativeview_abi::lerp_f32 as lerp;

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn open_edge_radii(side: Side, r: f32) -> [f32; 4] {
    match side {
        Side::Bottom => [r, r, 0.0, 0.0],
        Side::Top => [0.0, 0.0, r, r],
        Side::Left => [0.0, r, r, 0.0],
        Side::Right => [r, 0.0, 0.0, r],
    }
}

/// Computes the dock anchor's 4 corner radii: when the dock sits flush against a flush sheet's
/// anchored viewport edge (like a bottom-anchored Mail docked sheet lip), its outer edge corners
/// stay `0.0` so morphing never pops unwanted bottom rounding; floating pills and floating
/// concentric sheets keep all 4 rounded corners.
#[inline]
fn dock_edge_radii(
    side: Side,
    open: SheetDockRect,
    dock: SheetDockRect,
    open_radii: [f32; 4],
) -> [f32; 4] {
    const EDGE_TOL: f32 = 2.0;
    let r = dock.corner_radius;
    let open_outer_flush = match side {
        Side::Bottom => open_radii[2] <= EPS && open_radii[3] <= EPS,
        Side::Top => open_radii[0] <= EPS && open_radii[1] <= EPS,
        Side::Left => open_radii[0] <= EPS && open_radii[3] <= EPS,
        Side::Right => open_radii[1] <= EPS && open_radii[2] <= EPS,
    };
    let flush = open_outer_flush
        && match side {
            Side::Bottom => dock.y + dock.height >= open.y + open.height - EDGE_TOL,
            Side::Top => dock.y <= open.y + EDGE_TOL,
            Side::Left => dock.x <= open.x + EDGE_TOL,
            Side::Right => dock.x + dock.width >= open.x + open.width - EDGE_TOL,
        };
    if flush {
        open_edge_radii(side, r)
    } else {
        [r, r, r, r]
    }
}

impl SheetState {
    /// Configures whether dragging/flicking past the dismiss threshold docks the sheet into a
    /// target dock rectangle instead of dismissing off-screen.
    #[inline]
    pub fn with_dockable(mut self, dockable: bool) -> Self {
        self.config.dockable = dockable;
        self
    }

    /// Updates whether this sheet is dockable.
    #[inline]
    pub fn set_dockable(&mut self, dockable: bool) {
        self.config.dockable = dockable;
    }

    /// Returns `true` when dragging past the dismiss threshold docks the sheet.
    #[inline]
    pub const fn is_dockable(&self) -> bool {
        self.config.dockable
    }

    /// Returns `true` when the sheet is currently settled in its docked resting state.
    #[inline]
    pub const fn is_docked(&self) -> bool {
        self.docked && !self.open && matches!(self.lifecycle, SheetLifecycleState::Closed)
    }

    /// Returns whether the current open/close transition targets the viewport edge or dock rect.
    #[inline]
    pub const fn transition_kind(&self) -> SheetCloseKind {
        self.transition_kind
    }

    /// Updates the measured dock anchor extent along the sheet's edge axis (e.g. docked lip height
    /// for a bottom sheet) so interactive drags between docked and open track 1:1 with the pointer.
    #[inline]
    pub fn set_dock_extent_px(&mut self, extent_px: f32) {
        self.dock_extent_px = if extent_px.is_finite() && extent_px > 0.0 {
            extent_px
        } else {
            0.0
        };
    }

    /// Travel distance in logical pixels between `progress == 0.0` (docked) and `progress == 1.0`
    /// (open at lowest detent). Equals `min_extent_px - dock_extent_px` when a valid dock extent
    /// is set, falling back to `min_extent_px`.
    #[inline]
    pub(super) fn dock_travel_px(&self) -> f32 {
        let min_px = self.min_extent_px();
        if self.dock_extent_px > 0.5 && self.dock_extent_px < min_px - MIN_SHEET_EXTENT_PX {
            min_px - self.dock_extent_px
        } else {
            min_px.max(MIN_SHEET_EXTENT_PX)
        }
    }

    /// Begins an interactive 1:1 drag gesture originating from the docked anchor (e.g. pulling up
    /// on a bottom `SheetDock` lip). If the sheet is already mid-dock (`Closing`), catches it at
    /// its exact live progress without jumping.
    pub fn begin_drag_from_dock(&mut self, index: usize) {
        let idx = index.min(self.detent_count().saturating_sub(1));
        self.set_active_index(idx);
        let start_p = if self.is_mounted() {
            self.progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let target_px = if self.detent_count() == 1 {
            self.detent_px(idx)
        } else {
            self.min_extent_px()
        };
        self.open = true;
        self.docked = false;
        self.transition_kind = SheetCloseKind::Dock;
        self.dragging = true;
        self.pending_drag = false;
        self.lifecycle = SheetLifecycleState::Dragging;
        self.extent_px = target_px;
        self.extent_spring = SpringState::settled(target_px);
        self.progress = start_p;
        self.progress_spring = SpringState::settled(start_p);
        self.slide_offset_px = 0.0;
        self.overscroll_spring = SpringState::settled(0.0);
        self.drag_start_extent_px = target_px;
        self.drag_start_progress = start_p;
        self.drag_start_slide_offset_px = 0.0;
        self.drag_from_handle = true;
        self.axis_lock = AxisLock::SheetAxis;
    }

    /// Opens the sheet directly from its docked target rectangle, morphing `progress` from
    /// `0.0 -> 1.0` when `animate` is `true` (or settling open immediately when `false`).
    pub fn open_from_dock(&mut self, index: usize, animate: bool) {
        self.transition_kind = SheetCloseKind::Dock;
        self.docked = false;
        self.open_at_with_kind(index, animate, SheetCloseKind::Dock);
    }

    /// Minimizes the sheet into its dock target rectangle, springing `progress` from current value
    /// to `0.0` with exact release velocity when `animate` is `true`.
    pub fn dock(&mut self, animate: bool, release_velocity_px_s: f32) {
        self.finish_collapse(true, SheetCloseKind::Dock, animate, release_velocity_px_s);
    }

    /// Evaluates the interpolated [`SheetMorphFrame`] between `dock_rect` (`progress == 0.0`) and
    /// `open_rect` (`progress == 1.0`). Returns `None` when the current transition is a standard
    /// edge slide (`SheetCloseKind::Edge`) or `dock_rect` is invalid.
    ///
    /// Allocation-free; safe to call every frame at 120 Hz.
    #[inline]
    pub fn morph_frame(
        &self,
        direction: LayoutDirection,
        open_rect: SheetDockRect,
        dock_rect: SheetDockRect,
    ) -> Option<SheetMorphFrame> {
        let side = self.config.edge.resolve(direction);
        self.morph_frame_with_open_radii(
            direction,
            open_rect,
            dock_rect,
            open_edge_radii(side, open_rect.corner_radius),
        )
    }

    /// Evaluates the interpolated [`SheetMorphFrame`] between `dock_rect` (`progress == 0.0`) and
    /// `open_rect` (`progress == 1.0`) using explicit per-corner `[TL, TR, BR, BL]` open radii
    /// (for example, concentric radii resolved via [`super::geometry::resolve_sheet_corners`]).
    ///
    /// Returns `None` when the current transition is a standard edge slide (`SheetCloseKind::Edge`)
    /// or either rectangle is invalid. Allocation-free; safe to call every frame at 120 Hz.
    pub fn morph_frame_with_open_radii(
        &self,
        direction: LayoutDirection,
        open_rect: SheetDockRect,
        dock_rect: SheetDockRect,
        open_radii: [f32; 4],
    ) -> Option<SheetMorphFrame> {
        if self.transition_kind != SheetCloseKind::Dock
            || !dock_rect.is_valid()
            || !open_rect.is_valid()
        {
            return None;
        }
        let side = self.config.edge.resolve(direction);
        let t = self.progress.clamp(0.0, 1.0);
        let hide_dock_source = self.is_mounted();
        let open_r = [
            if open_radii[0].is_finite() {
                open_radii[0].max(0.0)
            } else {
                0.0
            },
            if open_radii[1].is_finite() {
                open_radii[1].max(0.0)
            } else {
                0.0
            },
            if open_radii[2].is_finite() {
                open_radii[2].max(0.0)
            } else {
                0.0
            },
            if open_radii[3].is_finite() {
                open_radii[3].max(0.0)
            } else {
                0.0
            },
        ];

        if self.reduced_motion {
            return Some(SheetMorphFrame {
                morphing: false,
                hide_dock_source,
                x: open_rect.x,
                y: open_rect.y,
                width: open_rect.width,
                height: open_rect.height,
                corner_radii: open_r,
                panel_opacity: t,
                content_opacity: 1.0,
                dock_preview_opacity: 0.0,
            });
        }

        let (over_x, over_y) = self
            .config
            .edge
            .dismiss_offset_to_xy(direction, self.slide_offset_px);
        let x = lerp(dock_rect.x, open_rect.x, t) + over_x;
        let y = lerp(dock_rect.y, open_rect.y, t) + over_y;
        let width = lerp(dock_rect.width, open_rect.width, t).max(1.0);
        let height = lerp(dock_rect.height, open_rect.height, t).max(1.0);

        let dock_r = dock_edge_radii(side, open_rect, dock_rect, open_r);
        let corner_radii = [
            lerp(dock_r[0], open_r[0], t),
            lerp(dock_r[1], open_r[1], t),
            lerp(dock_r[2], open_r[2], t),
            lerp(dock_r[3], open_r[3], t),
        ];

        // Cross-fade curves matching Mail's docked sheet transition:
        // dock preview fades cleanly over 6% -> 52% while sheet content fades in over 32% -> 80%,
        // paired with identical 36px grabber geometry so there is zero double-grabber ghosting.
        let content_opacity = smoothstep(0.32, 0.80, t);
        let dock_preview_opacity = 1.0 - smoothstep(0.06, 0.52, t);
        let panel_opacity = if self.lifecycle == SheetLifecycleState::Closed {
            0.0
        } else {
            1.0
        };
        let morphing = t < 1.0 - EPS;

        Some(SheetMorphFrame {
            morphing,
            hide_dock_source,
            x,
            y,
            width,
            height,
            corner_radii,
            panel_opacity,
            content_opacity,
            dock_preview_opacity,
        })
    }
}
