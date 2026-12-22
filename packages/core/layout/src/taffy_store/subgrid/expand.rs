//! Subgrid tree construction, MBP / gap-difference inset propagation, and recursive hoisting
//! of subgrid items into the owning grid's inline and block track sizing passes.

use core::ops::Range;

use nativeview_store::Length;
use nativeview_tables::tables::Display as NvDisplay;

use taffy::geometry::{AbsoluteAxis, AbstractAxis, Line, Rect, Size};
use taffy::style::{AlignItems, AvailableSpace, CoreStyle, Direction, GridContainerStyle, GridItemStyle};
use taffy::tree::{LayoutPartialTree, NodeId};
use taffy::util::{MaybeResolve, ResolveOrZero};

use super::super::view::LayoutView;
use super::explicit::{
    AutoRepeatStrategy, compute_explicit_grid_size_in_axis, initialize_grid_tracks,
};
use super::measure::{TrackEstimateMode, compute_adopted_axis_size};
use super::position::place_subgrid_children;
use super::sizing::track_sizing_algorithm;
use super::types::{AxisExt, SendCompact, SubGridItem, SubTrack, SubgridNode, TrackCounts};

#[inline]
fn has_explicit_subgrid_gap(raw: Length) -> bool {
    !raw.is_auto() && !(raw.is_points() && raw.value() == 0.0)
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

/// Resolves a subgrid container's own MBP and effective gap / edge insets relative to its parent.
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
    direction: Direction,
) -> SubgridNode {
    let calc = |v, b| tree.resolve_calc_value(v, b);
    let s = tree.style(node);
    let margin = s.margin().resolve_or_zero(parent_inner_size.width, calc);
    let border = s.border().resolve_or_zero(parent_inner_size.width, calc);
    let padding = s.padding().resolve_or_zero(parent_inner_size.width, calc);
    let (raw_col_gap, raw_row_gap) = s.raw_gap_lengths();
    let gap_lp = s.gap();
    drop(s);

    let (mbp_x_start, mbp_x_end) = if direction.is_rtl() {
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
        indep_col_counts: TrackCounts::default(),
        indep_row_counts: TrackCounts::default(),
        children_placed: false,
    }
}

/// Pushes synthetic MBP floors for first/last adopted track of `sg` (CSS Grid 2 §2.3) plus
/// explicit definite `size`/`min_size` floor on the subgrid itself if specified.
fn push_subgrid_floors(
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
    let sz_floor = s
        .size()
        .axis_get(axis)
        .maybe_resolve(basis, calc)
        .or_else(|| s.min_size().axis_get(axis).maybe_resolve(basis, calc));
    drop(s);
    if let Some(floor) = sz_floor {
        let extra = (sg.outer_start_inset.axis_get(axis) - sg.own_mbp_start.axis_get(axis))
            + (sg.outer_end_inset.axis_get(axis) - sg.own_mbp_end.axis_get(axis));
        push_one(tree, span_oz, floor + extra);
    }
}

/// Recursively places a column-subgrid's children and hoists all participating items into
/// `scratch.items` for the root grid's inline track sizing pass.
#[allow(clippy::too_many_arguments)]
pub(super) fn expand_col_subgrid_for_inline(
    tree: &mut LayoutView<'_>,
    sg_idx: usize,
    root_gap: Size<f32>,
    parent_inner_size: Size<Option<f32>>,
    root_col_counts: TrackCounts,
    root_row_counts: TrackCounts,
    direction: Direction,
) {
    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    let s = tree.style(sg.node);
    let align_items = s.align_items();
    let justify_items = s.justify_items();
    let (_, explicit_rows) = if sg.subgrid_rows {
        (0, sg.adopted_row_count)
    } else {
        compute_explicit_grid_size_in_axis(
            &s,
            None,
            AutoRepeatStrategy::MaxRepetitionsThatDoNotOverflow,
            |v, b| tree.resolve_calc_value(v, b),
            AbsoluteAxis::Vertical,
        )
    };
    drop(s);

    let (children_range, _, indep_row_counts) = place_subgrid_children(
        tree,
        sg.node,
        sg.adopted_col_count,
        explicit_rows,
        Some(sg.adopted_col_count),
        sg.subgrid_rows.then_some(sg.adopted_row_count),
    );
    {
        let slot = &mut tree.subgrid_scratch.subgrids[sg_idx];
        slot.children_start = children_range.start as u32;
        slot.children_len = children_range.len() as u32;
        slot.children_placed = true;
        slot.indep_col_counts = root_col_counts;
        if !slot.subgrid_rows {
            slot.indep_row_counts = indep_row_counts;
        }
    }

    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    push_subgrid_floors(tree, &sg, AbstractAxis::Inline, parent_inner_size, root_col_counts, root_row_counts);

    for ci in children_range {
        let ch = tree.subgrid_scratch.sub_children[ci];
        let cs = tree.style(ch.node);
        let child_is_grid = cs.effective_display() == NvDisplay::Grid;
        let child_sg_c = child_is_grid && cs.is_subgrid_columns();
        let child_sg_r = child_is_grid && cs.is_subgrid_rows() && sg.subgrid_rows;
        drop(cs);

        let mapped_col = Line {
            start: sg.root_col_oz.start + ch.local_col.start,
            end: sg.root_col_oz.start + ch.local_col.end,
        };
        let mapped_row = if sg.subgrid_rows {
            Line {
                start: sg.root_row_oz.start + ch.local_row.start,
                end: sg.root_row_oz.start + ch.local_row.end,
            }
        } else {
            sg.root_row_oz
        };

        if child_sg_c || child_sg_r {
            let nested = build_subgrid_node(
                tree,
                ch.node,
                child_sg_c,
                child_sg_r,
                mapped_col,
                mapped_row,
                ch.local_col,
                ch.local_row,
                sg.adopted_col_count,
                sg.adopted_row_count,
                sg.outer_start_inset,
                sg.outer_end_inset,
                sg.effective_gap,
                root_gap,
                parent_inner_size,
                direction,
            );
            let nested_idx = tree.subgrid_scratch.subgrids.len();
            tree.subgrid_scratch.subgrids.push(nested);
            tree.subgrid_scratch.sub_children[ci].subgrid_idx = Some(nested_idx as u32);
            if child_sg_c {
                expand_col_subgrid_for_inline(
                    tree,
                    nested_idx,
                    root_gap,
                    parent_inner_size,
                    root_col_counts,
                    root_row_counts,
                    direction,
                );
                continue;
            }
        }

        let extra_left = if ch.local_col.start == 0 { sg.outer_start_inset.width } else { sg.half_gap_diff.width };
        let extra_right = if ch.local_col.end == sg.adopted_col_count as i16 { sg.outer_end_inset.width } else { sg.half_gap_diff.width };
        let item = make_grid_item(
            tree,
            ch.node,
            align_items,
            justify_items,
            mapped_col,
            mapped_row,
            Rect { left: extra_left, right: extra_right, top: 0.0, bottom: 0.0 },
            None,
            tree.subgrid_scratch.sub_children[ci].subgrid_idx,
        );
        tree.subgrid_scratch.items.push(item);
    }
}

/// Sizes a row-only subgrid's independent column tracks using its known inline width from the
/// parent grid, placing its children (clamped to `adopted_row_count`) and hoisting block items.
#[allow(clippy::too_many_arguments)]
pub(super) fn expand_row_subgrid_for_block(
    tree: &mut LayoutView<'_>,
    sg_idx: usize,
    root_cols_range: Range<usize>,
    root_col_counts: TrackCounts,
    root_row_counts: TrackCounts,
    root_gap: Size<f32>,
    parent_inner_size: Size<Option<f32>>,
    direction: Direction,
    owner_cols_range: Range<usize>,
    owner_col_counts: TrackCounts,
) {
    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    let (child_col_tracks, child_col_counts, use_owner_cols_for_width) = if !sg.subgrid_cols {
        let sg_area_w = compute_adopted_axis_size(
            &tree.subgrid_scratch.tracks[owner_cols_range.clone()],
            sg.root_col_oz.start,
            sg.root_col_oz.end,
            owner_col_counts,
            0.0,
            0.0,
        );
        let calc = |v, b| tree.resolve_calc_value(v, b);
        let s = tree.style(sg.node);
        let sg_margin = s.margin().resolve_or_zero(Some(sg_area_w), calc);
        let sg_border = s.border().resolve_or_zero(Some(sg_area_w), calc);
        let sg_padding = s.padding().resolve_or_zero(Some(sg_area_w), calc);
        let sg_pb_w = (sg_border + sg_padding).horizontal_axis_sum();
        let sg_outer_w = s
            .size()
            .width
            .maybe_resolve(Some(sg_area_w), calc)
            .unwrap_or((sg_area_w - sg_margin.horizontal_axis_sum()).max(0.0))
            .max(sg_pb_w);
        let sg_inner_w = (sg_outer_w - sg_pb_w).max(0.0);
        let justify_content = s.grid_align_content(AbstractAxis::Inline);
        let align_content = s.grid_align_content(AbstractAxis::Block);
        let align_items = s.align_items();
        let justify_items = s.justify_items();
        let (col_auto_rep, explicit_cols) = compute_explicit_grid_size_in_axis(
            &s,
            Some(sg_inner_w),
            AutoRepeatStrategy::MaxRepetitionsThatDoNotOverflow,
            calc,
            AbsoluteAxis::Horizontal,
        );
        drop(s);

        let (children_range, indep_col_counts) = if sg.children_placed {
            (sg.children_range(), sg.indep_col_counts)
        } else {
            let (cr, ic, _) = place_subgrid_children(
                tree,
                sg.node,
                explicit_cols,
                sg.adopted_row_count,
                None,
                Some(sg.adopted_row_count),
            );
            let slot = &mut tree.subgrid_scratch.subgrids[sg_idx];
            slot.children_start = cr.start as u32;
            slot.children_len = cr.len() as u32;
            slot.children_placed = true;
            slot.indep_col_counts = ic;
            (cr, ic)
        };

        let mut tracks_buf = core::mem::take(&mut tree.subgrid_scratch.tracks);
        let indep_cols = {
            let s = tree.style(sg.node);
            initialize_grid_tracks(
                &mut tracks_buf,
                indep_col_counts,
                &s,
                AbsoluteAxis::Horizontal,
                col_auto_rep,
                |col_idx| {
                    let oz = (col_idx as i16) - (indep_col_counts.negative_implicit as i16);
                    tree.subgrid_scratch.sub_children[children_range.clone()]
                        .iter()
                        .any(|ch| ch.local_col.start <= oz && oz < ch.local_col.end)
                },
            )
        };
        tree.subgrid_scratch.tracks = tracks_buf;

        let tmp_base = tree.subgrid_scratch.items.len();
        for ci in children_range {
            let ch = tree.subgrid_scratch.sub_children[ci];
            let mut item = make_grid_item(tree, ch.node, align_items, justify_items, ch.local_col, ch.local_row, Rect::zero(), None, None);
            let cs = indep_col_counts.oz_to_track_vec_index(ch.local_col.start) as u16;
            let ce = indep_col_counts.oz_to_track_vec_index(ch.local_col.end) as u16;
            item.col_idx = Line { start: cs, end: ce.max(cs + 1).min(indep_cols.len().saturating_sub(1) as u16) };
            let cr = item.track_range_excluding_lines(AbstractAxis::Inline);
            let cols = &tree.subgrid_scratch.tracks[indep_cols.clone()];
            item.crosses_flexible_col = cols[cr.clone()].iter().any(SubTrack::is_flexible);
            item.crosses_intrinsic_col = cols[cr].iter().any(SubTrack::has_intrinsic_sizing_function);
            tree.subgrid_scratch.items.push(item);
        }
        let tmp_end = tree.subgrid_scratch.items.len();
        track_sizing_algorithm(
            tree,
            AbstractAxis::Inline,
            None,
            None,
            justify_content,
            align_content,
            Size { width: AvailableSpace::Definite(sg_inner_w), height: AvailableSpace::MaxContent },
            Size { width: Some(sg_inner_w), height: None },
            indep_cols.clone(),
            0..0,
            tmp_base..tmp_end,
            TrackEstimateMode::MaxDefinite,
        );
        tree.subgrid_scratch.items.truncate(tmp_base);

        let slot = &mut tree.subgrid_scratch.subgrids[sg_idx];
        slot.indep_col_start = indep_cols.start as u32;
        slot.indep_col_len = indep_cols.len() as u32;
        slot.indep_col_counts = indep_col_counts;
        (indep_cols, indep_col_counts, false)
    } else {
        (root_cols_range.clone(), root_col_counts, true)
    };

    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    push_subgrid_floors(tree, &sg, AbstractAxis::Block, parent_inner_size, root_col_counts, root_row_counts);
    let s = tree.style(sg.node);
    let align_items = s.align_items();
    let justify_items = s.justify_items();
    drop(s);

    for ci in sg.children_range() {
        let ch = tree.subgrid_scratch.sub_children[ci];
        let mapped_row = Line {
            start: sg.root_row_oz.start + ch.local_row.start,
            end: sg.root_row_oz.start + ch.local_row.end,
        };
        let mapped_col = if use_owner_cols_for_width {
            Line {
                start: sg.root_col_oz.start + ch.local_col.start,
                end: sg.root_col_oz.start + ch.local_col.end,
            }
        } else {
            ch.local_col
        };

        let nested_idx = if let Some(existing) = ch.subgrid_idx {
            Some(existing as usize)
        } else {
            let cs = tree.style(ch.node);
            let child_is_grid = cs.effective_display() == NvDisplay::Grid;
            let child_sg_r = child_is_grid && cs.is_subgrid_rows();
            let child_sg_c = child_is_grid && cs.is_subgrid_columns() && sg.subgrid_cols;
            drop(cs);
            if child_sg_r {
                let nested = build_subgrid_node(
                    tree,
                    ch.node,
                    child_sg_c,
                    true,
                    mapped_col,
                    mapped_row,
                    ch.local_col,
                    ch.local_row,
                    sg.adopted_col_count,
                    sg.adopted_row_count,
                    sg.outer_start_inset,
                    sg.outer_end_inset,
                    sg.effective_gap,
                    root_gap,
                    parent_inner_size,
                    direction,
                );
                let idx = tree.subgrid_scratch.subgrids.len();
                tree.subgrid_scratch.subgrids.push(nested);
                tree.subgrid_scratch.sub_children[ci].subgrid_idx = Some(idx as u32);
                Some(idx)
            } else {
                None
            }
        };

        if let Some(n_idx) = nested_idx
            && tree.subgrid_scratch.subgrids[n_idx].subgrid_rows
        {
            expand_row_subgrid_for_block(
                tree,
                n_idx,
                root_cols_range.clone(),
                root_col_counts,
                root_row_counts,
                root_gap,
                parent_inner_size,
                direction,
                child_col_tracks.clone(),
                child_col_counts,
            );
            continue;
        }

        let extra_top = if ch.local_row.start == 0 { sg.outer_start_inset.height } else { sg.half_gap_diff.height };
        let extra_bottom = if ch.local_row.end == sg.adopted_row_count as i16 { sg.outer_end_inset.height } else { sg.half_gap_diff.height };
        let (extra_left, extra_right) = if use_owner_cols_for_width {
            (
                if ch.local_col.start == 0 { sg.outer_start_inset.width } else { sg.half_gap_diff.width },
                if ch.local_col.end == sg.adopted_col_count as i16 { sg.outer_end_inset.width } else { sg.half_gap_diff.width },
            )
        } else {
            (0.0, 0.0)
        };
        let known_width = compute_adopted_axis_size(
            &tree.subgrid_scratch.tracks[child_col_tracks.clone()],
            mapped_col.start,
            mapped_col.end,
            child_col_counts,
            extra_left,
            extra_right,
        );
        let item = make_grid_item(
            tree,
            ch.node,
            align_items,
            justify_items,
            sg.root_col_oz,
            mapped_row,
            Rect { left: extra_left, right: extra_right, top: extra_top, bottom: extra_bottom },
            Some(known_width),
            nested_idx.map(|i| i as u32),
        );
        tree.subgrid_scratch.items.push(item);
    }
}
