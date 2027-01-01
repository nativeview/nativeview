//! State & conditional patch transitions for flat-clipped isolated solid rounded borders,
//! 2-word [`EdgeStripe`]s, and layered `--nv-bg-img` background fills.

use nativeview_abi::ColorRgba;
use nativeview_store::{
    prop_written, NodeStore, ResourceId, Rgba, RowPatchView, SemanticColorSlot, Word,
};
use nativeview_tables::tables::{
    BackgroundFillView, BorderCornerJoin, BorderStyle, BoxBorders, CornerRadiusMode,
    CornerShapeKind, ResolvedBoxBorders, Visual,
};
use nativeview_tables::BoxShapeView;

use crate::css::box_shape::{active_box_shape, write_border_color};
use crate::css::tokens::write_semantic_color_var;
use crate::css::{canonical_f32, write_calc_px, write_px, WriteCss};
use crate::patch_css::{sink, PatchNodeCtx};

use super::flat_clip::{
    active_base_stripe, flat_color_var, flat_side_css_prop, flat_width_var,
    is_stripe_clear_or_invisible, write_es_img_decl, write_fb_img_decl, write_layered_bg_stack_css,
    write_stripe_color_css, FlatClipPlan,
};
use super::{border_style_keyword, load_box_borders, write_box_borders_sides_css, write_slot_or_rgba};

/// Emits a `BackgroundFill` state patch onto a layered node without wiping `--nv-fb-img` / `--nv-es-img`.
pub(crate) fn write_layered_bg_fill_patch(fill: &BackgroundFillView<'_>, out: &mut String) {
    match *fill {
        BackgroundFillView::Solid(_) | BackgroundFillView::WideSolid(_) => {
            out.push_str("--nv-bg-img:none;background-color:");
            fill.write_css(out);
            out.push(';');
        }
        _ => {
            out.push_str("background-color:transparent;--nv-bg-img:");
            fill.write_css(out);
            out.push(';');
        }
    }
}

/// Pre-evaluated post-patch border state for flat-clipped state/conditional transitions.
pub(crate) struct PatchBorderPlan {
    pub(crate) prev_flat: FlatClipPlan,
    pub(crate) next_flat: FlatClipPlan,
    /// The patch takes the borders of single sides away: all four are the plain border again.
    pub(crate) sides_cleared: bool,
    pub(crate) eff_resolved: ResolvedBoxBorders,
    pub(crate) eff_bb: BoxBorders,
    pub(crate) scalar_color_patched: bool,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_patch_border_plan(
    vw: &[Word],
    vm: &[u32],
    has_v: bool,
    border_sem: Option<SemanticColorSlot>,
    border_shape_id: Option<ResourceId>,
    patch_bb: Option<&BoxBorders>,
    sides_cleared: bool,
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
) -> PatchBorderPlan {
    let prev_flat = node.flat_clip;
    let wrote_w = has_v && prop_written(vm, Visual::BORDER_WIDTH);
    let wrote_c = border_sem.is_some() || (has_v && prop_written(vm, Visual::BORDER_COLOR));
    let wrote_s = has_v && prop_written(vm, Visual::BORDER_STYLE);
    let wrote_j = has_v && prop_written(vm, Visual::BORDER_CORNER_JOIN);
    let wrote_r = has_v && prop_written(vm, Visual::BORDER_RADIUS);
    let wrote_cs = has_v && prop_written(vm, Visual::CORNER_SHAPE);
    let wrote_mode = has_v && prop_written(vm, Visual::CORNER_RADIUS_MODE);
    let touched = wrote_w
        || wrote_c
        || wrote_s
        || wrote_j
        || wrote_r
        || wrote_cs
        || wrote_mode
        || border_shape_id.is_some()
        || sides_cleared
        || patch_bb.is_some_and(|b| b.has_sides());

    if !touched {
        return PatchBorderPlan {
            prev_flat,
            next_flat: prev_flat,
            sides_cleared,
            eff_resolved: BoxBorders::resolve(
                0.0,
                Rgba::TRANSPARENT,
                BorderStyle::Solid,
                None,
                false,
                None,
            ),
            eff_bb: BoxBorders::EMPTY,
            scalar_color_patched: false,
        };
    }

    let base_vis = store.zip(node.node_id).and_then(|(s, id)| s.try_row::<Visual>(id));
    let palette = store
        .zip(node.node_id)
        .and_then(|(s, id)| s.resolve_node_palette(id))
        .map(|p| &p.colors);
    let has_palette = store.is_some_and(|s| s.tokens().has_any_palette());

    let eff_w = if wrote_w {
        canonical_f32(Visual::BORDER_WIDTH.get(vw)).max(0.0)
    } else {
        base_vis.map_or(0.0, |v| v.border_width())
    };
    let eff_style = if wrote_s {
        Visual::BORDER_STYLE.get(vw)
    } else {
        base_vis.map_or(BorderStyle::Solid, |v| v.border_style())
    };
    let eff_color = if let Some(slot) = border_sem {
        palette
            .and_then(|p| slot.resolve(p))
            .map_or(Rgba::new(0, 0, 0, 255), Rgba::from)
    } else if has_v && prop_written(vm, Visual::BORDER_COLOR) {
        Visual::BORDER_COLOR.get(vw)
    } else if let (Some(s), Some(id), Some(v)) = (store, node.node_id, base_vis) {
        if has_palette
            && let Some(slot) = s
                .semantic_color_bindings(id)
                .map(|b| b.border_color)
                .filter(|sl| sl.is_some())
        {
            palette
                .and_then(|p| slot.resolve(p))
                .map_or(v.border_color(), Rgba::from)
        } else {
            v.border_color()
        }
    } else {
        Rgba::TRANSPARENT
    };
    let eff_join = if wrote_j {
        Visual::BORDER_CORNER_JOIN.get(vw)
    } else {
        base_vis.map_or(BorderCornerJoin::FlatClip, |v| v.border_corner_join())
    };
    let eff_radius = if wrote_r {
        canonical_f32(Visual::BORDER_RADIUS.get(vw)).max(0.0)
    } else {
        base_vis.map_or(0.0, |v| v.border_radius())
    };
    let eff_cs = if wrote_cs {
        Visual::CORNER_SHAPE.get(vw)
    } else {
        base_vis.map_or(CornerShapeKind::Round, |v| v.corner_shape())
    };
    let eff_mode = if wrote_mode {
        Visual::CORNER_RADIUS_MODE.get(vw)
    } else {
        base_vis.map_or(CornerRadiusMode::Explicit, |v| v.corner_radius_mode())
    };
    let eff_shape_res = border_shape_id
        .or_else(|| base_vis.map(|v| v.border_shape()))
        .unwrap_or(ResourceId::NONE);
    let eff_shape = store
        .filter(|_| nativeview_tables::usage::box_shape_used() && !eff_shape_res.is_none())
        .and_then(|s| active_box_shape(s, eff_shape_res));

    let eff_can_round = if eff_cs == CornerShapeKind::Square && eff_shape_res.is_none() {
        false
    } else if eff_mode == CornerRadiusMode::Concentric {
        true
    } else if let Some(shape) = eff_shape {
        match shape {
            BoxShapeView::None => false,
            BoxShapeView::Rect { corners } => corners.iter().any(|c| !c.radius.is_zero()),
            _ => true,
        }
    } else {
        eff_radius.is_finite() && eff_radius > 0.0
    };

    let mut eff_bb = store
        .zip(base_vis)
        .and_then(|(s, v)| load_box_borders(s, v.box_borders()))
        .unwrap_or(BoxBorders::EMPTY);
    if wrote_w {
        eff_bb.clear_side_widths();
    }
    if wrote_c {
        eff_bb.clear_side_colors();
    }
    if wrote_s {
        eff_bb.clear_side_styles();
    }
    if sides_cleared {
        eff_bb = BoxBorders::EMPTY;
    }
    if let Some(pb) = patch_bb {
        eff_bb.merge_from(pb, false);
    }

    let eff_resolved = BoxBorders::resolve_with_join(
        eff_w,
        eff_color,
        eff_style,
        Some(&eff_bb),
        false,
        palette,
        eff_join == BorderCornerJoin::FollowCurve,
    );
    let next_flat = if eff_join == BorderCornerJoin::FlatClip
        && eff_can_round
        && eff_resolved.has_any_flat_clipped_side()
    {
        let mut mask = 0u8;
        for i in 0..4 {
            if eff_resolved.is_flat_clipped_side(i) {
                mask |= 1u8 << i;
            }
        }
        FlatClipPlan { mask, logical_inline: eff_bb.logical_inline }
    } else {
        FlatClipPlan::default()
    };

    PatchBorderPlan {
        prev_flat,
        next_flat,
        sides_cleared,
        eff_resolved,
        eff_bb,
        scalar_color_patched: wrote_c,
    }
}

/// Emits per-side borders, flat-clipped state transitions (A/B/C/D), and `EdgeStripe` /
/// `stripe-none` patch declarations without clobbering background layers or double-painting.
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_patch_borders_and_stripe(
    plan: &PatchBorderPlan,
    vw: &[Word],
    vm: &[u32],
    has_v: bool,
    border_sem: Option<SemanticColorSlot>,
    patch_bb: Option<&BoxBorders>,
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
    out: &mut String,
    restored: &mut String,
) {
    let has_palette = store.is_some_and(|s| s.tokens().has_any_palette());
    let base_vis = store.zip(node.node_id).and_then(|(s, nid)| s.try_row::<Visual>(nid));
    let eff_style = if has_v && prop_written(vm, Visual::BORDER_STYLE) {
        Visual::BORDER_STYLE.get(vw)
    } else {
        base_vis.map_or(BorderStyle::Solid, |v| v.border_style())
    };
    let suppress_dash_colors = node.custom_dash || patch_bb.is_some_and(|b| b.dash.is_some());

    let prev = plan.prev_flat;
    let next = plan.next_flat;
    let mut emitted_bg_stack = false;
    let said = |says: &dyn Fn(RowPatchView<'_>) -> bool| node.any_rule(store, says);
    let style_below = !(has_v && prop_written(vm, Visual::BORDER_STYLE))
        && said(&|rule| rule.get_prop(Visual::BORDER_STYLE).is_some());
    if plan.sides_cleared {
        let width_below = !(has_v && prop_written(vm, Visual::BORDER_WIDTH))
            && said(&|rule| rule.get_prop(Visual::BORDER_WIDTH).is_some());
        let out_width = sink(width_below, out, restored);
        out_width.push_str("border-width:");
        write_px(
            if has_v && prop_written(vm, Visual::BORDER_WIDTH) {
                canonical_f32(Visual::BORDER_WIDTH.get(vw)).max(0.0)
            } else {
                base_vis.map_or(0.0, |v| v.border_width()).max(0.0)
            },
            out_width,
        );
        out_width.push(';');
        let out_style = sink(style_below, out, restored);
        out_style.push_str("border-style:");
        out_style.push_str(border_style_keyword(eff_style));
        out_style.push(';');
        if !node.var_border_color && !plan.scalar_color_patched
            && let (Some(s), Some(id), Some(v)) = (store, node.node_id, base_vis)
        {
            let out = sink(said(&|rule| rule.get_prop(Visual::BORDER_COLOR).is_some()), out, restored);
            out.push_str("border-color:");
            write_border_color(s, id, v, out);
            out.push(';');
        }
    }
    // The style of a side that only has a width comes from the line around the box.
    let line_style = if style_below { BorderStyle::None } else { eff_style };
    if let Some(bb) = patch_bb.filter(|_| style_below) {
        for idx in (0..4).filter(|&i| bb.side_width_mask.has_side(i) && !bb.side_style_mask.has_side(i)) {
            restored.push_str(flat_side_css_prop(idx, bb.logical_inline));
            restored.push_str("-style:");
            restored.push_str(border_style_keyword(eff_style));
            restored.push(';');
        }
    }

    let patch_stripe = patch_bb.and_then(|b| b.stripe);
    let stripe_will_be_active = match patch_stripe {
        Some(s) => !is_stripe_clear_or_invisible(s, has_palette),
        None => node.has_edge_stripe,
    };

    if prev == next {
        if !next.is_active() {
            if let Some(bb) = patch_bb {
                write_box_borders_sides_css(bb, line_style, has_palette, suppress_dash_colors, 0, out);
            }
        } else {
            if let Some(bb) = patch_bb {
                write_box_borders_sides_css(
                    bb,
                    line_style,
                    has_palette,
                    suppress_dash_colors,
                    next.mask,
                    out,
                );
                for idx in 0..4 {
                    if !next.has_side(idx) {
                        continue;
                    }
                    if bb.side_width_mask.has_side(idx) {
                        let w = bb.widths[idx].max(0.0);
                        out.push_str(flat_side_css_prop(idx, next.logical_inline));
                        out.push_str("-width:");
                        write_px(w, out);
                        out.push(';');
                        out.push_str(flat_width_var(idx));
                        out.push(':');
                        write_calc_px(w, out);
                        out.push(';');
                    }
                    if bb.side_color_mask.has_side(idx) {
                        out.push_str(flat_color_var(idx));
                        out.push(':');
                        write_slot_or_rgba(bb.semantic_slots[idx], bb.colors[idx], has_palette, out);
                        out.push(';');
                    }
                }
            }
            if has_v && prop_written(vm, Visual::BORDER_WIDTH) {
                let w = canonical_f32(Visual::BORDER_WIDTH.get(vw)).max(0.0);
                for idx in 0..4 {
                    if next.has_side(idx)
                        && !patch_bb.is_some_and(|b| b.side_width_mask.has_side(idx))
                    {
                        out.push_str(flat_width_var(idx));
                        out.push(':');
                        write_calc_px(w, out);
                        out.push(';');
                    }
                }
            }
            if plan.scalar_color_patched {
                for idx in 0..4 {
                    if next.has_side(idx)
                        && !patch_bb.is_some_and(|b| b.side_color_mask.has_side(idx))
                    {
                        out.push_str(flat_color_var(idx));
                        out.push(':');
                        write_patch_scalar_border_color(vw, border_sem, out);
                        out.push(';');
                    }
                }
            }
        }
    } else if !next.is_active() {
        out.push_str(if prev.layer_count() >= 2 {
            "--nv-fb-img:none,none;"
        } else {
            "--nv-fb-img:none;"
        });
        if let Some(bb) = patch_bb {
            write_box_borders_sides_css(bb, line_style, has_palette, suppress_dash_colors, 0, out);
        }
        if !suppress_dash_colors {
            for idx in 0..4 {
                if !prev.has_side(idx) {
                    continue;
                }
                let still_visible = plan.eff_resolved.side_present(idx)
                    && plan.eff_resolved.sides[idx].color.a() > 0;
                let patch_colored_side = plan.scalar_color_patched
                    || patch_bb.is_some_and(|b| b.side_color_mask.has_side(idx));
                if still_visible && !patch_colored_side {
                    out.push_str(flat_side_css_prop(idx, prev.logical_inline));
                    out.push_str("-color:var(");
                    out.push_str(flat_color_var(idx));
                    out.push_str(");");
                }
            }
        }
    } else {
        if let Some(bb) = patch_bb {
            write_box_borders_sides_css(
                bb,
                line_style,
                has_palette,
                suppress_dash_colors,
                next.mask,
                out,
            );
        }
        if !suppress_dash_colors {
            for idx in 0..4 {
                if prev.has_side(idx) && !next.has_side(idx) {
                    let still_visible = plan.eff_resolved.side_present(idx)
                        && plan.eff_resolved.sides[idx].color.a() > 0;
                    let patch_colored_side = plan.scalar_color_patched
                        || patch_bb.is_some_and(|b| b.side_color_mask.has_side(idx));
                    if still_visible && !patch_colored_side {
                        out.push_str(flat_side_css_prop(idx, prev.logical_inline));
                        out.push_str("-color:var(");
                        out.push_str(flat_color_var(idx));
                        out.push_str(");");
                    }
                }
            }
        }
        for idx in 0..4 {
            if !next.has_side(idx) {
                continue;
            }
            let w = plan.eff_resolved.sides[idx].width;
            out.push_str(flat_side_css_prop(idx, next.logical_inline));
            out.push(':');
            write_px(w, out);
            out.push_str(" solid transparent;");
            out.push_str(flat_width_var(idx));
            out.push(':');
            write_calc_px(w, out);
            out.push(';');
            out.push_str(flat_color_var(idx));
            out.push(':');
            if plan.eff_bb.side_color_mask.has_side(idx) {
                write_slot_or_rgba(
                    plan.eff_bb.semantic_slots[idx],
                    plan.eff_bb.colors[idx],
                    has_palette,
                    out,
                );
            } else if plan.scalar_color_patched {
                write_patch_scalar_border_color(vw, border_sem, out);
            } else if let (Some(s), Some(id), Some(v)) = (store, node.node_id, base_vis) {
                write_border_color(s, id, v, out);
            } else {
                ColorRgba::from(plan.eff_resolved.sides[idx].color).write_css(out);
            }
            out.push(';');
        }
        write_fb_img_decl(next, out);
        write_layered_bg_stack_css(next.layer_count(), stripe_will_be_active, out);
        emitted_bg_stack = true;
    }

    if let Some(st) = patch_stripe {
        if is_stripe_clear_or_invisible(st, has_palette) {
            out.push_str("--nv-es-w:0px;--nv-es-c:transparent;");
        } else {
            let base_stripe = store
                .zip(base_vis)
                .and_then(|(s, v)| load_box_borders(s, v.box_borders()))
                .and_then(|b| active_base_stripe(Some(&b), has_palette));
            let (emit_w, emit_c, emit_img) = match base_stripe {
                Some(bs) if node.has_edge_stripe => {
                    let w_diff = st.width_hundredths() != bs.width_hundredths();
                    let c_diff = st.color != bs.color || st.semantic_role != bs.semantic_role;
                    let s_diff = st.side != bs.side;
                    let both_same = !w_diff && !c_diff && !s_diff;
                    (w_diff || both_same, c_diff || both_same, s_diff)
                }
                _ => (true, true, true),
            };
            if emit_w {
                out.push_str("--nv-es-w:");
                write_calc_px(st.width, out);
                out.push(';');
            }
            if emit_c {
                out.push_str("--nv-es-c:");
                write_stripe_color_css(st, has_palette, out);
                out.push(';');
            }
            if emit_img {
                write_es_img_decl(st.side, out);
            }
            if !node.has_edge_stripe && !emitted_bg_stack {
                write_layered_bg_stack_css(next.layer_count(), true, out);
            }
        }
    }
}

#[inline]
fn write_patch_scalar_border_color(
    vw: &[Word],
    border_sem: Option<SemanticColorSlot>,
    out: &mut String,
) {
    if let Some(slot) = border_sem {
        let _ = write_semantic_color_var(slot, out);
    } else {
        ColorRgba::from(Visual::BORDER_COLOR.get(vw)).write_css(out);
    }
}
