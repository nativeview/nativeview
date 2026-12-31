//! CSS Flexbox §9.4 clamped outer main-axis height for indefinite-height `NoWrap` column flex
//! containers under `AvailableSpace::Definite(_)`.
//!
//! Upstream Taffy 0.17 `determine_container_main_size` sums unclamped `child.flex_basis` under
//! `Definite`, inflating container height and creating phantom free space for `flex: 1` siblings
//! whenever any direct in-flow child has a resolved `max-height`. This helper reads resolved
//! `StyleView`s so responsive/state `max-height` rules are honored identically across `flex1d`
//! and `compute_flexbox_layout`.

use taffy::geometry::{Line, Size};
use taffy::style::{AlignSelf, AvailableSpace, BoxSizing, Overflow, Position as TaffyPosition};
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
            && cs.position() != TaffyPosition::Absolute
            && !cs.max_size().height.is_auto()
        {
            any_max_h = true;
            break;
        }
    }
    if !any_max_h {
        return None;
    }
    let (col_pb, col_min_h, col_max_h, row_gap, col_align, col_ar, col_content_box) = {
        let calc = |val, basis| tree.resolve_calc_value(val, basis);
        let ps = tree.style(n);
        let pb = (ps.padding().resolve_or_zero(inputs.parent_size.width, calc)
            + ps.border().resolve_or_zero(inputs.parent_size.width, calc))
        .sum_axes();
        let cb = ps.box_sizing() == BoxSizing::ContentBox;
        let cb_adj = if cb { pb.height } else { 0.0 };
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
        (pb, min_h, max_h, gap, ps.align_items(), ps.aspect_ratio(), cb)
    };
    let col_inner_w = inputs
        .known_dimensions
        .width
        .or_else(|| settled_outer_w.is_finite().then_some(settled_outer_w))
        .map(|w| (w - col_pb.width).max(0.0));
    let child_parent = Size { width: col_inner_w, height: None };
    let mut sum_h = 0.0f32;
    let mut in_flow = 0usize;
    for i in 0..count {
        let cid = tree.box_children(n)[i];
        let ct = tid_from_nv(cid);
        let (pb_h, m_v, raw_fb, sz_h, min_h, max_h, auto_min_eligible, child_known_w, child_avail_w) = {
            let calc = |val, basis| tree.resolve_calc_value(val, basis);
            let cs = tree.style(ct);
            if cs.is_hidden() || cs.position() == TaffyPosition::Absolute {
                continue;
            }
            let pb = (cs.padding().resolve_or_zero(col_inner_w, calc)
                + cs.border().resolve_or_zero(col_inner_w, calc))
            .sum_axes();
            let margin = cs.margin().resolve_or_zero(col_inner_w, calc);
            let m_auto_h = cs.margin().left.is_auto() || cs.margin().right.is_auto();
            let m_h = margin.left + margin.right;
            let m_v = margin.top + margin.bottom;
            let adj = if cs.box_sizing() == BoxSizing::ContentBox { pb } else { Size::ZERO };
            let ar = cs.aspect_ratio();
            let min_sz = cs.min_size().maybe_resolve(child_parent, calc).maybe_add(adj);
            let max_sz = cs.max_size().maybe_resolve(child_parent, calc).maybe_add(adj);
            let sz = cs
                .size()
                .maybe_resolve(child_parent, calc)
                .maybe_apply_aspect_ratio(ar)
                .maybe_add(adj);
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
                .or_else(|| if stretched { avail_w.into_option() } else { None });
            let auto_min_eligible = fb.is_some()
                && cs.min_size().height.is_auto()
                && cs.overflow().y == Overflow::Visible;
            (
                pb.height,
                m_v,
                fb,
                if fb_style.is_auto() { sz.height } else { None },
                min_sz.height,
                max_sz.height,
                auto_min_eligible,
                known_w,
                avail_w,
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
            Some(content_min.maybe_min(sz_h).maybe_min(max_h))
        } else {
            min_h
        };
        let flex_basis = match raw_fb.or(sz_h) {
            Some(v) => v,
            None => tree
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
                .height,
        };
        let child_h = flex_basis.max(pb_h).maybe_clamp(eff_min_h, max_h).max(pb_h);
        sum_h += child_h + m_v;
        in_flow += 1;
    }
    let gaps = if in_flow > 1 { row_gap * (in_flow - 1) as f32 } else { 0.0 };
    let mut raw_total = sum_h + gaps + col_pb.height;
    if let Some(ar) = col_ar.filter(|r| r.is_finite() && *r > 0.0)
        && let Some(ow) = inputs
            .known_dimensions
            .width
            .or_else(|| settled_outer_w.is_finite().then_some(settled_outer_w))
    {
        let ratio_h = if col_content_box {
            (ow - col_pb.width).max(0.0) / ar + col_pb.height
        } else {
            ow / ar
        };
        if ratio_h.is_finite() {
            raw_total = raw_total.max(ratio_h);
        }
    }
    let total = raw_total.maybe_clamp(col_min_h, col_max_h).max(col_pb.height);
    Some(total)
}
