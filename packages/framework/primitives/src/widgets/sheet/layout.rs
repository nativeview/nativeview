//! Pure domain-neutral sheet geometry, Safari under-toolbar alignment, scrim scrubbing,
//! morph cache keys, and scrollable inline-end scrollbar gutter helpers shared across headless
//! and styled sheet implementations (`nativeview_primitives::sheet`).

use nativeview_abi::{
    BrowserViewportAlignment, ColorRgba, DisplayCornerRadii, FoldableDisplayMode, SafeAreaEdges,
    SafeAreaInsets,
};
use nativeview_interop::traits::ContainerSize;
use nativeview_store::Rgba;
use nativeview_tables::LayoutDirection;
use nativeview_tables::shape::CornerKind;
use nativeview_tables::tables::Side;

use super::dock::{SheetDockRect, SheetMorphFrame};
use super::edge::{MIN_SHEET_EXTENT_PX, SheetDetent, SheetEdge};
use super::geometry::SheetGeometryStyle;

/// Base inline-end scrollbar gutter (logical px) reserved on vertically scrollable sheet bodies
/// so thin overlay scrollbar thumbs never occlude trailing text or controls.
pub const SHEET_SCROLLBAR_GUTTER_BASE_PX: f32 = 12.0;

/// Resolves the Dynamic-Type-scaled logical inline-end scrollbar gutter for a vertically
/// scrollable sheet content area (`0.0` when `scrollable` is `false`).
#[inline]
#[must_use]
pub fn sheet_scrollbar_gutter_px(scrollable: bool, text_scale: f32) -> f32 {
    if !scrollable {
        return 0.0;
    }
    let scale = if text_scale.is_finite() {
        text_scale.clamp(1.0, 1.5)
    } else {
        1.0
    };
    (SHEET_SCROLLBAR_GUTTER_BASE_PX * scale).round()
}

/// Strips the opposite physical edge from `mask` so a sheet anchored to `side` never consumes
/// safe-area padding on its open interior edge.
#[inline]
#[must_use]
pub const fn safe_edges_for_side(mask: SafeAreaEdges, side: Side) -> SafeAreaEdges {
    match side {
        Side::Left => mask.without(SafeAreaEdges::RIGHT),
        Side::Right => mask.without(SafeAreaEdges::LEFT),
        Side::Bottom => mask.without(SafeAreaEdges::TOP),
        Side::Top => mask.without(SafeAreaEdges::BOTTOM),
    }
}

/// Resolves effective sheet detents given caller `detents` and fallback horizontal `width_px`.
#[inline]
#[must_use]
pub fn resolve_sheet_detents(
    edge: SheetEdge,
    detents: &[SheetDetent],
    width_px: f32,
) -> Vec<SheetDetent> {
    if !detents.is_empty() {
        return detents.to_vec();
    }
    if edge.is_horizontal() {
        vec![SheetDetent::Px(if width_px.is_finite() && width_px > 0.0 {
            width_px
        } else {
            320.0
        })]
    } else {
        vec![SheetDetent::Half]
    }
}

/// Scrubs backdrop scrim alpha proportionally with sheet open `progress` (`0.0..=1.0`).
#[inline]
#[must_use]
pub fn scrub_sheet_scrim(base: ColorRgba, progress: f32, presenter_dim: Option<f32>) -> Rgba {
    let p = progress.clamp(0.0, 1.0);
    let max_a = match presenter_dim {
        Some(a) if a.is_finite() => (a.clamp(0.0, 1.0) * 255.0).round() as u8,
        _ => base.a,
    };
    let scaled_a = (f32::from(max_a) * p).round().clamp(0.0, 255.0) as u8;
    Rgba::new(base.r, base.g, base.b, scaled_a)
}

/// Resolves [`SheetGeometryStyle`] from `floating` and optional `inset_px`.
#[inline]
#[must_use]
pub fn resolve_floating_geometry(floating: bool, inset_opt: Option<f32>) -> SheetGeometryStyle {
    if !floating {
        return SheetGeometryStyle::Flush;
    }
    match inset_opt {
        Some(v) => SheetGeometryStyle::floating_with_inset(v),
        None => SheetGeometryStyle::floating(),
    }
}

/// Returns the active display corners, falling back to calibrated Safari viewport alignment
/// corners when the host has not populated [`DisplayCornerRadii`] directly.
#[inline]
#[must_use]
pub fn effective_display_corners(
    display_corners: DisplayCornerRadii,
    browser_align: BrowserViewportAlignment,
) -> DisplayCornerRadii {
    let dc = display_corners.sanitized();
    if !dc.is_zero() {
        dc
    } else {
        browser_align.display_corners.sanitized()
    }
}

/// Returns `true` when iOS 26+ Safari / PWA under-toolbar alignment applies to this sheet.
#[inline]
#[must_use]
pub const fn safari_under_toolbar_active(
    side: Side,
    style: SheetGeometryStyle,
    browser_align: BrowserViewportAlignment,
    under_toolbar: bool,
    kb_lifted: bool,
) -> bool {
    under_toolbar
        && style.is_floating()
        && matches!(side, Side::Bottom)
        && browser_align.can_render_under_toolbar
        && !kb_lifted
}

/// Extra visual height added beneath Safari's toolbar in portrait non-Duo `Bottom` mode
/// (`0.0` elsewhere).
#[inline]
#[must_use]
pub fn effective_extra_toolbar_height(
    side: Side,
    style: SheetGeometryStyle,
    safe: SafeAreaInsets,
    kb_lifted: bool,
    browser_align: BrowserViewportAlignment,
    under_toolbar: bool,
) -> f32 {
    if safari_under_toolbar_active(side, style, browser_align, under_toolbar, kb_lifted) {
        browser_align.extra_toolbar_height(safe.bottom)
    } else {
        0.0
    }
}

/// Distance (logical px) from the visual viewport bottom down to the physical screen bottom when
/// iOS 26+ Safari under-toolbar alignment is active (`0.0` elsewhere).
#[inline]
#[must_use]
pub fn safari_below_icb_px(
    side: Side,
    style: SheetGeometryStyle,
    kb_lifted: bool,
    browser_align: BrowserViewportAlignment,
    under_toolbar: bool,
) -> f32 {
    if !safari_under_toolbar_active(side, style, browser_align, under_toolbar, kb_lifted) {
        return 0.0;
    }
    match (browser_align.screen_bottom(), browser_align.visible_bottom) {
        (Some(sb), Some(vb)) if sb.is_finite() && vb.is_finite() => (sb - vb).max(0.0),
        _ => 0.0,
    }
}

/// Computes the effective sheet extent along the sheet axis, adding Safari's
/// `extra_toolbar_height(safe.bottom)` in portrait non-Duo `Bottom` toolbar mode.
#[inline]
#[must_use]
pub fn effective_sheet_extent_px(
    side: Side,
    style: SheetGeometryStyle,
    ext: f32,
    safe: SafeAreaInsets,
    kb_lifted: bool,
    browser_align: BrowserViewportAlignment,
    under_toolbar: bool,
) -> f32 {
    ext + effective_extra_toolbar_height(side, style, safe, kb_lifted, browser_align, under_toolbar)
}

/// Computes the maximum safe logical extent along the sheet's axis for a floating sheet so it
/// never collides with top/bottom/side safe areas (such as the Dynamic Island under keyboard
/// lift). Returns `None` for flush sheets or unmeasured viewports.
#[inline]
#[must_use]
pub fn floating_available_extent_px(
    side: Side,
    style: SheetGeometryStyle,
    cs: ContainerSize,
    win_safe: SafeAreaInsets,
    kb_lift_px: f32,
    below_icb: f32,
) -> Option<f32> {
    if !style.is_floating() {
        return None;
    }
    let inset = style.edge_inset_px();
    match side {
        Side::Bottom | Side::Top => {
            if cs.height.is_finite() && cs.height > 1.0 {
                let opp_safe = if side == Side::Bottom {
                    win_safe.top
                } else {
                    win_safe.bottom
                };
                Some(
                    (cs.height + below_icb - kb_lift_px - opp_safe - 2.0 * inset)
                        .max(MIN_SHEET_EXTENT_PX),
                )
            } else {
                None
            }
        }
        Side::Left | Side::Right => {
            if cs.width.is_finite() && cs.width > 1.0 {
                Some(
                    (cs.width - win_safe.left - win_safe.right - 2.0 * inset)
                        .max(MIN_SHEET_EXTENT_PX),
                )
            } else {
                None
            }
        }
    }
}

/// Computes the extra foldable right-rail span for floating Safari cover-portrait bottom sheets.
#[inline]
#[must_use]
pub fn safari_right_rail_px(
    side: Side,
    style: SheetGeometryStyle,
    kb_lifted: bool,
    browser_align: BrowserViewportAlignment,
    under_toolbar: bool,
) -> f32 {
    if safari_under_toolbar_active(side, style, browser_align, under_toolbar, kb_lifted)
        && matches!(
            browser_align.foldable_mode,
            FoldableDisplayMode::CoverPortrait
        )
        && browser_align.right_rail.is_finite()
        && browser_align.right_rail > 0.0
    {
        browser_align.right_rail
    } else {
        0.0
    }
}

/// Cache key invalidating a settled open-sheet measurement across viewport resize, orientation
/// change, edge, layout-direction, or floating inset changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettledOpenKey {
    /// Rounded viewport width in logical pixels.
    pub vp_w_q: i32,
    /// Rounded viewport height in logical pixels.
    pub vp_h_q: i32,
    /// Anchored logical sheet edge.
    pub edge: SheetEdge,
    /// Resolved layout direction.
    pub dir: LayoutDirection,
    /// Rounded floating inset in logical pixels (`-1` when flush).
    pub floating_inset_q: i32,
}

impl SettledOpenKey {
    /// Builds a cache key from the active container size, edge, layout direction, and geometry.
    #[inline]
    #[must_use]
    pub fn from_env(
        cs: ContainerSize,
        edge: SheetEdge,
        dir: LayoutDirection,
        geom: SheetGeometryStyle,
    ) -> Self {
        let w = if cs.width.is_finite() && cs.width > 1.0 {
            cs.width.round() as i32
        } else {
            0
        };
        let h = if cs.height.is_finite() && cs.height > 1.0 {
            cs.height.round() as i32
        } else {
            0
        };
        let fi = if geom.is_floating() {
            geom.edge_inset_px().round() as i32
        } else {
            -1
        };
        Self {
            vp_w_q: w,
            vp_h_q: h,
            edge,
            dir,
            floating_inset_q: fi,
        }
    }
}

/// Measured open-sheet rect tagged with the viewport/edge/direction key under which it was measured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyedSettledRect {
    /// Environment key matching when `rect` was measured.
    pub key: SettledOpenKey,
    /// Settled viewport rectangle of the open sheet.
    pub rect: SheetDockRect,
}

/// Resolved Layer 1 morph frame plus corner curvature kinds and exact surface viewport extents
/// used to anchor edge-relative insets without embedded-shell viewport offset drift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedSheetMorph {
    /// Interpolated morph geometry and cross-fade opacities.
    pub frame: SheetMorphFrame,
    /// Per-corner curvature kinds (`[TL, TR, BR, BL]`).
    pub corner_kinds: [CornerKind; 4],
    /// Effective viewport width in logical pixels.
    pub vp_w: f32,
    /// Effective viewport height in logical pixels.
    pub vp_h: f32,
}
