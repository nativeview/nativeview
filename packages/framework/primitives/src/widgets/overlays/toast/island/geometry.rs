//! Hardware cutout-aware collapsed/expanded geometry resolution and frame types for Island Toasts.

use nativeview_abi::{DisplayCutout, DisplayCutoutKind};
use nativeview_interop::SafeAreaInsets;

/// Margin around hardware punch-holes / side cutouts when avoiding collisions (logical pt).
pub const CUTOUT_AVOIDANCE_MARGIN_PT: f32 = 8.0;
/// Upward swipe distance threshold that commits dismissal (logical pt).
pub const SWIPE_DISMISS_DISTANCE_PT: f32 = 24.0;
/// Upward fling velocity threshold that commits dismissal (logical pt/s).
pub const SWIPE_DISMISS_VELOCITY_PT_S: f32 = 320.0;
/// Downward reversal velocity threshold (logical pt/s) that cancels distance-based swipe-up
/// dismissal when the user pulls the island toast sharply back downward before releasing.
pub const SWIPE_REVERSAL_VELOCITY_PT_S: f32 = 180.0;
/// Minimum horizontal viewport margin on each side of the expanded toast (logical pt).
pub const VIEWPORT_SIDE_MARGIN_PT: f32 = 12.0;

/// How an Island Toast anchors itself relative to the active [`DisplayCutout`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum IslandToastAnchor {
    /// Engulfs and morphs directly out of a top Dynamic Island pill.
    DynamicIsland = 0,
    /// Emerges from and drops cleanly below a top camera notch (iPhone / MacBook Pro).
    TopNotch = 1,
    /// Top-center floating capsule shifted cleanly clear of punch-hole / off-center cutouts.
    FloatingAvoidingCutout = 2,
    /// Standard top-center floating capsule respecting safe-area insets (no hardware cutout).
    #[default]
    FloatingTopCenter = 3,
}

impl IslandToastAnchor {
    /// Stable lowercase identifier for `data-anchor` attributes and tests.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DynamicIsland => "dynamic-island",
            Self::TopNotch => "top-notch",
            Self::FloatingAvoidingCutout => "floating-avoiding-cutout",
            Self::FloatingTopCenter => "floating-top-center",
        }
    }
}

/// Lifecycle phase of an [`super::IslandToastPhysics`] controller.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum IslandToastPhase {
    /// Unmounted and settled at rest.
    #[default]
    Hidden = 0,
    /// Springing open (or retargeting mid-flight) toward the active toast's expanded geometry.
    Expanding = 1,
    /// Settled at the expanded toast geometry.
    Open = 2,
    /// User is interactively swiping vertically.
    Dragging = 3,
    /// Springing back into the cutout / fading out on dismiss or timeout.
    Collapsing = 4,
}

impl IslandToastPhase {
    /// Stable lowercase identifier for `data-phase` attributes and tests.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hidden => "hidden",
            Self::Expanding => "expanding",
            Self::Open => "open",
            Self::Dragging => "dragging",
            Self::Collapsing => "collapsing",
        }
    }
}

/// Logical-point rectangle with corner radius used for collapsed/expanded island bounds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct IslandToastRect {
    /// Left offset in logical points.
    pub x: f32,
    /// Top offset in logical points.
    pub y: f32,
    /// Width in logical points.
    pub width: f32,
    /// Height in logical points.
    pub height: f32,
    /// Continuous corner / capsule radius in logical points.
    pub corner_radius: f32,
}

impl IslandToastRect {
    /// Horizontal center (`x + width * 0.5`).
    #[inline]
    pub const fn center_x(self) -> f32 {
        self.x + self.width * 0.5
    }
}

/// Resolved rest (collapsed) and target (expanded) geometry for an Island Toast.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct IslandToastGeometry {
    /// Anchor strategy selected for the active display cutout.
    pub anchor: IslandToastAnchor,
    /// Collapsed / origin rect (exact Dynamic Island pill when present).
    pub collapsed: IslandToastRect,
    /// Target expanded toast rect.
    pub expanded: IslandToastRect,
    /// Extra top padding inside the expanded toast so content stays clear of physical sensors.
    pub content_top_inset: f32,
}

/// Evaluated visual state for one rendered frame of an Island Toast.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct IslandToastFrame {
    /// Current left edge in logical points.
    pub x: f32,
    /// Current top edge in logical points (including live drag offset).
    pub y: f32,
    /// Current width in logical points.
    pub width: f32,
    /// Current height in logical points.
    pub height: f32,
    /// Current corner radius in logical points.
    pub corner_radius: f32,
    /// Outer shell opacity (`0.0..=1.0`).
    pub opacity: f32,
    /// Inner content opacity (`0.0..=1.0`, fades in slightly after pill expansion starts).
    pub content_opacity: f32,
    /// Active lifecycle phase.
    pub phase: IslandToastPhase,
    /// Active anchor strategy.
    pub anchor: IslandToastAnchor,
    /// Extra top padding inside the shell to keep content below physical camera hardware.
    pub content_top_inset: f32,
    /// Whether the toast node should remain mounted in the overlay tree.
    pub mounted: bool,
}

/// Computes exact collapsed & expanded Island Toast geometry for `cutout`, `safe_area`, and
/// `viewport_width` (zero allocations).
#[must_use]
pub fn resolve_island_geometry(
    cutout: DisplayCutout,
    safe_area: SafeAreaInsets,
    viewport_width: f32,
    desired_width: f32,
    desired_height: f32,
) -> IslandToastGeometry {
    let cutout = cutout.sanitized();
    let safe = safe_area.sanitized();
    let vw = if viewport_width.is_finite() && viewport_width > 0.0 {
        viewport_width
    } else {
        393.0
    };
    let max_w = (vw - VIEWPORT_SIDE_MARGIN_PT * 2.0).max(160.0);
    let base_w = if desired_width.is_finite() && desired_width > 0.0 {
        desired_width
    } else {
        336.0
    };
    let base_h = if desired_height.is_finite() && desired_height > 0.0 {
        desired_height
    } else {
        56.0
    };

    if let Some(top_rect) = cutout.primary_top_rect() {
        match top_rect.cutout_kind() {
            DisplayCutoutKind::DynamicIsland => {
                let collapsed = IslandToastRect {
                    x: top_rect.x,
                    y: top_rect.y,
                    width: top_rect.width,
                    height: top_rect.height,
                    corner_radius: top_rect.corner_radius.max(top_rect.height * 0.5),
                };
                let target_w = base_w
                    .max(top_rect.width + 88.0)
                    .min(max_w.max(top_rect.width));
                let content_top_inset = top_rect.height + 6.0;
                let target_h = (base_h + content_top_inset).max(top_rect.height + 44.0);
                let target_x = (top_rect.center_x() - target_w * 0.5).clamp(
                    VIEWPORT_SIDE_MARGIN_PT,
                    (vw - target_w - VIEWPORT_SIDE_MARGIN_PT).max(VIEWPORT_SIDE_MARGIN_PT),
                );
                let target_y = top_rect.y;
                let target_radius = if target_h <= 56.0 {
                    target_h * 0.5
                } else {
                    28.0
                };
                return IslandToastGeometry {
                    anchor: IslandToastAnchor::DynamicIsland,
                    collapsed,
                    expanded: IslandToastRect {
                        x: target_x,
                        y: target_y,
                        width: target_w,
                        height: target_h,
                        corner_radius: target_radius,
                    },
                    content_top_inset,
                };
            }
            DisplayCutoutKind::Notch => {
                let collapsed = IslandToastRect {
                    x: top_rect.x,
                    y: top_rect.y,
                    width: top_rect.width,
                    height: top_rect.height,
                    corner_radius: top_rect.corner_radius.max(12.0),
                };
                let target_w = base_w
                    .max(top_rect.width + 48.0)
                    .min(max_w.max(top_rect.width));
                let target_h = base_h.max(54.0);
                let target_x = (top_rect.center_x() - target_w * 0.5).clamp(
                    VIEWPORT_SIDE_MARGIN_PT,
                    (vw - target_w - VIEWPORT_SIDE_MARGIN_PT).max(VIEWPORT_SIDE_MARGIN_PT),
                );
                let target_y = top_rect.bottom() + CUTOUT_AVOIDANCE_MARGIN_PT;
                let target_radius = (target_h * 0.5).min(24.0);
                return IslandToastGeometry {
                    anchor: IslandToastAnchor::TopNotch,
                    collapsed,
                    expanded: IslandToastRect {
                        x: target_x,
                        y: target_y,
                        width: target_w,
                        height: target_h,
                        corner_radius: target_radius,
                    },
                    content_top_inset: 0.0,
                };
            }
            DisplayCutoutKind::PunchHole
            | DisplayCutoutKind::Waterfall
            | DisplayCutoutKind::None => {}
        }
    }

    // Floating top-center capsule (avoiding any punch-hole or side cutout bounding rects).
    let target_w = base_w.min(max_w);
    let target_h = base_h.max(52.0);
    let target_x = ((vw - target_w) * 0.5).max(VIEWPORT_SIDE_MARGIN_PT);
    let mut target_y = safe.top.max(cutout.safe_top).max(12.0) + 8.0;
    let mut avoided = false;
    for rect in cutout.rects() {
        if rect.intersects_with_margin(
            target_x,
            target_y,
            target_w,
            target_h,
            CUTOUT_AVOIDANCE_MARGIN_PT,
        ) {
            let below = rect.bottom() + CUTOUT_AVOIDANCE_MARGIN_PT;
            if below > target_y {
                target_y = below;
                avoided = true;
            }
        }
    }
    let anchor = if avoided || cutout.has_cutout() {
        IslandToastAnchor::FloatingAvoidingCutout
    } else {
        IslandToastAnchor::FloatingTopCenter
    };
    let collapsed_w = 112.0f32.min(target_w);
    let collapsed_h = 32.0f32;
    let collapsed = IslandToastRect {
        x: ((vw - collapsed_w) * 0.5).max(VIEWPORT_SIDE_MARGIN_PT),
        y: (target_y - 16.0).max(4.0),
        width: collapsed_w,
        height: collapsed_h,
        corner_radius: collapsed_h * 0.5,
    };
    IslandToastGeometry {
        anchor,
        collapsed,
        expanded: IslandToastRect {
            x: target_x,
            y: target_y,
            width: target_w,
            height: target_h,
            corner_radius: (target_h * 0.5).min(24.0),
        },
        content_top_inset: 0.0,
    }
}
