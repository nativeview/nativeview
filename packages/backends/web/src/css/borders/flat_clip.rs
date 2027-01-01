//! Flat-clipped isolated solid rounded borders (`BorderCornerJoin::FlatClip`), 2-word
//! layout-neutral [`EdgeStripe`]s, and layered `background-image` composition (`--nv-fb-img`,
//! `--nv-es-img`, `--nv-bg-img`).

use nativeview_abi::{ColorRgba, SEMANTIC_COLOR_COUNT};
use nativeview_store::{NodeId, NodeStore, Rgba, SemanticColorSlot};
use nativeview_tables::tables::{
    BackgroundFillRes, BackgroundFillView, BorderCornerJoin, BorderStyle, BoxBorders,
    CornerRadiusMode, CornerShapeKind, EdgeStripe, EdgeStripeSide, ResolvedBoxBorders, Visual,
    VisualRef,
};
use nativeview_tables::BoxShapeView;

use crate::css::box_shape::{
    BoxShapeWebTier, native_border_supports_condition, node_border_shape_for, write_border_color,
    write_custom_bg_and_state_var_decls,
};
use crate::css::tokens::write_semantic_color_var;
use crate::css::{write_background_shorthand, write_calc_px, write_px, WriteCss};

use super::{
    border_style_keyword, has_custom_dash_border, write_box_borders_sides_css,
    write_custom_border_decls, write_slot_or_rgba,
};

/// Side-slot mask (`[Top=0, Right/End=1, Bottom=2, Left/Start=3]`) of flat-clipped isolated solid
/// borders. Perpendicular adjacency is invariant under RTL, so LTR slot resolution is exact.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct FlatClipPlan {
    /// 4-bit mask of sides emitted as `border-box` flat-clipped gradients (`--nv-fb-*`).
    pub(crate) mask: u8,
    /// `true` when slots 1 and 3 use logical inline-end / inline-start (`--nv-rtl`).
    pub(crate) logical_inline: bool,
}

impl FlatClipPlan {
    #[inline]
    pub(crate) const fn is_active(self) -> bool {
        self.mask != 0
    }

    #[inline]
    pub(crate) const fn has_side(self, idx: usize) -> bool {
        idx < 4 && (self.mask & (1u8 << idx)) != 0
    }

    #[inline]
    pub(crate) const fn layer_count(self) -> u8 {
        self.mask.count_ones() as u8
    }
}

/// Returns `true` when the box can have rounded or shaped corners (explicit radius > 0, non-zero
/// `BoxShape`, or `CornerRadiusMode::Concentric`). Sharp `radius == 0` boxes stay on plain CSS.
#[inline]
pub(crate) fn has_rounded_or_shaped_corners(v: VisualRef<'_>, bs: Option<BoxShapeView<'_>>) -> bool {
    if v.corner_shape() == CornerShapeKind::Square && v.border_shape().is_none() {
        return false;
    }
    if v.corner_radius_mode() == CornerRadiusMode::Concentric {
        return true;
    }
    if let Some(shape) = bs {
        return match shape {
            BoxShapeView::None => false,
            BoxShapeView::Rect { corners } => corners.iter().any(|c| !c.radius.is_zero()),
            _ => true,
        };
    }
    v.border_radius().is_finite() && v.border_radius() > 0.0
}

/// Resolves `id`'s [`ResolvedBoxBorders`] through the shared `nativeview_tables` predicate with
/// active semantic palette colors.
pub(crate) fn resolve_node_borders_for_css(
    store: &NodeStore,
    id: NodeId,
    v: VisualRef<'_>,
    bb: Option<&BoxBorders>,
    is_rtl: bool,
) -> ResolvedBoxBorders {
    let palette = store.resolve_node_palette(id).map(|p| &p.colors);
    let base_color = if store.tokens().has_any_palette()
        && let Some(slot) = store
            .semantic_color_bindings(id)
            .map(|b| b.border_color)
            .filter(|s| s.is_some())
    {
        palette
            .and_then(|p| slot.resolve(p))
            .map_or(v.border_color(), Rgba::from)
    } else {
        v.border_color()
    };
    BoxBorders::resolve_with_join(
        v.border_width(),
        base_color,
        v.border_style(),
        bb,
        is_rtl,
        palette,
        v.border_corner_join() == BorderCornerJoin::FollowCurve,
    )
}

/// Evaluates [`FlatClipPlan`] strictly via [`ResolvedBoxBorders::has_any_flat_clipped_side`].
#[inline]
pub(crate) fn compute_flat_clip_plan(
    v: VisualRef<'_>,
    bs: Option<BoxShapeView<'_>>,
    bb: Option<&BoxBorders>,
    resolved_ltr: &ResolvedBoxBorders,
) -> FlatClipPlan {
    if v.border_corner_join() != BorderCornerJoin::FlatClip
        || !has_rounded_or_shaped_corners(v, bs)
        || !resolved_ltr.has_any_flat_clipped_side()
    {
        return FlatClipPlan::default();
    }
    let mut mask = 0u8;
    for i in 0..4 {
        if resolved_ltr.is_flat_clipped_side(i) {
            mask |= 1u8 << i;
        }
    }
    FlatClipPlan {
        mask,
        logical_inline: bb.is_some_and(|b| b.logical_inline),
    }
}

/// Returns `true` when at least one structurally present side is NOT handled by `flat_clip`.
#[inline]
pub(crate) fn has_non_flat_border_side(
    resolved: &ResolvedBoxBorders,
    flat_clip: FlatClipPlan,
) -> bool {
    (0..4).any(|i| resolved.side_present(i) && !flat_clip.has_side(i))
}

/// Returns `true` when `stripe` is a clear/invisible sentinel (e.g. `stripe-none`).
#[inline]
pub(crate) fn is_stripe_clear_or_invisible(stripe: EdgeStripe, has_palette: bool) -> bool {
    stripe.width_hundredths() == 0
        || (stripe.color.a() == 0 && !(has_palette && stripe.semantic_role.is_some()))
}

/// Active visible base [`EdgeStripe`] on `bb`, if any.
#[inline]
pub(crate) fn active_base_stripe(
    bb: Option<&BoxBorders>,
    has_palette: bool,
) -> Option<EdgeStripe> {
    bb.and_then(|b| b.stripe)
        .filter(|&s| !is_stripe_clear_or_invisible(s, has_palette))
}

/// Returns `true` when `id` must avoid the `background:` shorthand and route gradient fills
/// through `--nv-bg-img` so flat-clipped borders, edge stripes, and overlapping state rules
/// (`hover:bg-linear-*`, `aria-selected:stripe-*`) compose without clobbering each other.
pub(crate) fn node_uses_layered_bg(
    store: &NodeStore,
    id: NodeId,
    flat_clip: FlatClipPlan,
    has_edge_stripe: bool,
) -> bool {
    if flat_clip.is_active() || has_edge_stripe {
        return true;
    }
    if !nativeview_tables::usage::style_rules_used() || !nativeview_tables::usage::box_borders_used()
    {
        return false;
    }
    let Some(rules) = nativeview_tables::interaction::style_rules_of(store, id) else {
        return false;
    };
    let has_palette = store.tokens().has_any_palette();
    let vis = store.try_row::<Visual>(id);
    let bs = vis.and_then(|v| {
        nativeview_tables::usage::box_shape_used()
            .then(|| node_border_shape_for(store, Some(id), v))
            .flatten()
    });
    let base_can_round = vis.is_some_and(|v| has_rounded_or_shaped_corners(v, bs));
    for rv in rules.iter() {
        if rv
            .predicate
            .structural
            .contains(nativeview_tables::rules::StructuralFlags::CHILDREN_NOT_FIRST)
        {
            continue;
        }
        if let Some(rid) = rv.patch.get_res_id(Visual::BOX_BORDERS)
            && !rid.is_none()
            && let Some(bb_view) = store.resource::<BoxBorders>(rid)
        {
            if bb_view
                .stripe()
                .is_some_and(|s| !is_stripe_clear_or_invisible(s, has_palette))
            {
                return true;
            }
            if bb_view.has_sides()
                && (base_can_round
                    || rv
                        .patch
                        .get_prop(Visual::BORDER_RADIUS)
                        .is_some_and(|r| r.is_finite() && r > 0.0)
                    || rv
                        .patch
                        .get_res_id(Visual::BORDER_SHAPE)
                        .is_some_and(|r| !r.is_none())
                    || rv.patch.get_prop(Visual::CORNER_RADIUS_MODE)
                        == Some(CornerRadiusMode::Concentric))
            {
                return true;
            }
        }
        if rv.patch.get_prop(Visual::BORDER_CORNER_JOIN) == Some(BorderCornerJoin::FlatClip)
            && base_can_round
        {
            return true;
        }
    }
    false
}

#[inline]
pub(crate) const fn flat_side_css_prop(idx: usize, logical_inline: bool) -> &'static str {
    match (idx, logical_inline) {
        (0, _) => "border-top",
        (1, true) => "border-inline-end",
        (1, false) => "border-right",
        (2, _) => "border-bottom",
        (3, true) => "border-inline-start",
        _ => "border-left",
    }
}

#[inline]
const fn flat_side_gradient_dir(idx: usize, logical_inline: bool) -> &'static str {
    match (idx, logical_inline) {
        (0, _) => "180deg",
        (1, true) => "calc(270deg - 180deg * var(--nv-rtl,0))",
        (1, false) => "270deg",
        (2, _) => "0deg",
        (3, true) => "calc(90deg + 180deg * var(--nv-rtl,0))",
        _ => "90deg",
    }
}

#[inline]
pub(super) const fn flat_width_var(idx: usize) -> &'static str {
    match idx {
        0 => "--nv-fb-w0",
        1 => "--nv-fb-w1",
        2 => "--nv-fb-w2",
        _ => "--nv-fb-w3",
    }
}

#[inline]
pub(super) const fn flat_color_var(idx: usize) -> &'static str {
    match idx {
        0 => "--nv-fb-c0",
        1 => "--nv-fb-c1",
        2 => "--nv-fb-c2",
        _ => "--nv-fb-c3",
    }
}

#[inline]
pub(super) const fn stripe_direction_css(side: EdgeStripeSide) -> &'static str {
    match side {
        EdgeStripeSide::Top => "180deg",
        EdgeStripeSide::Right => "270deg",
        EdgeStripeSide::Bottom => "0deg",
        EdgeStripeSide::Left => "90deg",
        EdgeStripeSide::Start => "calc(90deg + 180deg * var(--nv-rtl,0))",
        EdgeStripeSide::End => "calc(270deg - 180deg * var(--nv-rtl,0))",
    }
}

#[inline]
pub(super) fn write_stripe_color_css(stripe: EdgeStripe, has_palette: bool, out: &mut String) {
    if has_palette
        && let Some(role) = stripe.semantic_role
        && usize::from(role) < SEMANTIC_COLOR_COUNT
    {
        let _ = write_semantic_color_var(SemanticColorSlot::role(role), out);
    } else {
        ColorRgba::from(stripe.color).write_css(out);
    }
}

pub(super) fn write_fb_img_decl(plan: FlatClipPlan, out: &mut String) {
    out.push_str("--nv-fb-img:");
    let mut first = true;
    for idx in 0..4 {
        if !plan.has_side(idx) {
            continue;
        }
        if !first {
            out.push(',');
        }
        first = false;
        out.push_str("linear-gradient(");
        out.push_str(flat_side_gradient_dir(idx, plan.logical_inline));
        out.push_str(",var(");
        out.push_str(flat_color_var(idx));
        out.push_str(") var(");
        out.push_str(flat_width_var(idx));
        out.push_str("),transparent var(");
        out.push_str(flat_width_var(idx));
        out.push_str("))");
    }
    out.push(';');
}

pub(super) fn write_es_img_decl(side: EdgeStripeSide, out: &mut String) {
    out.push_str("--nv-es-img:linear-gradient(");
    out.push_str(stripe_direction_css(side));
    out.push_str(",var(--nv-es-c) var(--nv-es-w),transparent var(--nv-es-w));");
}

/// Stacks the flat-clip, stripe and fill layers. `background-color` takes the clip of the last
/// layer, so that one stays `border-box`: the fill lies under a translucent border, as on a box
/// without a stripe and as on the native hosts. A gradient begins at the border too; from the
/// padding box it would repeat under the border.
pub(super) fn write_layered_bg_stack_css(fb_layers: u8, has_stripe: bool, out: &mut String) {
    match (fb_layers, has_stripe) {
        (0, false) => out.push_str("background-image:var(--nv-bg-img,none);background-origin:border-box;"),
        (_, false) => out.push_str(
            "background-image:var(--nv-fb-img),var(--nv-bg-img,none);background-origin:border-box;background-clip:border-box;",
        ),
        (0, true) => out.push_str(
            "background-image:var(--nv-es-img),var(--nv-bg-img,none);background-origin:padding-box,border-box;background-clip:padding-box,border-box;",
        ),
        (1, true) => out.push_str(
            "background-image:var(--nv-fb-img),var(--nv-es-img),var(--nv-bg-img,none);background-origin:border-box,padding-box,border-box;background-clip:border-box,padding-box,border-box;",
        ),
        (_, true) => out.push_str(
            "background-image:var(--nv-fb-img),var(--nv-es-img),var(--nv-bg-img,none);background-origin:border-box,border-box,padding-box,border-box;background-clip:border-box,border-box,padding-box,border-box;",
        ),
    }
}

/// Emits base background color and `--nv-bg-img` for a layered node (never `background:` shorthand).
fn write_layered_bg_base_css(
    store: &NodeStore,
    v: VisualRef<'_>,
    sem_bg: Option<SemanticColorSlot>,
    out: &mut String,
) {
    let mut wrote_bg_img = false;
    if nativeview_tables::usage::background_fill_used()
        && !v.background_fill().is_none()
        && let Some(fill) = store.resource::<BackgroundFillRes>(v.background_fill())
    {
        match fill {
            BackgroundFillView::Solid(_) | BackgroundFillView::WideSolid(_) => {
                out.push_str("background-color:");
                fill.write_css(out);
                out.push(';');
            }
            _ => {
                out.push_str("--nv-bg-img:");
                fill.write_css(out);
                out.push(';');
                wrote_bg_img = true;
            }
        }
    } else if let Some(slot) = sem_bg {
        out.push_str("background-color:");
        let _ = write_semantic_color_var(slot, out);
        out.push(';');
    } else if v.background() != Rgba::TRANSPARENT {
        out.push_str("background-color:");
        ColorRgba::from(v.background()).write_css(out);
        out.push(';');
    }
    if !wrote_bg_img {
        out.push_str("--nv-bg-img:none;");
    }
}

/// Emits base background, borders (including flat-clipped isolated sides and custom-hybrid
/// `--nv-bs-eff-bc` routing), and layout-neutral `EdgeStripe` declarations. Returns `true` when
/// `bs` has a native `@supports` upgrade condition (for `write_border_shape_node_decls`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_visual_bg_and_borders_css(
    store: &NodeStore,
    id: NodeId,
    v: VisualRef<'_>,
    sem: Option<nativeview_store::SemanticColorBindings>,
    bs: Option<BoxShapeView<'_>>,
    tier: BoxShapeWebTier,
    bb: Option<&BoxBorders>,
    concentric_chrome: bool,
    out: &mut String,
) -> bool {
    let has_palette = store.tokens().has_any_palette();
    let resolved_ltr = resolve_node_borders_for_css(store, id, v, bb, false);
    let flat_clip = compute_flat_clip_plan(v, bs, bb, &resolved_ltr);
    let base_stripe = active_base_stripe(bb, has_palette);
    let bg_layered = node_uses_layered_bg(store, id, flat_clip, base_stripe.is_some());
    let bg_slot = sem.map(|b| b.background).filter(|s| s.is_some());

    if bg_layered {
        write_layered_bg_base_css(store, v, bg_slot, out);
    } else if nativeview_tables::usage::background_fill_used()
        && !v.background_fill().is_none()
        && let Some(fill) = store.resource::<BackgroundFillRes>(v.background_fill())
    {
        write_background_shorthand(&fill, out);
    } else if nativeview_tables::usage::token_palette_used()
        && let Some(slot) = bg_slot
    {
        out.push_str("background:");
        let _ = write_semantic_color_var(slot, out);
        out.push(';');
    } else if v.background() != Rgba::TRANSPARENT {
        out.push_str("background:");
        ColorRgba::from(v.background()).write_css(out);
        out.push(';');
    }

    if nativeview_tables::usage::box_shape_used() && tier == BoxShapeWebTier::CustomHybrid {
        write_custom_bg_and_state_var_decls(store, id, v, out);
    }

    let b_style = v.border_style();
    let has_custom_dash = has_custom_dash_border(v, bb);
    let use_svg_border = tier == BoxShapeWebTier::CustomHybrid || has_custom_dash;
    let has_native_supports = tier == BoxShapeWebTier::CustomHybrid
        && bs.and_then(native_border_supports_condition).is_some();
    let has_non_flat = has_non_flat_border_side(&resolved_ltr, flat_clip);
    let all_borders_flat = flat_clip.is_active() && !has_non_flat;
    let use_eff_bc_var = has_native_supports && !has_custom_dash && !all_borders_flat;

    if v.border_width() > 0.0 && b_style != BorderStyle::None {
        out.push_str("border:");
        write_px(v.border_width(), out);
        out.push(' ');
        out.push_str(border_style_keyword(b_style));
        if all_borders_flat || (use_svg_border && !use_eff_bc_var) {
            out.push_str(" transparent;");
        } else if use_eff_bc_var {
            out.push_str(" var(--nv-bs-eff-bc,transparent);");
        } else if concentric_chrome {
            out.push_str(" var(--nv-bs-bc);");
        } else {
            out.push(' ');
            write_border_color(store, id, v, out);
            out.push(';');
        }
    } else if b_style != BorderStyle::Solid {
        out.push_str("border-style:");
        out.push_str(border_style_keyword(b_style));
        out.push(';');
        if v.border_width() > 0.0 {
            // For a rule that draws it.
            out.push_str("border-width:");
            write_px(v.border_width(), out);
            out.push(';');
        }
    }

    let border_shorthand_emitted = v.border_width() > 0.0
        && b_style != BorderStyle::None
        && !use_svg_border
        && !concentric_chrome;
    if !border_shorthand_emitted {
        let colored =
            v.border_color() != Rgba::TRANSPARENT || sem.is_some_and(|b| b.border_color.is_some());
        if use_eff_bc_var {
            if v.border_width() <= 0.0 || b_style == BorderStyle::None {
                out.push_str("border-color:var(--nv-bs-eff-bc,transparent);");
            }
        } else if use_svg_border {
            if !all_borders_flat && bb.is_some_and(|b| b.has_sides()) {
                out.push_str("border-color:transparent;");
            }
        } else if colored {
            out.push_str("border-color:");
            if concentric_chrome {
                out.push_str("var(--nv-bs-bc)");
            } else {
                write_border_color(store, id, v, out);
            }
            out.push(';');
        }
    }

    if nativeview_tables::usage::box_borders_used()
        && let Some(borders) = bb
    {
        write_box_borders_sides_css(borders, b_style, has_palette, has_custom_dash, flat_clip.mask, out);
    }

    if flat_clip.is_active() {
        for idx in 0..4 {
            if !flat_clip.has_side(idx) {
                continue;
            }
            let w = resolved_ltr.sides[idx].width;
            out.push_str(flat_side_css_prop(idx, flat_clip.logical_inline));
            out.push(':');
            write_px(w, out);
            out.push_str(" solid transparent;");
            out.push_str(flat_width_var(idx));
            out.push(':');
            write_calc_px(w, out);
            out.push(';');
            out.push_str(flat_color_var(idx));
            out.push(':');
            if let Some(b) = bb
                && b.side_color_mask.has_side(idx)
            {
                write_slot_or_rgba(b.semantic_slots[idx], b.colors[idx], has_palette, out);
            } else {
                write_border_color(store, id, v, out);
            }
            out.push(';');
        }
        write_fb_img_decl(flat_clip, out);
    }

    if let Some(st) = base_stripe {
        out.push_str("--nv-es-w:");
        write_calc_px(st.width, out);
        out.push_str(";--nv-es-c:");
        write_stripe_color_css(st, has_palette, out);
        out.push(';');
        write_es_img_decl(st.side, out);
    }

    if bg_layered {
        write_layered_bg_stack_css(flat_clip.layer_count(), base_stripe.is_some(), out);
    }

    if use_svg_border || concentric_chrome {
        write_custom_border_decls(store, id, v, bb, has_custom_dash, out);
    }

    has_native_supports
}
