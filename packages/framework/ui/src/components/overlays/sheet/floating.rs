//! Floating concentric sheet geometry, soft-keyboard bezel lift, iOS 26+ Safari / foldable
//! under-toolbar alignment, and footer slot positioning for [`super::Sheet`].

use nativeview_abi::{
    BrowserViewportAlignment, Dimension, DisplayCornerRadii, EdgeInsets, FoldableDisplayMode,
    SafeAreaEdges, SafeAreaInsets,
};
use nativeview_interop::traits::{ContainerSize, use_trait};
use nativeview_primitives::sheet::{
    MIN_SHEET_EXTENT_PX, SheetCornerResolutionInput, SheetEdge, SheetGeometryStyle,
    adjust_safe_area_for_inset, floating_edge_margins, resolve_sheet_corners,
};
use nativeview_reactive::CopyProp;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::{CornerCurve, Side};
use nativeview_view::{
    ChildrenFn, Node, TraitValueScope, View, use_browser_viewport_alignment, use_safe_area_insets,
    use_window_safe_area_insets,
};

use super::parts::{resolve_layout_dir, safe_edges_for_side};
use crate::components::layout::Separator;
use crate::components::layout::keyboard::avoiding::{
    KeyboardInsets, effective_bottom_inset, use_keyboard_insets,
};
use crate::recipes::SheetSlots;
use crate::theme::{Theme, use_theme};

/// Returns whether this build enables `nv.glass` and the active host realizes it (returns `true`
/// while [`nativeview_interop::traits::RealizedTables`] is unknown in SSR/headless renders so
/// glass modifiers mount normally, and `false` when the host reports its table set without
/// `nv.glass` or the `glass` feature is disabled).
#[inline]
pub(crate) fn host_realizes_glass() -> bool {
    #[cfg(feature = "glass")]
    {
        use nativeview_interop::traits::RealizedTables;
        use nativeview_store::NvTable as _;
        use_trait::<RealizedTables>().realizes(nativeview_glass::Glass::DESC.key.0) != Some(false)
    }
    #[cfg(not(feature = "glass"))]
    {
        false
    }
}

/// Resolves the physical safe-area insets for a top-layer [`super::Sheet`] / [`crate::Drawer`].
///
/// Top-layer sheets render against the physical window rather than inside any ancestor
/// `<SafeArea>` or `AppShell` wrapper, so taking the per-edge max of window-level and scoped
/// safe-area insets preserves Dynamic Island, status-bar, and home-indicator clearance even when
/// an enclosing `<SafeArea>` already consumed `SafeAreaInsets`.
#[inline]
/// Resolves edge-anchored safe-area insets for a sheet on `side` masked by `mask`.
pub fn sheet_safe_area_insets(mask: SafeAreaEdges, side: Side) -> SafeAreaInsets {
    let win = use_window_safe_area_insets();
    let scoped = use_safe_area_insets();
    SafeAreaInsets {
        top: win.top.max(scoped.top),
        right: win.right.max(scoped.right),
        bottom: win.bottom.max(scoped.bottom),
        left: win.left.max(scoped.left),
    }
    .masked(safe_edges_for_side(mask, side))
}

/// Resolves the active [`SheetGeometryStyle`] from `floating` and optional `inset_px`.
#[inline]
pub(super) fn resolve_floating_geometry(
    floating: bool,
    inset_opt: Option<f32>,
) -> SheetGeometryStyle {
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
pub(super) fn effective_display_corners(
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

/// Returns `(inner_radius_px, fallback_outer_radius_px)` defaults for flush vs floating sheets.
#[inline]
pub(super) fn sheet_corner_defaults(theme: &Theme, style: SheetGeometryStyle) -> (f32, f32) {
    if style.is_floating() {
        (
            SheetGeometryStyle::DEFAULT_FLOATING_INNER_RADIUS_PX,
            SheetGeometryStyle::DEFAULT_FLOATING_FALLBACK_OUTER_RADIUS_PX,
        )
    } else {
        (theme.radius.lg.max(16.0), 0.0)
    }
}

/// Resolves `(kb_lifted, kb_lift_px)` for a floating bottom sheet when the soft keyboard is up.
///
/// Honors `kb.os_adjusts_resize()` (e.g. Android `adjustResize` shrinks the window above the IME
/// while reporting `kb.visible()`, detaching corners from the bottom bezel without adding extra
/// bottom offset).
#[inline]
pub(super) fn keyboard_lift_for_sheet(
    side: Side,
    style: SheetGeometryStyle,
    kb: KeyboardInsets,
) -> (bool, f32) {
    if style.is_floating()
        && side == Side::Bottom
        && kb.visible()
        && (kb.os_adjusts_resize() || (kb.height.is_finite() && kb.height > 0.0))
    {
        let lift_px = if kb.os_adjusts_resize() {
            0.0
        } else {
            kb.height.max(0.0)
        };
        (true, lift_px)
    } else {
        (false, 0.0)
    }
}

/// Returns `true` when iOS 26+ Safari / PWA under-toolbar alignment applies to this sheet.
#[inline]
pub(super) fn safari_under_toolbar_active(
    side: Side,
    style: SheetGeometryStyle,
    browser_align: BrowserViewportAlignment,
    under_toolbar: bool,
    kb_lifted: bool,
) -> bool {
    under_toolbar
        && style.is_floating()
        && side == Side::Bottom
        && browser_align.can_render_under_toolbar
        && !kb_lifted
}

/// Extra visual height added beneath Safari's toolbar in portrait non-Duo `Bottom` mode
/// (`0.0` elsewhere). Shared by root sizing and `SheetState::set_extra_extent_px`.
#[inline]
pub(super) fn effective_extra_toolbar_height(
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
pub(super) fn safari_below_icb_px(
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
pub(super) fn effective_sheet_extent_px(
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
pub(super) fn floating_available_extent_px(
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

/// Computes `(extra_extent_px, max_extent_cap_px)` to synchronize into
/// [`nativeview_primitives::sheet::SheetState`]: suppresses Safari's extra under-toolbar travel
/// for `FitContent`-only sheets (whose root height is intrinsic) and caps floating resolved
/// detents to available clearance minus `extra_extent_px` so physics stay aligned with rendered
/// clamping across iOS keyboard lift, Android `adjustResize`, narrow side drawers, and Safari
/// under-toolbar mode.
pub(super) fn resolve_sheet_state_bounds(
    side: Side,
    style: SheetGeometryStyle,
    safe: SafeAreaInsets,
    kb: KeyboardInsets,
    browser_align: BrowserViewportAlignment,
    under_toolbar: bool,
    fit_only: bool,
) -> (f32, Option<f32>) {
    let (kb_lifted, kb_lift_px) = keyboard_lift_for_sheet(side, style, kb);
    let extra_ext = if fit_only {
        0.0
    } else {
        effective_extra_toolbar_height(side, style, safe, kb_lifted, browser_align, under_toolbar)
    };
    let below_icb = safari_below_icb_px(side, style, kb_lifted, browser_align, under_toolbar);
    let max_cap = floating_available_extent_px(
        side,
        style,
        use_trait::<ContainerSize>(),
        use_window_safe_area_insets(),
        kb_lift_px,
        below_icb,
    )
    .map(|avail| (avail - extra_ext).max(MIN_SHEET_EXTENT_PX));
    (extra_ext, max_cap)
}

/// Wraps a sheet child subtree (`sheet-content` or `sheet-footer`) in consumed [`SafeAreaInsets`]
/// and [`KeyboardInsets`] scopes so nested `SafeArea` or keyboard-avoiding widgets never
/// double-consume insets already applied by the sheet root.
pub(super) fn scope_consumed_sheet_insets(
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    safe_area_copy: CopyProp<SafeAreaEdges>,
    child: impl View,
) -> impl View {
    TraitValueScope::<nativeview_interop::traits::SafeAreaInsets, _>::new(
        move || {
            let dir = resolve_layout_dir(dir_copy.get());
            let active = safe_edges_for_side(safe_area_copy.get(), edge_copy.get().resolve(dir));
            use_safe_area_insets().consuming(active)
        },
        TraitValueScope::<KeyboardInsets, _>::new(
            move || {
                let dir = resolve_layout_dir(dir_copy.get());
                if edge_copy.get().resolve(dir) == Side::Bottom {
                    KeyboardInsets::default()
                } else {
                    use_keyboard_insets()
                }
            },
            child,
        ),
    )
}

/// Resolves the 4 physical `[TL, TR, BR, BL]` corner specs for a flush or floating sheet.
#[inline]
pub(super) fn resolve_sheet_corner_specs(
    side: Side,
    style: SheetGeometryStyle,
    display_corners: DisplayCornerRadii,
    inner_radius: f32,
    fallback_outer_radius: f32,
    kb_lifted: bool,
) -> [CornerSpec; 4] {
    resolve_sheet_corners(SheetCornerResolutionInput {
        side,
        style,
        display_corners,
        inner_radius_px: inner_radius,
        fallback_outer_radius_px: fallback_outer_radius,
        lifted_from_edge: kb_lifted,
    })
}

/// Computes the safe-area + Duo right-rail padding insets applied to the root panel for a
/// floating sheet (shared by [`apply_floating_sheet_style`] and [`build_sheet_footer`] so the
/// footer never double-pads).
#[inline]
fn floating_root_insets(
    side: Side,
    style: SheetGeometryStyle,
    safe: SafeAreaInsets,
    kb_lifted: bool,
    browser_align: BrowserViewportAlignment,
    under_toolbar: bool,
) -> EdgeInsets {
    let inset = style.edge_inset_px();
    let mut insets = adjust_safe_area_for_inset(safe.to_edge_insets(), side, inset);
    if side == Side::Bottom && kb_lifted {
        insets.bottom = 0.0;
    }
    if safari_under_toolbar_active(side, style, browser_align, under_toolbar, kb_lifted)
        && matches!(
            browser_align.foldable_mode,
            FoldableDisplayMode::CoverPortrait
        )
        && browser_align.right_rail > 0.0
    {
        insets.right += browser_align.right_rail;
    }
    insets
}

/// Applies concentric corners, floating edge margins (including Safari under-toolbar bottom
/// extension and Duo right-rail span), auto cross-axis sizing, keyboard lift, caller `nv_style`
/// overrides, and adjusted safe-area insets (merged additively after `nv_style`).
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_floating_sheet_style(
    base: TypedStyle,
    nv_style: Option<&TypedStyle>,
    side: Side,
    style: SheetGeometryStyle,
    safe: SafeAreaInsets,
    kb: KeyboardInsets,
    display_corners: DisplayCornerRadii,
    browser_align: BrowserViewportAlignment,
    under_toolbar: bool,
    inner_radius: f32,
    fallback_outer_radius: f32,
    morphing: bool,
) -> TypedStyle {
    let (kb_lifted, kb_lift_px) = keyboard_lift_for_sheet(side, style, kb);
    let disp = effective_display_corners(display_corners, browser_align);
    let corners = resolve_sheet_corner_specs(
        side,
        style,
        disp,
        inner_radius,
        fallback_outer_radius,
        kb_lifted,
    );
    let max_r = corners
        .iter()
        .map(|c| c.radius.px)
        .filter(|r| r.is_finite() && *r > 0.0)
        .fold(0.0f32, f32::max);
    let any_continuous = corners
        .iter()
        .any(|c| c.radius.px > 0.0 && c.kind == CornerKind::Squircle);
    // Dual-write scalar `Visual::BORDER_RADIUS` and `Visual::CORNER_CURVE` alongside per-corner
    // `BoxShape` so uniform-radius native glass hosts (Android, Compose, GTK, Qt, Windows, Skia)
    // clip and draw specular rims with rounded corners while per-corner backends keep exact radii.
    let mut s = base
        .radius(max_r)
        .corner_curve(if any_continuous {
            CornerCurve::Continuous
        } else {
            CornerCurve::Circular
        })
        .corners(corners[0], corners[1], corners[2], corners[3]);

    if style.is_floating() {
        let inset = style.edge_inset_px();
        let below_icb = safari_below_icb_px(side, style, kb_lifted, browser_align, under_toolbar);
        let right_rail =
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
            };
        let (m_top, m_right, m_bottom, m_left) = floating_edge_margins(side, inset);
        s = match m_top {
            Some(v) => s.inset_top_px(v),
            None => s.inset_top(Dimension::Auto),
        };
        s = match m_right {
            Some(v) => s.inset_right_px(v - right_rail),
            None => s.inset_right(Dimension::Auto),
        };
        s = match m_bottom {
            Some(v) => s.inset_bottom_px(v + kb_lift_px - below_icb),
            None => s.inset_bottom(Dimension::Auto),
        };
        s = match m_left {
            Some(v) => s.inset_left_px(v),
            None => s.inset_left(Dimension::Auto),
        };
        s = match side {
            Side::Bottom | Side::Top => s.width(Dimension::Auto),
            Side::Left | Side::Right => s.height(Dimension::Auto),
        };
        let insets =
            floating_root_insets(side, style, safe, kb_lifted, browser_align, under_toolbar);
        return s.merge_opt(nv_style).add_padding_insets(insets);
    }

    let mut insets = safe.to_edge_insets();
    if side == Side::Bottom && !morphing {
        insets.bottom = effective_bottom_inset(safe.bottom, kb);
    }
    s.merge_opt(nv_style).add_padding_insets(insets)
}

/// Builds the optional `sheet-footer` slot preceded by a [`Separator`] (matching `sheet-header`),
/// merging `SheetSlots::footer` and accounting for root safe-area padding on every platform plus
/// automatic iOS 26+ Safari toolbar pill alignment (`footer_bottom_inset` &
/// `footer_horizontal_insets`) with zero double-padding.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_sheet_footer(
    footer: ChildrenFn,
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    floating_copy: CopyProp<bool>,
    inset_copy: CopyProp<Option<f32>>,
    under_toolbar_copy: CopyProp<bool>,
    safe_area_copy: CopyProp<SafeAreaEdges>,
    slot_footer: StyleSpec,
    resolve_sheet: impl Fn() -> SheetSlots + Copy + 'static,
) -> impl View {
    (
        Separator::builder().build(),
        Node::new()
            .data_slot("sheet-footer")
            .class(move || resolve_sheet().footer.merge(slot_footer.clone()))
            .style(move || {
                let theme = use_theme();
                let side = edge_copy.get().resolve(resolve_layout_dir(dir_copy.get()));
                let geom = resolve_floating_geometry(floating_copy.get(), inset_copy.get());
                let safe = sheet_safe_area_insets(safe_area_copy.get(), side);
                let kb = use_keyboard_insets();
                let (kb_lifted, _) = keyboard_lift_for_sheet(side, geom, kb);
                let browser_align = use_browser_viewport_alignment();
                let under_tb = under_toolbar_copy.get();

                let root_pad = if geom.is_floating() {
                    floating_root_insets(side, geom, safe, kb_lifted, browser_align, under_tb)
                } else {
                    let mut insets = safe.to_edge_insets();
                    if side == Side::Bottom {
                        insets.bottom = effective_bottom_inset(safe.bottom, kb);
                    }
                    insets
                };

                let min_bottom = (theme.spacing.md - root_pad.bottom).max(theme.spacing.xs);
                let pad = if safari_under_toolbar_active(
                    side,
                    geom,
                    browser_align,
                    under_tb,
                    kb_lifted,
                ) {
                    let drawer_inset = geom.edge_inset_px();
                    let target_bottom =
                        browser_align.footer_bottom_inset(drawer_inset, safe.bottom);
                    let (target_left, target_right) =
                        browser_align.footer_horizontal_insets(drawer_inset);
                    EdgeInsets {
                        top: theme.spacing.sm,
                        right: (target_right - root_pad.right).max(theme.spacing.sm),
                        bottom: (target_bottom - root_pad.bottom).max(min_bottom),
                        left: (target_left - root_pad.left).max(theme.spacing.sm),
                    }
                } else {
                    let (left_pad, right_pad) =
                        if geom.is_floating() && side == Side::Bottom && !kb_lifted {
                            let corners = effective_display_corners(
                                use_trait::<DisplayCornerRadii>(),
                                browser_align,
                            );
                            let inset = geom.edge_inset_px();
                            let clear = |hw_r: f32| {
                                if hw_r > 0.0 {
                                    ((hw_r - inset).max(0.0) * 0.42).max(theme.spacing.md)
                                } else {
                                    theme.spacing.md
                                }
                            };
                            (clear(corners.bottom_left), clear(corners.bottom_right))
                        } else {
                            (theme.spacing.md, theme.spacing.md)
                        };
                    EdgeInsets {
                        top: theme.spacing.sm,
                        right: right_pad,
                        bottom: min_bottom,
                        left: left_pad,
                    }
                };

                TypedStyle::new().padding_insets(pad)
            })
            .child(scope_consumed_sheet_insets(
                edge_copy,
                dir_copy,
                safe_area_copy,
                footer.call(),
            )),
    )
}
