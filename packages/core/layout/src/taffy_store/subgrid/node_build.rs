//! Subgrid node & item construction, MBP / gap-difference inset algebra, synthetic track floors,
//! and border-box / content-box width resolution.

use nativeview_store::Length;

use taffy::geometry::{AbstractAxis, Line, Rect, Size};
use taffy::style::{
    AlignItems, BoxSizing, CoreStyle, Direction, GridContainerStyle, GridItemStyle, Overflow,
};
use taffy::tree::{LayoutPartialTree, NodeId};
use taffy::util::{MaybeMath, MaybeResolve, ResolveOrZero};

use super::super::view::LayoutView;
use super::types::{AxisExt, SendCompact, SubGridItem, SubgridNode, TrackCounts};

#[inline]
pub(super) fn has_explicit_subgrid_gap(raw: Length) -> bool {
    !raw.is_auto()
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub(super) fn make_grid_item(
    tree: &LayoutView<'_>,
    node: NodeId,
    parent_align_items: AlignItems,
    parent_justify_items: AlignItems,
    col_oz: Line<i16>,
    row_oz: Line<i16>,
    extra_margin: Rect<f32>,
    known_other_axis_size: Option<f32>,
    subgrid_idx: Option<u32>,
) -> SubGridItem {
    let s = tree.style(node);
    SubGridItem {
        node: Some(node),
        subgrid_idx,
        col_oz,
        row_oz,
        col_idx: Line { start: 0, end: 0 },
        row_idx: Line { start: 0, end: 0 },
        extra_margin,
        known_other_axis_size,
        min_floor: 0.0,
        is_replaced: s.is_replaced(),
        overflow: s.overflow(),
        box_sizing: s.box_sizing(),
        size: s.size().map(SendCompact::from_dim),
        min_size: s.min_size().map(SendCompact::from_lpa),
        max_size: s.max_size().map(SendCompact::from_lpa),
        aspect_ratio: s.aspect_ratio(),
        padding: s.padding().map(SendCompact::from_lp),
        border: s.border().map(SendCompact::from_lp),
        margin: s.margin().map(SendCompact::from_lpa),
        align_self: s.align_self().unwrap_or(parent_align_items),
        justify_self: s.justify_self().unwrap_or(parent_justify_items),
        crosses_flexible_col: false,
        crosses_flexible_row: false,
        crosses_intrinsic_col: false,
        crosses_intrinsic_row: false,
        grid_area_size_cache: None,
        known_dimensions_cache: None,
        min_content_cache: Size::NONE,
        max_content_cache: Size::NONE,
        minimum_cache: Size::NONE,
        baseline_shim: 0.0,
    }
}

/// Resolves a subgrid container's own MBP and effective gap / edge insets relative to its owner.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_subgrid_node(
    tree: &LayoutView<'_>,
    node: NodeId,
    subgrid_cols: bool,
    subgrid_rows: bool,
    root_col_oz: Line<i16>,
    root_row_oz: Line<i16>,
    local_col_in_parent: Line<i16>,
    local_row_in_parent: Line<i16>,
    parent_col_count: u16,
    parent_row_count: u16,
    parent_outer_start: Size<f32>,
    parent_outer_end: Size<f32>,
    parent_effective_gap: Size<f32>,
    root_gap: Size<f32>,
    parent_inner_size: Size<Option<f32>>,
    col_owner_direction: Direction,
) -> SubgridNode {
    let calc = |v, b| tree.resolve_calc_value(v, b);
    let s = tree.style(node);
    let margin = s.margin().resolve_or_zero(parent_inner_size.width, calc);
    let border = s.border().resolve_or_zero(parent_inner_size.width, calc);
    let padding = s.padding().resolve_or_zero(parent_inner_size.width, calc);
    let (raw_col_gap, raw_row_gap) = s.raw_gap_lengths();
    let gap_lp = s.gap();
    drop(s);

    let col_owner_rtl = col_owner_direction.is_rtl();
    let (mbp_x_start, mbp_x_end) = if col_owner_rtl {
        (margin.right + border.right + padding.right, margin.left + border.left + padding.left)
    } else {
        (margin.left + border.left + padding.left, margin.right + border.right + padding.right)
    };
    let mbp_y_start = margin.top + border.top + padding.top;
    let mbp_y_end = margin.bottom + border.bottom + padding.bottom;

    let eff_col_gap = if subgrid_cols && !has_explicit_subgrid_gap(raw_col_gap) {
        parent_effective_gap.width
    } else {
        gap_lp.width.resolve_or_zero(parent_inner_size.width, calc)
    };
    let eff_row_gap = if subgrid_rows && !has_explicit_subgrid_gap(raw_row_gap) {
        parent_effective_gap.height
    } else {
        gap_lp.height.resolve_or_zero(parent_inner_size.height, calc)
    };

    let parent_hd_x = (parent_effective_gap.width - root_gap.width) * 0.5;
    let parent_hd_y = (parent_effective_gap.height - root_gap.height) * 0.5;

    let outer_edge = |is_sg: bool, parent_cnt: u16, is_boundary: bool, p_outer: f32, p_hd: f32, own: f32| {
        if !is_sg {
            return 0.0;
        }
        let from_parent = if parent_cnt == 0 {
            0.0
        } else if is_boundary {
            p_outer
        } else {
            p_hd
        };
        from_parent + own
    };

    SubgridNode {
        node,
        subgrid_cols,
        subgrid_rows,
        col_owner_rtl,
        root_col_oz,
        root_row_oz,
        adopted_col_count: if subgrid_cols { (root_col_oz.end - root_col_oz.start).max(1) as u16 } else { 0 },
        adopted_row_count: if subgrid_rows { (root_row_oz.end - root_row_oz.start).max(1) as u16 } else { 0 },
        effective_gap: Size { width: eff_col_gap, height: eff_row_gap },
        half_gap_diff: Size {
            width: if subgrid_cols { (eff_col_gap - root_gap.width) * 0.5 } else { 0.0 },
            height: if subgrid_rows { (eff_row_gap - root_gap.height) * 0.5 } else { 0.0 },
        },
        outer_start_inset: Size {
            width: outer_edge(subgrid_cols, parent_col_count, local_col_in_parent.start == 0, parent_outer_start.width, parent_hd_x, mbp_x_start),
            height: outer_edge(subgrid_rows, parent_row_count, local_row_in_parent.start == 0, parent_outer_start.height, parent_hd_y, mbp_y_start),
        },
        outer_end_inset: Size {
            width: outer_edge(subgrid_cols, parent_col_count, local_col_in_parent.end == parent_col_count as i16, parent_outer_end.width, parent_hd_x, mbp_x_end),
            height: outer_edge(subgrid_rows, parent_row_count, local_row_in_parent.end == parent_row_count as i16, parent_outer_end.height, parent_hd_y, mbp_y_end),
        },
        own_mbp_start: Size { width: mbp_x_start, height: mbp_y_start },
        own_mbp_end: Size { width: mbp_x_end, height: mbp_y_end },
        children_start: 0,
        children_len: 0,
        indep_col_start: 0,
        indep_col_len: 0,
        indep_col_inner_w: 0.0,
        indep_col_auto_rep: 0,
        col_owner_tracks_start: 0,
        col_owner_tracks_len: 0,
        indep_col_counts: TrackCounts::default(),
        indep_row_counts: TrackCounts::default(),
        children_placed: false,
    }
}

/// Pushes synthetic MBP floors for first/last adopted track of `sg` (CSS Grid 2 §2.3) plus
/// explicit definite `size`/`min_size` floor (with `box-sizing: content-box`, `min`/`max`
/// clamping, and own margin included).
pub(super) fn push_subgrid_floors(
    tree: &mut LayoutView<'_>,
    sg: &SubgridNode,
    axis: AbstractAxis,
    parent_inner_size: Size<Option<f32>>,
    col_counts: TrackCounts,
    row_counts: TrackCounts,
) {
    let (span_oz, start_mbp, end_mbp) = match axis {
        AbstractAxis::Inline => (sg.root_col_oz, sg.outer_start_inset.width, sg.outer_end_inset.width),
        AbstractAxis::Block => (sg.root_row_oz, sg.outer_start_inset.height, sg.outer_end_inset.height),
    };
    let push_one = |tree: &mut LayoutView<'_>, line: Line<i16>, floor: f32| {
        if floor <= 0.0 {
            return;
        }
        let (col_oz, row_oz) = match axis {
            AbstractAxis::Inline => (line, sg.root_row_oz),
            AbstractAxis::Block => (sg.root_col_oz, line),
        };
        let col_idx = Line {
            start: col_counts.oz_to_track_vec_index(col_oz.start) as u16,
            end: col_counts.oz_to_track_vec_index(col_oz.end) as u16,
        };
        let row_idx = Line {
            start: row_counts.oz_to_track_vec_index(row_oz.start) as u16,
            end: row_counts.oz_to_track_vec_index(row_oz.end) as u16,
        };
        tree.subgrid_scratch
            .items
            .push(SubGridItem::synthetic_floor(col_oz, row_oz, col_idx, row_idx, floor));
    };

    if span_oz.end - span_oz.start <= 1 {
        push_one(tree, span_oz, start_mbp + end_mbp);
    } else {
        push_one(tree, Line { start: span_oz.start, end: span_oz.start + 1 }, start_mbp);
        push_one(tree, Line { start: span_oz.end - 1, end: span_oz.end }, end_mbp);
    }

    let calc = |v, b| tree.resolve_calc_value(v, b);
    let basis = parent_inner_size.axis_get(axis);
    let s = tree.style(sg.node);
    let pb = (s.padding().resolve_or_zero(parent_inner_size.width, calc)
        + s.border().resolve_or_zero(parent_inner_size.width, calc))
    .sum_axes();
    let m = s.margin().resolve_or_zero(parent_inner_size.width, calc);
    let bsa = if s.box_sizing() == BoxSizing::ContentBox { pb.axis_get(axis) } else { 0.0 };
    let own_margin = match axis {
        AbstractAxis::Inline => m.horizontal_axis_sum(),
        AbstractAxis::Block => m.vertical_axis_sum(),
    };
    let min_b = s.min_size().axis_get(axis).maybe_resolve(basis, calc).map(|v| v + bsa);
    let max_b = s.max_size().axis_get(axis).maybe_resolve(basis, calc).map(|v| v + bsa);
    let sz_floor = s
        .size()
        .axis_get(axis)
        .maybe_resolve(basis, calc)
        .map(|v| (v + bsa).maybe_clamp(min_b, max_b))
        .or(min_b);
    drop(s);
    if let Some(floor) = sz_floor {
        let ancestor_extra = (sg.outer_start_inset.axis_get(axis) - sg.own_mbp_start.axis_get(axis))
            + (sg.outer_end_inset.axis_get(axis) - sg.own_mbp_end.axis_get(axis));
        push_one(tree, span_oz, floor + own_margin + ancestor_extra);
    }
}

/// Resolves a row-only subgrid's border-box outer width & content-box inner width consistently
/// with `position_subgrid` (`box-sizing: content-box`, `min`/`max`, and `scrollbar_gutter`).
pub(super) fn resolve_subgrid_box_width(
    tree: &LayoutView<'_>,
    node: NodeId,
    area_w: f32,
) -> (f32, f32, Size<f32>) {
    let calc = |v, b| tree.resolve_calc_value(v, b);
    let s = tree.style(node);
    let m = s.margin().resolve_or_zero(Some(area_w), calc);
    let b = s.border().resolve_or_zero(Some(area_w), calc);
    let p = s.padding().resolve_or_zero(Some(area_w), calc);
    let pb = (b + p).sum_axes();
    let bsa_w = if s.box_sizing() == BoxSizing::ContentBox { pb.width } else { 0.0 };
    let inh_w = s.size().width.maybe_resolve(Some(area_w), calc).map(|v| v + bsa_w);
    let min_w = s.min_size().width.maybe_resolve(Some(area_w), calc).map(|v| v + bsa_w).unwrap_or(pb.width).max(pb.width);
    let max_w = s.max_size().width.maybe_resolve(Some(area_w), calc).map(|v| v + bsa_w);
    let outer_w = inh_w
        .unwrap_or((area_w - m.horizontal_axis_sum()).max(0.0))
        .maybe_clamp(Some(min_w), max_w)
        .max(pb.width);
    let sb_x = if s.overflow().y == Overflow::Scroll { s.scrollbar_width() } else { 0.0 };
    let inner_w = (outer_w - pb.width - sb_x).max(0.0);
    (outer_w, inner_w, pb)
}
