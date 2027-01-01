//! Ratio transfer between the axes of a Flexbox or Grid container that Taffy measures by its content.

use taffy::geometry::Size;
use taffy::style::{BoxSizing, Overflow};
use taffy::tree::{LayoutInput, LayoutOutput, RequestedAxis, RunMode, SizingMode};
use taffy::util::{MaybeMath, MaybeResolve, ResolveOrZero};
use taffy::{CoreStyle, LayoutPartialTree};

use super::super::style::StyleView;
use super::super::view::LayoutView;

/// How the ratio of a container changes the size that Taffy measured from its contents, because Taffy
/// drops the ratio there (CSS Sizing 4 §5.1).
pub(super) enum ContentSizeRatioClamp {
    /// One axis is known. The other one follows, and is at least as large as the contents if they are
    /// visible and it has no minimum.
    KnownAxis {
        w_known: bool,
        ratio_target: f32,
        content_floor: bool,
        min_v: Option<f32>,
        max_v: Option<f32>,
    },
    /// No axis is known. The limits of each one hold for the other one if that has no minimum.
    LimitTransfer {
        t_min_w: Option<f32>,
        t_max_w: Option<f32>,
        t_min_h: Option<f32>,
        t_max_h: Option<f32>,
    },
}

pub(super) fn compute_content_size_ratio_clamp(
    tree: &LayoutView<'_>,
    p_style: &StyleView<'_>,
    inputs: LayoutInput,
    prev_indef: Size<bool>,
) -> Option<ContentSizeRatioClamp> {
    if inputs.run_mode != RunMode::ComputeSize || inputs.sizing_mode != SizingMode::ContentSize {
        return None;
    }
    let ar = p_style.aspect_ratio()?;
    let calc = |val, basis| tree.resolve_calc_value(val, basis);
    let pb = (p_style.padding().resolve_or_zero(inputs.parent_size.width, calc)
        + p_style.border().resolve_or_zero(inputs.parent_size.width, calc))
    .sum_axes();
    let cb = p_style.box_sizing() == BoxSizing::ContentBox;
    let adj = if cb { pb } else { Size::ZERO };
    let eff_parent = Size {
        width: if prev_indef.width { None } else { inputs.parent_size.width },
        height: if prev_indef.height { None } else { inputs.parent_size.height },
    };
    let raw_min = p_style.min_size().maybe_resolve(eff_parent, calc);
    let raw_max = p_style.max_size().maybe_resolve(eff_parent, calc);
    let min_w = (!p_style.raw_min_width_is_auto()).then_some(raw_min.width).flatten();
    let min_h = (!p_style.raw_min_height_is_auto()).then_some(raw_min.height).flatten();
    let max_w = (!p_style.raw_max_width_is_auto()).then_some(raw_max.width).flatten();
    let max_h = (!p_style.raw_max_height_is_auto()).then_some(raw_max.height).flatten();

    if inputs.known_dimensions.width.is_some() != inputs.known_dimensions.height.is_some() {
        let w_known = inputs.known_dimensions.width.is_some();
        let (ratio_target, content_floor, min_v, max_v) = if let Some(kw) = inputs.known_dimensions.width {
            let rt = if cb { (kw - pb.width).max(0.0) / ar + pb.height } else { (kw / ar).max(pb.height) };
            (
                rt,
                p_style.overflow().y == Overflow::Visible && p_style.raw_min_height_is_auto(),
                min_h.map(|v| (v + adj.height).max(pb.height)),
                max_h.map(|v| (v + adj.height).max(pb.height)),
            )
        } else {
            let kh = inputs.known_dimensions.height?;
            let rt = if cb { (kh - pb.height).max(0.0) * ar + pb.width } else { (kh * ar).max(pb.width) };
            (
                rt,
                p_style.overflow().x == Overflow::Visible && p_style.raw_min_width_is_auto(),
                min_w.map(|v| (v + adj.width).max(pb.width)),
                max_w.map(|v| (v + adj.width).max(pb.width)),
            )
        };
        return Some(ContentSizeRatioClamp::KnownAxis {
            w_known,
            ratio_target,
            content_floor,
            min_v,
            max_v,
        });
    }

    if inputs.known_dimensions.width.is_none() && inputs.known_dimensions.height.is_none() {
        let to_w = |h: f32| {
            if cb { h.max(0.0) * ar + pb.width } else { (h.max(pb.height) * ar).max(pb.width) }
        };
        let to_h = |w: f32| {
            if cb { w.max(0.0) / ar + pb.height } else { (w.max(pb.width) / ar).max(pb.height) }
        };
        let xfer_w = inputs.axis != RequestedAxis::Vertical
            && p_style.raw_min_width_is_auto();
        let xfer_h = inputs.axis != RequestedAxis::Horizontal
            && p_style.raw_min_height_is_auto();
        // A border box is never lower than its padding and border, so that is a minimum as well.
        let floor_h = min_h.or((!cb && pb.height > 0.0).then_some(pb.height));
        let t_min_w = xfer_w.then(|| floor_h.map(to_w).filter(|v| v.is_finite())).flatten();
        let t_max_w = xfer_w.then(|| max_h.map(to_w).filter(|v| v.is_finite())).flatten();
        let t_min_h = xfer_h.then(|| min_w.map(to_h).filter(|v| v.is_finite())).flatten();
        let t_max_h = xfer_h.then(|| max_w.map(to_h).filter(|v| v.is_finite())).flatten();
        if t_min_w.is_some() || t_max_w.is_some() || t_min_h.is_some() || t_max_h.is_some() {
            return Some(ContentSizeRatioClamp::LimitTransfer {
                t_min_w,
                t_max_w,
                t_min_h,
                t_max_h,
            });
        }
    }
    None
}

#[inline]
pub(super) fn apply_content_size_ratio_clamp(out: &mut LayoutOutput, clamp: ContentSizeRatioClamp) {
    match clamp {
        ContentSizeRatioClamp::KnownAxis {
            w_known,
            ratio_target,
            content_floor,
            min_v,
            max_v,
        } => {
            let axis = if w_known { &mut out.size.height } else { &mut out.size.width };
            let base = if ratio_target.is_finite() {
                if content_floor { (*axis).max(ratio_target) } else { ratio_target }
            } else {
                *axis
            };
            *axis = base.maybe_clamp(min_v, max_v);
        }
        ContentSizeRatioClamp::LimitTransfer {
            t_min_w,
            t_max_w,
            t_min_h,
            t_max_h,
        } => {
            if t_min_w.is_some() || t_max_w.is_some() {
                out.size.width = out.size.width.maybe_clamp(t_min_w, t_max_w);
            }
            if t_min_h.is_some() || t_max_h.is_some() {
                out.size.height = out.size.height.maybe_clamp(t_min_h, t_max_h);
            }
        }
    }
}
