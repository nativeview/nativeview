//! Transitive definite containing-block basis resolution and replaced-element `min_*` ratio
//! transfer (`P2-2`), extracted from `sizing_ratio.rs` to keep every module cleanly `< 650` lines.

use nativeview_layout::{AvailableSpace, MAX_TREE_DEPTH, Size};
use nativeview_layout::responsive::scope::committed_container_scope;
use nativeview_store::{Length, NodeId};
use nativeview_tables::Transform2D;
use nativeview_tables::tables::{
    Accessibility, AriaRole, BoxBorders, BoxSizing, Display, Position, Transform, Visual,
};

use crate::responsive::resolve_len_against_basis;
use crate::sizing::{
    HeightDefiniteness, YogaLayoutCtx, is_stretched_row_item, layout_parent_is_column,
    layout_parent_of, parent_height_definiteness,
};
use crate::width_sizing::{WidthDefiniteness, is_stretched_col_item, parent_width_definiteness};

#[derive(Clone, Copy)]
enum AxisStep {
    Dim,
    MinMaxPin,
    FlexBasis,
    Stretched,
    OofInsets,
}

#[inline]
fn cq_of(ctx: &YogaLayoutCtx<'_>, id: NodeId) -> (f32, f32) {
    if ctx.resp.has_container_nodes {
        let env = committed_container_scope(&ctx.resp.container_scopes, id).env;
        (
            env.inline_pt.unwrap_or(ctx.resp.media_env.width_pt),
            env.size_pt.map_or(ctx.resp.media_env.height_pt, |(_, h)| h),
        )
    } else {
        (ctx.resp.media_env.width_pt, ctx.resp.media_env.height_pt)
    }
}

#[inline]
fn rtl_of(resolved_rtl: &[bool], id: NodeId) -> bool {
    resolved_rtl.get(id.index()).copied().unwrap_or(false)
}

#[inline]
fn resolve_borders_of(ctx: &YogaLayoutCtx<'_>, id: NodeId, rtl: bool) -> [f32; 4] {
    ctx.with_resolved_layout(id, |_, r| {
        if let Some(r) = r {
            BoxBorders::resolve_layout_widths(r.border_width, r.border_style, r.box_borders.as_ref(), rtl)
        } else if let Some(vis) = ctx.store.try_row::<Visual>(id) {
            let bbs = (!vis.box_borders().is_none())
                .then(|| ctx.store.resource::<BoxBorders>(vis.box_borders()).map(|v| v.to_owned()))
                .flatten();
            BoxBorders::resolve_layout_widths(vis.border_width(), vis.border_style(), bbs.as_ref(), rtl)
        } else {
            [0.0; 4]
        }
    })
}

#[inline]
fn oof_cb_of(ctx: &YogaLayoutCtx<'_>, id: NodeId, is_fixed: bool) -> NodeId {
    let mut cur = ctx.store.parent(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(p) = cur.filter(|&p| ctx.store.is_live(p)) else {
            return ctx.active_root;
        };
        if p == ctx.active_root {
            return p;
        }
        if !ctx.store.is_inline(p) {
            let is_cb = ctx.with_resolved_layout(p, |l, r| {
                if l.is_some_and(|l| l.display() == Display::Contents) {
                    return false;
                }
                let has_tf = r.map_or_else(
                    || {
                        ctx.store
                            .try_row::<Transform>(p)
                            .is_some_and(|t| Transform2D::from_ref(t).establishes_containing_block())
                    },
                    |r| r.has_transform,
                );
                if is_fixed {
                    has_tf
                } else {
                    has_tf
                        || ctx.top_layer.is_hoisted(p)
                        || l.is_some_and(|l| l.position() != Position::Static)
                        || ctx
                            .store
                            .try_row::<Accessibility>(p)
                            .is_some_and(|a| a.role() == Some(AriaRole::ListItem))
                }
            });
            if is_cb {
                return p;
            }
        }
        cur = ctx.store.parent(p).filter(|&gp| gp != p);
    }
    ctx.active_root
}

#[inline]
fn node_pad_border_axis(
    ctx: &YogaLayoutCtx<'_>,
    resolved_rtl: &[bool],
    p: NodeId,
    vertical: bool,
    parent_w_basis: Option<f32>,
) -> (f32, f32) {
    let media = &ctx.resp.media_env;
    let cq = cq_of(ctx, p);
    let rtl = rtl_of(resolved_rtl, p);
    let [bt, br, bb, bl] = resolve_borders_of(ctx, p, rtl);
    let border = if vertical { bt + bb } else { bl + br };
    let pad = ctx.with_resolved_layout(p, |l, r| {
        let Some(l) = l else { return 0.0 };
        let edge = |len: Length| {
            resolve_len_against_basis(ctx.store, l, r, len, media, cq, parent_w_basis)
                .map_or(0.0, |v| v.max(0.0))
        };
        if vertical {
            edge(l.padding_top()) + edge(l.padding_bottom())
        } else {
            let (log_l, log_r) = if l.padding_inline_logical() && rtl {
                (edge(l.padding_right()), edge(l.padding_left()))
            } else {
                (edge(l.padding_left()), edge(l.padding_right()))
            };
            let ex_l = if l.padding_phys_left().is_finite() { l.padding_phys_left().max(0.0) } else { 0.0 };
            let ex_r = if l.padding_phys_right().is_finite() { l.padding_phys_right().max(0.0) } else { 0.0 };
            log_l + ex_l + log_r + ex_r
        }
    });
    (pad, border)
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn node_inner_axis_from_outer(
    ctx: &YogaLayoutCtx<'_>,
    resolved_rtl: &[bool],
    p: NodeId,
    vertical: bool,
    outer_px: f32,
    val_is_border_box: bool,
    parent_w_basis: Option<f32>,
    is_oof_cb: bool,
) -> f32 {
    let (pad, border) = node_pad_border_axis(ctx, resolved_rtl, p, vertical, parent_w_basis);
    if is_oof_cb {
        if val_is_border_box {
            (outer_px - border).max(0.0)
        } else {
            (outer_px + pad).max(0.0)
        }
    } else if val_is_border_box {
        (outer_px - pad - border).max(0.0)
    } else {
        outer_px.max(0.0)
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn clamp_ancestor_outer(
    ctx: &YogaLayoutCtx<'_>,
    resolved_rtl: &[bool],
    p: NodeId,
    vertical: bool,
    val: f32,
    val_is_border_box: bool,
    basis: Option<f32>,
    parent_w_basis: Option<f32>,
) -> f32 {
    let media = &ctx.resp.media_env;
    let cq = cq_of(ctx, p);
    let is_cb = ctx.with_layout(p, |l| l.is_some_and(|l| l.box_sizing() == BoxSizing::ContentBox));
    let adj = if val_is_border_box && is_cb {
        let (pad, border) = node_pad_border_axis(ctx, resolved_rtl, p, vertical, parent_w_basis);
        pad + border
    } else {
        0.0
    };
    ctx.with_resolved_layout(p, |l, r| {
        let Some(l) = l else { return val.max(0.0) };
        let (min_l, max_l) = if vertical {
            (l.min_height(), l.max_height())
        } else {
            (l.min_width(), l.max_width())
        };
        let mut out = val.max(0.0);
        if let Some(mx) = resolve_len_against_basis(ctx.store, l, r, max_l, media, cq, basis) {
            out = out.min((mx + adj).max(0.0));
        }
        if let Some(mn) = resolve_len_against_basis(ctx.store, l, r, min_l, media, cq, basis) {
            out = out.max((mn + adj).max(0.0));
        }
        out
    })
}

/// Transitively resolves the definite containing-block content size along `vertical` up the
/// ancestor chain (`P2-2`), honoring per-ancestor `cq`/RTL, `min_*`/`max_*` clamps, `%` padding
/// (against parent width basis), `min >= max` pins, definite `flex-basis`, stretched flex items,
/// and OOF opposing insets — with zero heap allocations.
fn parent_definite_axis_basis(
    ctx: &YogaLayoutCtx<'_>,
    resolved_rtl: &[bool],
    id: NodeId,
    vertical: bool,
    avail: AvailableSpace,
    depth_budget: u8,
) -> Option<f32> {
    if depth_budget == 0 {
        return match avail {
            AvailableSpace::Definite(v) if v.is_finite() => Some(v.max(0.0)),
            _ => None,
        };
    }
    let media = &ctx.resp.media_env;
    let mut chain = [(NodeId::NULL, AxisStep::Dim, false); MAX_TREE_DEPTH];
    let mut len = 0usize;
    let mut cur = layout_parent_of(ctx, id);
    let mut next_is_oof_cb = false;
    let mut base: Option<f32> = None;

    while let Some(p) = cur {
        if p == ctx.active_root {
            let cq = cq_of(ctx, p);
            let explicit_root = ctx.with_resolved_layout(p, |l, r| {
                let l = l?;
                let (dim, min_l, max_l) = if vertical {
                    (l.height(), l.min_height(), l.max_height())
                } else {
                    (l.width(), l.min_width(), l.max_width())
                };
                let is_bb = l.box_sizing() == BoxSizing::BorderBox;
                if let Some(px) = resolve_len_against_basis(ctx.store, l, r, dim, media, cq, None) {
                    let cl = clamp_ancestor_outer(ctx, resolved_rtl, p, vertical, px, is_bb, None, Some(media.width_pt));
                    return Some((cl, is_bb));
                }
                if !min_l.is_auto() && !max_l.is_auto()
                    && let (Some(lo), Some(hi)) = (
                        resolve_len_against_basis(ctx.store, l, r, min_l, media, cq, None),
                        resolve_len_against_basis(ctx.store, l, r, max_l, media, cq, None),
                    )
                    && hi <= lo
                {
                    return Some((lo.max(0.0), is_bb));
                }
                None
            });
            if let Some((outer, is_bb)) = explicit_root {
                base = Some(node_inner_axis_from_outer(
                    ctx, resolved_rtl, p, vertical, outer, is_bb, Some(media.width_pt), next_is_oof_cb,
                ));
                break;
            }
            if !vertical && ctx.root_width_is_fit_content {
                break;
            }
            let vp = if vertical { media.height_pt } else { media.width_pt };
            base = Some(node_inner_axis_from_outer(
                ctx, resolved_rtl, p, vertical, vp, true, Some(media.width_pt), next_is_oof_cb,
            ));
            break;
        }
        let cq = cq_of(ctx, p);
        let step_choice = ctx.with_resolved_layout(p, |l, r| {
            let l = l?;
            let (dim, min_l, max_l) = if vertical {
                (l.height(), l.min_height(), l.max_height())
            } else {
                (l.width(), l.min_width(), l.max_width())
            };
            let is_bb = l.box_sizing() == BoxSizing::BorderBox;
            let is_oof = matches!(l.position(), Position::Absolute | Position::Fixed)
                || ctx.top_layer.is_hoisted(p);
            let oof_cb = is_oof.then(|| {
                if ctx.top_layer.is_hoisted(p) {
                    ctx.active_root
                } else {
                    oof_cb_of(ctx, p, l.position() == Position::Fixed)
                }
            });
            let has_pct_mm = min_l.is_percent()
                || min_l.calc_slot().is_some()
                || max_l.is_percent()
                || max_l.calc_slot().is_some();
            let has_pct_pad = if vertical {
                l.padding_top().is_percent() || l.padding_bottom().is_percent()
            } else {
                l.padding_left().is_percent() || l.padding_right().is_percent()
            };
            let pad_needs_basis = has_pct_pad && (is_bb || next_is_oof_cb);
            if let Some(px) = resolve_len_against_basis(ctx.store, l, r, dim, media, cq, None) {
                if !has_pct_mm && !pad_needs_basis {
                    return Some(Ok((clamp_ancestor_outer(ctx, resolved_rtl, p, vertical, px, is_bb, None, None), is_bb)));
                }
                return Some(Err((AxisStep::Dim, oof_cb)));
            }
            if dim.is_percent() || dim.calc_slot().is_some() {
                return Some(Err((AxisStep::Dim, oof_cb)));
            }
            if !min_l.is_auto() && !max_l.is_auto() {
                if !has_pct_mm
                    && let (Some(lo), Some(hi)) = (
                        resolve_len_against_basis(ctx.store, l, r, min_l, media, cq, None),
                        resolve_len_against_basis(ctx.store, l, r, max_l, media, cq, None),
                    )
                    && hi <= lo
                {
                    if !pad_needs_basis {
                        return Some(Ok((lo.max(0.0), is_bb)));
                    }
                    return Some(Err((AxisStep::MinMaxPin, oof_cb)));
                }
                if has_pct_mm {
                    return Some(Err((AxisStep::MinMaxPin, oof_cb)));
                }
            }
            if is_oof {
                let (s_in, e_in) = if vertical {
                    (l.inset_top(), l.inset_bottom())
                } else {
                    (l.inset_left(), l.inset_right())
                };
                if !s_in.is_auto() && !e_in.is_auto() {
                    return Some(Err((AxisStep::OofInsets, oof_cb)));
                }
                return None;
            }
            let parent_is_col = layout_parent_is_column(ctx, p);
            if parent_is_col == vertical
                && !l.flex_basis().is_auto()
                && !l.flex_basis().is_intrinsic_keyword()
                && l.flex_grow() == 0.0
                && l.flex_shrink() == 0.0
            {
                if let Some(fb) = resolve_len_against_basis(ctx.store, l, r, l.flex_basis(), media, cq, None)
                    && !has_pct_mm
                    && !pad_needs_basis
                {
                    return Some(Ok((clamp_ancestor_outer(ctx, resolved_rtl, p, vertical, fb, is_bb, None, None), is_bb)));
                }
                return Some(Err((AxisStep::FlexBasis, None)));
            }
            let stretched = if vertical {
                is_stretched_row_item(ctx, p)
            } else {
                is_stretched_col_item(ctx, p)
            };
            if stretched {
                return Some(Err((AxisStep::Stretched, None)));
            }
            None
        });

        match step_choice {
            Some(Ok((outer, is_bb))) => {
                base = Some(node_inner_axis_from_outer(
                    ctx, resolved_rtl, p, vertical, outer, is_bb, None, next_is_oof_cb,
                ));
                break;
            }
            Some(Err((step, oof_cb))) => {
                if len >= MAX_TREE_DEPTH {
                    break;
                }
                chain[len] = (p, step, next_is_oof_cb);
                len += 1;
                if let Some(cb) = oof_cb {
                    next_is_oof_cb = true;
                    cur = (cb != p).then_some(cb);
                } else {
                    next_is_oof_cb = false;
                    cur = layout_parent_of(ctx, p).filter(|&gp| gp != p);
                }
            }
            None => break,
        }
    }

    if let Some(mut basis) = base {
        let mut ok = true;
        for &(p, step, is_oof_cb) in chain[..len].iter().rev() {
            let cq = cq_of(ctx, p);
            let parent_w = if !vertical {
                Some(basis)
            } else {
                let needs_w = ctx.with_resolved_layout(p, |l, _| {
                    l.is_some_and(|l| {
                        l.padding_top().is_percent()
                            || l.padding_bottom().is_percent()
                            || l.margin_top().is_percent()
                            || l.margin_bottom().is_percent()
                    })
                });
                if needs_w {
                    parent_definite_axis_basis(
                        ctx, resolved_rtl, p, false, AvailableSpace::MaxContent, depth_budget - 1,
                    )
                } else {
                    None
                }
            };
            let outer_opt = ctx.with_resolved_layout(p, |l, r| {
                let l = l?;
                let is_bb = l.box_sizing() == BoxSizing::BorderBox;
                let res = |len_v: Length, b: Option<f32>| {
                    resolve_len_against_basis(ctx.store, l, r, len_v, media, cq, b)
                };
                match step {
                    AxisStep::Dim => {
                        let d = if vertical { l.height() } else { l.width() };
                        let raw = res(d, Some(basis))?;
                        Some((clamp_ancestor_outer(ctx, resolved_rtl, p, vertical, raw, is_bb, Some(basis), parent_w), is_bb))
                    }
                    AxisStep::MinMaxPin => {
                        let (mn_l, mx_l) = if vertical {
                            (l.min_height(), l.max_height())
                        } else {
                            (l.min_width(), l.max_width())
                        };
                        let (lo, hi) = (res(mn_l, Some(basis))?, res(mx_l, Some(basis))?);
                        (hi <= lo).then(|| (lo.max(0.0), is_bb))
                    }
                    AxisStep::FlexBasis => {
                        let raw = res(l.flex_basis(), Some(basis))?;
                        Some((clamp_ancestor_outer(ctx, resolved_rtl, p, vertical, raw, is_bb, Some(basis), parent_w), is_bb))
                    }
                    AxisStep::Stretched => {
                        let (m1, m2) = if vertical {
                            (l.margin_top(), l.margin_bottom())
                        } else {
                            (l.margin_left(), l.margin_right())
                        };
                        let mar = res(m1, parent_w).unwrap_or(0.0) + res(m2, parent_w).unwrap_or(0.0);
                        Some((clamp_ancestor_outer(ctx, resolved_rtl, p, vertical, (basis - mar).max(0.0), true, Some(basis), parent_w), true))
                    }
                    AxisStep::OofInsets => {
                        let (i1, i2) = if vertical {
                            (l.inset_top(), l.inset_bottom())
                        } else {
                            (l.inset_left(), l.inset_right())
                        };
                        let a = res(i1, Some(basis))?;
                        let b = res(i2, Some(basis))?;
                        Some((clamp_ancestor_outer(ctx, resolved_rtl, p, vertical, (basis - a - b).max(0.0), true, Some(basis), parent_w), true))
                    }
                }
            });
            let Some((outer, val_is_bb)) = outer_opt else {
                ok = false;
                break;
            };
            basis = node_inner_axis_from_outer(ctx, resolved_rtl, p, vertical, outer, val_is_bb, parent_w, is_oof_cb);
        }
        if ok {
            return Some(basis);
        }
    }
    match avail {
        AvailableSpace::Definite(v) if v.is_finite() => Some(v.max(0.0)),
        _ => None,
    }
}

/// Transfers definite `min_width`/`min_height` through a replaced element's effective aspect
/// ratio when Yoga measures it with neither axis fixed (`known == (None, None)`), reading
/// resolved responsive/state styles, additive physical+logical padding, `%`/`calc(...)` lengths,
/// and honoring CSS Sizing 4 §5.1 border-box explicit `aspect-ratio` transfer (`C5a`, `C5f`,
/// `P2-1`, `P2-2`, `P3-1`).
#[allow(clippy::too_many_arguments)]
#[inline]
pub(crate) fn apply_min_ratio_to_replaced(
    ctx: &YogaLayoutCtx<'_>,
    resolved_rtl: &[bool],
    id: NodeId,
    mut width: f32,
    mut height: f32,
    known: Size<Option<f32>>,
    available: Size<AvailableSpace>,
    strip_h: bool,
    explicit_ratio: Option<f32>,
) -> (f32, f32) {
    if known.width.is_some() || known.height.is_some() {
        return (width, height);
    }
    let Some(ratio) = explicit_ratio
        .filter(|r| r.is_finite() && *r > 0.0)
        .or_else(|| (width > 0.0 && height > 0.0).then_some(width / height))
    else {
        return (width, height);
    };
    let rtl = rtl_of(resolved_rtl, id);
    let cq = cq_of(ctx, id);
    let eff_pw = (parent_width_definiteness(ctx, id) == WidthDefiniteness::Definite)
        .then(|| parent_definite_axis_basis(ctx, resolved_rtl, id, false, available.width, 4))
        .flatten();
    let eff_ph = (!strip_h && parent_height_definiteness(ctx, id) == HeightDefiniteness::Definite)
        .then(|| parent_definite_axis_basis(ctx, resolved_rtl, id, true, available.height, 4))
        .flatten();
    ctx.with_resolved_layout(id, |layout, resolved_resp| {
        let Some(l) = layout else { return (width, height) };
        let media = &ctx.resp.media_env;
        let res_w = |len: Length| resolve_len_against_basis(ctx.store, l, resolved_resp, len, media, cq, eff_pw);
        let res_h = |len: Length| resolve_len_against_basis(ctx.store, l, resolved_resp, len, media, cq, eff_ph);
        let is_border_box = l.box_sizing() == BoxSizing::BorderBox;
        let border_box_explicit =
            explicit_ratio.is_some_and(|r| r.is_finite() && r > 0.0) && is_border_box;
        let (pad_w, pad_h) = if is_border_box {
            let px = |len: Length| res_w(len).map_or(0.0, |v| v.max(0.0));
            let [bt, br, bb, bl] = resolve_borders_of(ctx, id, rtl);
            let (log_l, log_r) = if l.padding_inline_logical() && rtl {
                (px(l.padding_right()), px(l.padding_left()))
            } else {
                (px(l.padding_left()), px(l.padding_right()))
            };
            let ex_l = if l.padding_phys_left().is_finite() { l.padding_phys_left().max(0.0) } else { 0.0 };
            let ex_r = if l.padding_phys_right().is_finite() { l.padding_phys_right().max(0.0) } else { 0.0 };
            (log_l + ex_l + log_r + ex_r + bl + br, px(l.padding_top()) + px(l.padding_bottom()) + bt + bb)
        } else {
            (0.0, 0.0)
        };
        let min_w_raw = res_w(l.min_width());
        let max_w_raw = res_w(l.max_width());
        let min_h_raw = res_h(l.min_height());
        let max_h_raw = res_h(l.max_height());
        if border_box_explicit {
            if let Some(mh) = min_h_raw.filter(|&v| v > 0.0) {
                height = height.max((mh - pad_h).max(0.0));
                let mut tw = mh * ratio;
                if let Some(mx) = max_w_raw { tw = tw.min(mx.max(0.0)); }
                if tw.is_finite() { width = width.max((tw - pad_w).max(0.0)); }
            }
            if let Some(mw) = min_w_raw.filter(|&v| v > 0.0) {
                width = width.max((mw - pad_w).max(0.0));
                let mut th = mw / ratio;
                if let Some(mx) = max_h_raw { th = th.min(mx.max(0.0)); }
                if th.is_finite() { height = height.max((th - pad_h).max(0.0)); }
            }
        } else {
            let to_content = |v: Option<f32>, inset: f32| v.map(|x| (x - inset).max(0.0));
            let (min_w, max_w) = (to_content(min_w_raw, pad_w), to_content(max_w_raw, pad_w));
            let (min_h, max_h) = (to_content(min_h_raw, pad_h), to_content(max_h_raw, pad_h));
            if let Some(mh) = min_h.filter(|&v| v > 0.0) {
                height = height.max(mh);
                let mut tw = mh * ratio;
                if let Some(mx) = max_w { tw = tw.min(mx); }
                if tw.is_finite() { width = width.max(tw); }
            }
            if let Some(mw) = min_w.filter(|&v| v > 0.0) {
                width = width.max(mw);
                let mut th = mw / ratio;
                if let Some(mx) = max_h { th = th.min(mx); }
                if th.is_finite() { height = height.max(th); }
            }
        }
        (width, height)
    })
}
