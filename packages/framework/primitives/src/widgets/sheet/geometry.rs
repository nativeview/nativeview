//! Floating concentric sheet / rounded drawer geometry helpers, fitted iOS 26 drawer spring,
//! per-corner concentric radius resolution, edge margin offsets, and safe-area inset adjustment.
//!
//! All types and functions are pure `Copy` value computations with zero heap allocations.

use nativeview_abi::{DisplayCornerRadii, EdgeInsets};
use nativeview_physics::SpringSpec;
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::Side;

use super::edge::MIN_SHEET_EXTENT_PX;
use super::state::SheetState;

/// Minimum outer concentric corner radius (logical px) preserved on rounded displays whose
/// corner radius is close to or smaller than the floating edge inset (e.g. macOS 10pt,
/// Windows 11 8px, or foldable hinge 8pt corners) so floating drawers never collapse to a sharp
/// `0px` outer corner against a rounded display.
pub const MIN_CONCENTRIC_FLOATING_RADIUS_PX: f32 = 8.0;

/// Fitted unit-mass spring matching native iOS 26 rounded drawers (`stiffness = 400`,
/// `damping = 42`, `mass = 1.0`, `zeta = 1.05` — crisp settle with zero oscillation overshoot).
#[inline]
pub const fn drawer_spring() -> SpringSpec {
    SpringSpec::from_raw(400.0, 42.0, 1.0)
}

/// Geometry attachment style for an edge-anchored sheet: flush against the physical viewport edge
/// (`Flush`) or inset as a floating concentric rounded drawer (`Floating`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum SheetGeometryStyle {
    /// Flush against the viewport edge (square outer corners, rounded inner corners).
    #[default]
    Flush,
    /// Floating concentric drawer inset from the three anchored viewport edges by `inset_px`.
    Floating {
        /// Inset from the three anchored viewport edges in logical pixels (`>= 0.0`).
        inset_px: f32,
    },
}

impl SheetGeometryStyle {
    /// Default floating drawer edge inset in logical pixels (matches iOS 26 rounded drawers).
    pub const DEFAULT_FLOATING_INSET_PX: f32 = 8.0;
    /// Default inner (viewport-facing) corner radius for iOS 26-style floating drawers.
    pub const DEFAULT_FLOATING_INNER_RADIUS_PX: f32 = 38.0;
    /// Default fallback outer corner radius on square displays or when lifted from the bezel.
    pub const DEFAULT_FLOATING_FALLBACK_OUTER_RADIUS_PX: f32 = 24.0;

    /// Constructs a floating drawer geometry with [`Self::DEFAULT_FLOATING_INSET_PX`].
    #[inline]
    pub const fn floating() -> Self {
        Self::Floating {
            inset_px: Self::DEFAULT_FLOATING_INSET_PX,
        }
    }

    /// Constructs a floating drawer geometry with a sanitized finite non-negative `inset_px`.
    #[inline]
    pub fn floating_with_inset(inset_px: f32) -> Self {
        Self::Floating {
            inset_px: sanitize_non_neg(inset_px),
        }
    }

    /// Returns `0.0` for [`Self::Flush`] or the sanitized edge inset for [`Self::Floating`].
    #[inline]
    pub fn edge_inset_px(self) -> f32 {
        match self {
            Self::Flush => 0.0,
            Self::Floating { inset_px } => sanitize_non_neg(inset_px),
        }
    }

    /// Returns `true` when this geometry style is [`Self::Floating`].
    #[inline]
    pub const fn is_floating(self) -> bool {
        matches!(self, Self::Floating { .. })
    }
}

/// Input parameters for resolving the four physical corner specifications (`[TL, TR, BR, BL]`)
/// of an edge-anchored or floating concentric sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetCornerResolutionInput {
    /// Physical viewport side to which the sheet is anchored.
    pub side: Side,
    /// Flush vs floating inset geometry style.
    pub style: SheetGeometryStyle,
    /// Hardware display corner radii and continuity reported by the host.
    pub display_corners: DisplayCornerRadii,
    /// Radius in logical pixels for the two inner (viewport-facing) corners.
    pub inner_radius_px: f32,
    /// Fallback outer corner radius in logical pixels used on square displays (`disp_r == 0`) or
    /// when the sheet is lifted away from the physical display edge (e.g. above a soft keyboard).
    pub fallback_outer_radius_px: f32,
    /// `true` when the sheet's anchored side has been lifted away from the physical display bezel
    /// (for example, a bottom drawer pushed upward above a soft keyboard / IME).
    pub lifted_from_edge: bool,
}

impl Default for SheetCornerResolutionInput {
    #[inline]
    fn default() -> Self {
        Self {
            side: Side::Bottom,
            style: SheetGeometryStyle::Flush,
            display_corners: DisplayCornerRadii::ZERO,
            inner_radius_px: SheetGeometryStyle::DEFAULT_FLOATING_INNER_RADIUS_PX,
            fallback_outer_radius_px: SheetGeometryStyle::DEFAULT_FLOATING_FALLBACK_OUTER_RADIUS_PX,
            lifted_from_edge: false,
        }
    }
}

/// Resolves the four physical corner specifications `[TL, TR, BR, BL]` for a flush or floating
/// concentric sheet.
///
/// - For [`SheetGeometryStyle::Flush`], the two inner viewport-facing corners receive
///   `CornerSpec::new(inner_radius_px, CornerKind::Squircle)` and the two screen-edge corners
///   receive [`CornerSpec::SQUARE`].
/// - For [`SheetGeometryStyle::Floating`], the two inner corners receive `inner_radius_px`
///   squircles, while each of the two outer screen-edge corners resolves independently against the
///   physical display corner radius at that corner:
///   - When `lifted_from_edge` is `true` (e.g. soft keyboard lift), uses `fallback_outer_radius_px`
///     with [`CornerKind::Squircle`].
///   - When `disp_r > 0.0`, computes the concentric radius `disp_r - inset_px` with the display's
///     continuity (`Squircle` if continuous, `Round` if circular), clamping small rounded displays
///     to `disp_r.min(MIN_CONCENTRIC_FLOATING_RADIUS_PX)` so a floating card never collapses to a
///     sharp `0px` outer corner against a rounded display (e.g. macOS 10pt, Win11 8px, foldable
///     hinge 8pt).
///   - When `disp_r == 0.0` (square display), uses `fallback_outer_radius_px` with
///     [`CornerKind::Squircle`] so floating drawers remain rounded floating cards on desktop.
///
/// Use [`resolve_strict_concentric_sheet_corners`] if an app explicitly wants sharp `0.0` outer
/// corners on square displays and strict `(disp_r - inset_px).max(0.0)` without the 8px floor.
#[inline]
pub fn resolve_sheet_corners(input: SheetCornerResolutionInput) -> [CornerSpec; 4] {
    resolve_sheet_corners_impl(input, false)
}

/// Pure strict concentric variant of [`resolve_sheet_corners`]: preserves sharp
/// [`CornerSpec::SQUARE`] outer corners on square displays (`disp_r == 0.0`) and computes exact
/// `(disp_r - inset_px).max(0.0)` without applying [`MIN_CONCENTRIC_FLOATING_RADIUS_PX`].
#[inline]
pub fn resolve_strict_concentric_sheet_corners(
    input: SheetCornerResolutionInput,
) -> [CornerSpec; 4] {
    resolve_sheet_corners_impl(input, true)
}

fn resolve_sheet_corners_impl(
    input: SheetCornerResolutionInput,
    strict_concentric: bool,
) -> [CornerSpec; 4] {
    let inner_r = sanitize_non_neg(input.inner_radius_px);
    let inner_spec = CornerSpec::new(inner_r, CornerKind::Squircle);

    let SheetGeometryStyle::Floating { inset_px } = input.style else {
        return corner_array(input.side, inner_spec, |_| CornerSpec::SQUARE);
    };

    let inset = sanitize_non_neg(inset_px);
    let fallback_r = sanitize_non_neg(input.fallback_outer_radius_px);
    let fallback_spec = CornerSpec::new(fallback_r, CornerKind::Squircle);
    let dc = input.display_corners.sanitized();
    let disp = dc.as_array();
    let disp_kind = if dc.is_continuous() {
        CornerKind::Squircle
    } else {
        CornerKind::Round
    };

    corner_array(input.side, inner_spec, |idx| {
        if input.lifted_from_edge {
            return fallback_spec;
        }
        let disp_r = disp[idx];
        if disp_r > 0.0 {
            let concentric = disp_r - inset;
            if strict_concentric {
                CornerSpec::new(concentric.max(0.0), disp_kind)
            } else if concentric >= MIN_CONCENTRIC_FLOATING_RADIUS_PX {
                CornerSpec::new(concentric, disp_kind)
            } else {
                CornerSpec::new(disp_r.min(MIN_CONCENTRIC_FLOATING_RADIUS_PX), disp_kind)
            }
        } else if strict_concentric {
            CornerSpec::SQUARE
        } else {
            fallback_spec
        }
    })
}

#[inline]
fn corner_array(
    side: Side,
    inner: CornerSpec,
    mut outer: impl FnMut(usize) -> CornerSpec,
) -> [CornerSpec; 4] {
    match side {
        Side::Bottom => [inner, inner, outer(2), outer(3)],
        Side::Top => [outer(0), outer(1), inner, inner],
        Side::Left => [outer(0), inner, inner, outer(3)],
        Side::Right => [inner, outer(1), outer(2), inner],
    }
}

/// Returns `(top, right, bottom, left)` edge offsets in logical pixels for anchoring a floating
/// sheet on `side`, inset by `inset_px` on its three anchored viewport edges (`None` on the free
/// viewport-facing side).
#[inline]
pub fn floating_edge_margins(
    side: Side,
    inset_px: f32,
) -> (Option<f32>, Option<f32>, Option<f32>, Option<f32>) {
    let m = sanitize_non_neg(inset_px);
    match side {
        Side::Bottom => (None, Some(m), Some(m), Some(m)),
        Side::Top => (Some(m), Some(m), None, Some(m)),
        Side::Left => (Some(m), None, Some(m), Some(m)),
        Side::Right => (Some(m), Some(m), Some(m), None),
    }
}

/// Subtracts `inset_px` (clamped at `0.0`) from the three anchored sides of `safe` so a floating
/// inset drawer never double-pads system safe-area insets (such as the home indicator or landscape
/// Dynamic Island), while leaving the unanchored viewport-facing side untouched.
#[inline]
pub fn adjust_safe_area_for_inset(safe: EdgeInsets, side: Side, inset_px: f32) -> EdgeInsets {
    let inset = sanitize_non_neg(inset_px);
    match side {
        Side::Bottom => EdgeInsets {
            top: sanitize_non_neg(safe.top),
            right: sub_clamped(safe.right, inset),
            bottom: sub_clamped(safe.bottom, inset),
            left: sub_clamped(safe.left, inset),
        },
        Side::Top => EdgeInsets {
            top: sub_clamped(safe.top, inset),
            right: sub_clamped(safe.right, inset),
            bottom: sanitize_non_neg(safe.bottom),
            left: sub_clamped(safe.left, inset),
        },
        Side::Left => EdgeInsets {
            top: sub_clamped(safe.top, inset),
            right: sanitize_non_neg(safe.right),
            bottom: sub_clamped(safe.bottom, inset),
            left: sub_clamped(safe.left, inset),
        },
        Side::Right => EdgeInsets {
            top: sub_clamped(safe.top, inset),
            right: sub_clamped(safe.right, inset),
            bottom: sub_clamped(safe.bottom, inset),
            left: sanitize_non_neg(safe.left),
        },
    }
}

impl SheetState {
    /// Configures the floating edge inset in logical pixels (`0.0` for flush sheets).
    ///
    /// When `> 0.0`, edge-slide travel increases to `extent_px + edge_inset_px` so the floating
    /// drawer clears the physical viewport edge cleanly at `progress == 0.0` while preserving
    /// exact 1:1 pointer drag tracking.
    #[inline]
    pub fn with_edge_inset_px(mut self, inset_px: f32) -> Self {
        self.config.edge_inset_px = sanitize_non_neg(inset_px);
        self
    }

    /// Updates the floating edge inset in logical pixels (`0.0` for flush sheets).
    #[inline]
    pub fn set_edge_inset_px(&mut self, inset_px: f32) {
        self.config.edge_inset_px = sanitize_non_neg(inset_px);
    }

    /// Returns the configured floating edge inset in logical pixels (`0.0` for flush sheets).
    #[inline]
    pub const fn edge_inset_px(&self) -> f32 {
        self.config.edge_inset_px
    }

    /// Dismiss-axis slide travel for `SheetCloseKind::Edge` transitions (`extent_px + edge_inset_px`).
    #[inline]
    pub(super) fn edge_slide_travel_px(&self) -> f32 {
        self.extent_px.max(MIN_SHEET_EXTENT_PX) + self.config.edge_inset_px
    }

    /// Dismiss-axis drag travel below the lowest detent for `SheetCloseKind::Edge`
    /// (`min_extent_px + edge_inset_px`), matching `slide_offset_px()` 1:1.
    #[inline]
    pub(super) fn edge_drag_travel_px(&self) -> f32 {
        self.min_extent_px().max(1.0) + self.config.edge_inset_px
    }
}

#[inline]
fn sanitize_non_neg(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

#[inline]
fn sub_clamped(v: f32, inset: f32) -> f32 {
    if v.is_finite() {
        (v - inset).max(0.0)
    } else {
        0.0
    }
}
