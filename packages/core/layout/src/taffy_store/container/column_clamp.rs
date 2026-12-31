//! CSS Flexbox §9.4 clamped outer main-axis height for indefinite-height `NoWrap` column flex
//! containers under `AvailableSpace::Definite(_)`.
//!
//! Upstream Taffy 0.17 `determine_container_main_size` sums unclamped `child.flex_basis` under
//! `Definite`, inflating container height and creating phantom free space for `flex: 1` siblings
//! whenever any direct in-flow child has a resolved `max-height`. This helper reads resolved
//! `StyleView`s so responsive/state `max-height` rules are honored identically across `flex1d`
//! and `compute_flexbox_layout`.

use taffy::geometry::{Line, Size};
use taffy::style::{AlignSelf, AvailableSpace, BoxSizing, Overflow};
use taffy::tree::{LayoutInput, RequestedAxis, RunMode, SizingMode};
use taffy::util::{MaybeMath, MaybeResolve, ResolveOrZero};
use taffy::{CoreStyle, FlexboxContainerStyle, FlexboxItemStyle, LayoutPartialTree};

use super::super::view::{LayoutView, tid_from_nv};

pub(super) fn clamped_column_definite_main_height(
    tree: &mut LayoutView<'_>,
    n: taffy::NodeId,
    inputs: LayoutInput,
    settled_outer_w: f32,
) -> Option<f32> {
    let count = tree.box_children(n).len();
    let mut any_max_h = false;
    for i in 0..count {
        let cid = tree.box_children(n)[i];
        let cs = tree.style(tid_from_nv(cid));
        if !cs.is_hidden()
            && !cs.position().is_out_of_flow()
            && !cs.max_size().height.is_auto()
        {
            any_max_h = true;
            break;
        }
    }
    if !any_max_h {
        return None;
    }
    let (col_pb, col_own_w, col_min_h, col_max_h, row_gap, col_align, col_ar, col_content_box, col_ov_vis) = {
        let calc = |val, basis| tree.resolve_calc_value(val, basis);
        let ps = tree.style(n);
        let pb = (ps.padding().resolve_or_zero(inputs.parent_size.width, calc)
            + ps.border().resolve_or_zero(inputs.parent_size.width, calc))
        .sum_axes();
        let cb = ps.box_sizing() == BoxSizing::ContentBox;
        let cb_adj_w = if cb { pb.width } else { 0.0 };
        let cb_adj = if cb { pb.height } else { 0.0 };
        let min_w = ps
            .min_size()
            .width
            .maybe_resolve(inputs.parent_size.width, calc)
            .map(|v| v + cb_adj_w);
        let max_w = ps
            .max_size()
            .width
            .maybe_resolve(inputs.parent_size.width, calc)
            .map(|v| v + cb_adj_w);
        let own_w = (inputs.sizing_mode == SizingMode::InherentSize)
            .then(|| {
                ps.size()
                    .width
                    .maybe_resolve(inputs.parent_size.width, calc)
                    .map(|v| (v + cb_adj_w).maybe_clamp(min_w, max_w).max(pb.width))
            })
            .flatten()
            .or_else(|| match (min_w, max_w) {
                (Some(lo), Some(hi)) if hi <= lo => Some(lo.max(pb.width)),
                _ => None,
            });
        let min_h = ps
            .min_size()
            .height
            .maybe_resolve(inputs.parent_size.height, calc)
            .map(|v| v + cb_adj);
        let max_h = ps
            .max_size()
            .height
            .maybe_resolve(inputs.parent_size.height, calc)
            .map(|v| v + cb_adj);
        let gap = ps.gap().height.maybe_resolve(None, calc).unwrap_or(0.0);
        (
            pb,
            own_w,
            min_h,
            max_h,
            gap,
            ps.align_items(),
            ps.aspect_ratio(),
            cb,
            ps.overflow().y == Overflow::Visible,
        )
    };
    let settled_outer = inputs
        .known_dimensions
        .width
        .or(col_own_w)
        .or_else(|| settled_outer_w.is_finite().then_some(settled_outer_w));
    let col_inner_w = settled_outer.map(|w| (w - col_pb.width).max(0.0));
    let child_parent = Size { width: col_inner_w, height: None };
    let mut sum_h = 0.0f32;
    let mut in_flow = 0usize;
    for i in 0..count {
        let cid = tree.box_children(n)[i];
        let ct = tid_from_nv(cid);
        let (
            pb,
            m_v,
            fb_or_sz_h,
            specified_h,
            min_h,
            max_h,
            auto_min_eligible,
            child_known_w,
            child_avail_w,
            ar,
            is_border_box,
            ov_vis,
        ) = {
            let calc = |val, basis| tree.resolve_calc_value(val, basis);
            let cs = tree.style(ct);
            if cs.is_hidden() || cs.position().is_out_of_flow() {
                continue;
            }
            let pb = (cs.padding().resolve_or_zero(col_inner_w, calc)
                + cs.border().resolve_or_zero(col_inner_w, calc))
            .sum_axes();
            let margin = cs.margin().resolve_or_zero(col_inner_w, calc);
            let m_auto_h = cs.margin().left.is_auto() || cs.margin().right.is_auto();
            let m_h = margin.left + margin.right;
            let m_v = margin.top + margin.bottom;
            let is_border_box = cs.box_sizing() == BoxSizing::BorderBox;
            let adj = if is_border_box { Size::ZERO } else { pb };
            let ar = cs.aspect_ratio();
            let raw_min = cs.min_size().maybe_resolve(child_parent, calc);
            let raw_max = cs.max_size().maybe_resolve(child_parent, calc);
            let min_sz = raw_min.maybe_add(adj);
            let max_sz = raw_max.maybe_add(adj);
            let raw_sz = cs.size().maybe_resolve(child_parent, calc);
            // Clamp resolved width/height against `(min, max)` and the border-box padding+border
            // floor BEFORE transferring through `aspect-ratio` (CSS Sizing 4 §5.1).
            let mut sz_for_ratio = raw_sz;
            if let Some(w) = sz_for_ratio.width {
                let mut cw = w.maybe_clamp(raw_min.width, raw_max.width).max(0.0);
                if is_border_box {
                    cw = cw.max(pb.width);
                }
                sz_for_ratio.width = Some(cw);
            }
            if let Some(h) = sz_for_ratio.height {
                let mut ch = h.maybe_clamp(raw_min.height, raw_max.height).max(0.0);
                if is_border_box {
                    ch = ch.max(pb.height);
                }
                sz_for_ratio.height = Some(ch);
            }
            let sz = sz_for_ratio.maybe_apply_aspect_ratio(ar).maybe_add(adj);
            let specified_h = raw_sz.height.map(|v| v + adj.height);
            let fb_style = cs.flex_basis();
            let fb = fb_style.maybe_resolve(None, calc).map(|v| v + adj.height);
            let align = cs.align_self().unwrap_or(col_align);
            let stretched = align == AlignSelf::STRETCH && !m_auto_h && cs.size().width.is_auto();
            let avail_w = match col_inner_w {
                Some(w) => AvailableSpace::Definite(
                    (w - m_h).max(0.0).maybe_clamp(min_sz.width, max_sz.width),
                ),
                None => inputs.available_space.width,
            };
            let known_w = sz
                .width
                .maybe_clamp(min_sz.width, max_sz.width)
                .or_else(|| if stretched { avail_w.into_option() } else { None })
                .map(|w| w.max(pb.width));
            let ov_vis = cs.overflow().y == Overflow::Visible;
            let has_ratio_only_h =
                fb.is_none() && fb_style.is_auto() && raw_sz.height.is_none() && sz.height.is_some();
            let auto_min_eligible = (fb.is_some() || has_ratio_only_h)
                && cs.raw_min_height_is_auto()
                && ov_vis;
            let fb_or_sz = fb.or_else(|| fb_style.is_auto().then_some(sz.height).flatten());
            (
                pb,
                m_v,
                fb_or_sz,
                specified_h,
                min_sz.height,
                max_sz.height,
                auto_min_eligible,
                known_w,
                avail_w,
                ar,
                is_border_box,
                ov_vis,
            )
        };
        let eff_min_h = if auto_min_eligible {
            let content_min = tree
                .compute_child_layout(
                    ct,
                    LayoutInput {
                        run_mode: RunMode::ComputeSize,
                        sizing_mode: SizingMode::ContentSize,
                        axis: RequestedAxis::Vertical,
                        known_dimensions: Size { width: child_known_w, height: None },
                        known_dimensions_are_definite: Size {
                            width: col_inner_w.is_some(),
                            height: false,
                        },
                        parent_size: child_parent,
                        available_space: Size {
                            width: child_avail_w,
                            height: AvailableSpace::MinContent,
                        },
                        vertical_margins_are_collapsible: Line::FALSE,
                    },
                )
                .size
                .height;
            Some(content_min.maybe_min(specified_h).maybe_min(max_h))
        } else {
            min_h
        };
        let flex_basis = match fb_or_sz_h {
            Some(v) => v,
            None => {
                let content_h = tree
                    .compute_child_layout(
                        ct,
                        LayoutInput {
                            run_mode: RunMode::ComputeSize,
                            sizing_mode: SizingMode::ContentSize,
                            axis: RequestedAxis::Vertical,
                            known_dimensions: Size { width: child_known_w, height: None },
                            known_dimensions_are_definite: Size {
                                width: col_inner_w.is_some(),
                                height: false,
                            },
                            parent_size: child_parent,
                            available_space: Size {
                                width: child_avail_w,
                                height: AvailableSpace::MaxContent,
                            },
                            vertical_margins_are_collapsible: Line::FALSE,
                        },
                    )
                    .size
                    .height;
                // Stretched `aspect-ratio` containers measured under `SizingMode::ContentSize`
                // ignore `aspect-ratio` inside Taffy's flexbox layout; fold in the ratio-derived
                // border-box height (`CSS Sizing 4 §5.1`) so short children do not shrink the box.
                if let Some(ratio) = ar.filter(|r| r.is_finite() && *r > 0.0)
                    && let Some(kw) = child_known_w
                {
                    let ratio_h = if is_border_box {
                        kw.max(pb.width) / ratio
                    } else {
                        (kw - pb.width).max(0.0) / ratio + pb.height
                    };
                    if ratio_h.is_finite() {
                        if ov_vis && min_h.is_none() { content_h.max(ratio_h) } else { ratio_h }
                    } else {
                        content_h
                    }
                } else {
                    content_h
                }
            }
        };
        let child_h = flex_basis.max(pb.height).maybe_clamp(eff_min_h, max_h).max(pb.height);
        sum_h += child_h + m_v;
        in_flow += 1;
    }
    let gaps = if in_flow > 1 { row_gap * (in_flow - 1) as f32 } else { 0.0 };
    let mut raw_total = sum_h + gaps + col_pb.height;
    if let Some(ar) = col_ar.filter(|r| r.is_finite() && *r > 0.0)
        && let Some(ow) = settled_outer
    {
        let ratio_h = if col_content_box {
            (ow - col_pb.width).max(0.0) / ar + col_pb.height
        } else {
            ow / ar
        };
        if ratio_h.is_finite() {
            // CSS Sizing 4 §5.1: automatic content-based minimum height only applies when
            // `overflow.y == Visible` and `min-height` is `auto`; clipped/explicitly-min'd
            // containers honor the ratio height directly (before `(col_min_h, col_max_h)` clamp).
            raw_total = if col_ov_vis && col_min_h.is_none() {
                raw_total.max(ratio_h)
            } else {
                ratio_h
            };
        }
    }
    let total = raw_total.maybe_clamp(col_min_h, col_max_h).max(col_pb.height);
    Some(total)
}
