//! Baseline alignment for outside `::marker` children of `AriaRole::ListItem` boxes.

use taffy::geometry::Size;
use taffy::style::Position;
use taffy::util::ResolveOrZero;
use taffy::{CoreStyle, LayoutPartialTree};

use super::super::responsive::sync::NodeStyleFlags;
use super::super::view::{LayoutView, tid_from_nv};

/// Aligns every outside `ListMarker` child of list item `n` vertically to `n`'s first-line
/// alphabetic baseline (`out.baselines.first`), falling back to `n`'s content-box top when empty.
pub(crate) fn align_outside_list_markers(
    tree: &mut LayoutView<'_>,
    n: taffy::NodeId,
    parent_width: Option<f32>,
    out: &taffy::tree::LayoutOutput,
) {
    let count = tree.box_children(n).len();
    for i in 0..count {
        let c = tree.box_children(n)[i];
        let ci = c.index();
        if !tree
            .style_flags
            .get(ci)
            .is_some_and(|f| f.contains(NodeStyleFlags::LIST_MARKER))
        {
            continue;
        }
        let ct = tid_from_nv(c);
        let is_outside = {
            let cs = tree.style(ct);
            !cs.is_hidden() && cs.position() == Position::Absolute
        };
        if !is_outside || ci >= tree.boxes.len() {
            continue;
        }
        let ps = tree.style(n);
        let calc = |val, basis| tree.resolve_calc_value(val, basis);
        let top = ps.padding().top.resolve_or_zero(parent_width, calc)
            + ps.border().top.resolve_or_zero(parent_width, calc);
        if let Some(item_b) = out.baselines.first.filter(|&b| b.is_finite() && b > top) {
            let marker_b = tree
                .flex_scratch
                .last_marker_baseline
                .filter(|&(mid, _)| mid == c)
                .map(|(_, b)| b)
                .or_else(|| {
                    let (_, fb) = tree.measure_with_baseline(
                        ct,
                        Size::NONE,
                        Size {
                            width: taffy::style::AvailableSpace::MaxContent,
                            height: taffy::style::AvailableSpace::MaxContent,
                        },
                        Size {
                            width: Some(out.size.width),
                            height: None,
                        },
                    );
                    let cs = tree.style(ct);
                    let calc = |val, basis| tree.resolve_calc_value(val, basis);
                    let mtop = cs.padding().top.resolve_or_zero(Some(out.size.width), calc)
                        + cs.border().top.resolve_or_zero(Some(out.size.width), calc);
                    fb.map(|b| mtop + b)
                });
            if let Some(mb) = marker_b.filter(|b| b.is_finite()) {
                tree.boxes[ci].y = item_b - mb;
            }
        } else {
            tree.boxes[ci].y = top;
        }
    }
}
