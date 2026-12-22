//! Independent-row sizing for column-only subgrids (`grid-template-columns: subgrid` with
//! independent rows), used both during parent block sizing and final positioning.

use core::ops::Range;

use taffy::geometry::{AbsoluteAxis, AbstractAxis, Line, Rect, Size};
use taffy::style::{AlignContent, AlignItems, AvailableSpace};
use taffy::tree::{LayoutInput, LayoutPartialTree, RequestedAxis, RunMode, SizingMode};
use taffy::util::MaybeMath;

use super::super::view::LayoutView;
use super::distribute::align_tracks;
use super::expand::make_grid_item;
use super::explicit::{
    AutoRepeatStrategy, compute_container_constants, compute_explicit_grid_size_in_axis,
    initialize_grid_tracks,
};
use super::measure::{TrackEstimateMode, compute_adopted_axis_size};
use super::position::place_subgrid_children;
use super::sizing::track_sizing_algorithm;
use super::types::{SubTrack, TrackCounts};

/// Measures a column-only subgrid's block height using its adopted parent column track sizes.
pub(super) fn measure_col_subgrid_block_size(
    tree: &mut LayoutView<'_>,
    sg_idx: usize,
    parent_cols_range: Range<usize>,
    known: Size<Option<f32>>,
    parent_grid_area: Size<Option<f32>>,
    avail_block: AvailableSpace,
) -> f32 {
    let mark = tree.subgrid_scratch.mark();
    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    let node = sg.node;
    let inputs = LayoutInput {
        run_mode: RunMode::ComputeSize,
        sizing_mode: SizingMode::InherentSize,
        axis: RequestedAxis::Vertical,
        known_dimensions: known,
        known_dimensions_are_definite: Size {
            width: known.width.is_some(),
            height: known.height.is_some(),
        },
        parent_size: parent_grid_area,
        available_space: Size {
            width: known
                .width
                .or(parent_grid_area.width)
                .map_or(AvailableSpace::MaxContent, AvailableSpace::Definite),
            height: avail_block,
        },
        vertical_margins_are_collapsible: Line::FALSE,
    };
    let style = tree.style(node);
    let c = compute_container_constants(tree, &style, inputs);
    let auto_fit_size = c
        .outer_node_size
        .or(c.max_size)
        .or(c.min_size)
        .maybe_clamp(c.min_size, c.max_size)
        .maybe_max(c.padding_border_size)
        .maybe_sub(c.content_box_inset.sum_axes());
    let auto_strat = if c.outer_node_size.height.or(c.max_size.height).is_some() {
        AutoRepeatStrategy::MaxRepetitionsThatDoNotOverflow
    } else {
        AutoRepeatStrategy::MinRepetitionsThatDoOverflow
    };
    let (row_auto_rep, explicit_rows) = compute_explicit_grid_size_in_axis(
        &style,
        auto_fit_size.height,
        auto_strat,
        |v, b| tree.resolve_calc_value(v, b),
        AbsoluteAxis::Vertical,
    );
    drop(style);

    let effective_row_counts = if sg.indep_row_counts.len() > 0 {
        sg.indep_row_counts
    } else {
        TrackCounts {
            negative_implicit: 0,
            explicit: explicit_rows.max(1),
            positive_implicit: 0,
        }
    };
    let child_range = sg.children_range();
    let mut tracks_buf = core::mem::take(&mut tree.subgrid_scratch.tracks);
    let rows_range = {
        let style = tree.style(node);
        initialize_grid_tracks(
            &mut tracks_buf,
            effective_row_counts,
            &style,
            AbsoluteAxis::Vertical,
            row_auto_rep,
            |row_idx| {
                let oz = (row_idx as i16) - (effective_row_counts.negative_implicit as i16);
                tree.subgrid_scratch.sub_children[child_range.clone()]
                    .iter()
                    .any(|ch| ch.local_row.start <= oz && oz < ch.local_row.end)
            },
        )
    };
    tree.subgrid_scratch.tracks = tracks_buf;

    let items_base = tree.subgrid_scratch.items.len();
    for ci in child_range {
        let ch = tree.subgrid_scratch.sub_children[ci];
        let col_w = compute_adopted_axis_size(
            &tree.subgrid_scratch.tracks[parent_cols_range.clone()],
            sg.root_col_oz.start + ch.local_col.start,
            sg.root_col_oz.start + ch.local_col.end,
            sg.indep_col_counts,
            if ch.local_col.start == 0 { sg.outer_start_inset.width } else { sg.half_gap_diff.width },
            if ch.local_col.end == sg.adopted_col_count as i16 { sg.outer_end_inset.width } else { sg.half_gap_diff.width },
        );
        let item = make_grid_item(tree, ch.node, c.align_items, c.justify_items, ch.local_col, ch.local_row, Rect::zero(), Some(col_w), ch.subgrid_idx);
        tree.subgrid_scratch.items.push(item);
    }
    let items_end = tree.subgrid_scratch.items.len();

    let rows_len = rows_range.len();
    for idx in items_base..items_end {
        let item = &mut tree.subgrid_scratch.items[idx];
        let rs = effective_row_counts.oz_to_track_vec_index(item.row_oz.start) as u16;
        let re = effective_row_counts.oz_to_track_vec_index(item.row_oz.end) as u16;
        item.row_idx = Line { start: rs, end: re.max(rs + 1).min(rows_len.saturating_sub(1) as u16) };
        let rr = item.track_range_excluding_lines(AbstractAxis::Block);
        let rows = &tree.subgrid_scratch.tracks[rows_range.clone()];
        item.crosses_flexible_row = rows[rr.clone()].iter().any(SubTrack::is_flexible);
        item.crosses_intrinsic_row = rows[rr].iter().any(SubTrack::has_intrinsic_sizing_function);
    }

    track_sizing_algorithm(
        tree,
        AbstractAxis::Block,
        c.inner_min_size.height,
        c.inner_max_size.height,
        c.align_content,
        c.justify_content,
        c.available_grid_space,
        c.inner_node_size,
        rows_range.clone(),
        0..0,
        items_base..items_end,
        TrackEstimateMode::BaseSize,
    );
    let row_sum: f32 = tree.subgrid_scratch.tracks[rows_range].iter().map(|t| t.base_size).sum();
    tree.subgrid_scratch.restore(mark);
    (row_sum + c.content_box_inset.vertical_axis_sum())
        .maybe_clamp(c.min_size.height, c.max_size.height)
        .max(c.padding_border_size.height)
}

/// Measures a row-only subgrid's inline width using its own independent column template inside
/// `SubgridScratch` (0 heap allocs after warm-up, avoiding stock `taffy::compute_grid_layout`).
pub(super) fn measure_row_subgrid_inline_size(
    tree: &mut LayoutView<'_>,
    sg_idx: usize,
    known: Size<Option<f32>>,
    parent_grid_area: Size<Option<f32>>,
    avail_inline: AvailableSpace,
) -> f32 {
    let mark = tree.subgrid_scratch.mark();
    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    let node = sg.node;
    let inputs = LayoutInput {
        run_mode: RunMode::ComputeSize,
        sizing_mode: SizingMode::InherentSize,
        axis: RequestedAxis::Horizontal,
        known_dimensions: known,
        known_dimensions_are_definite: Size {
            width: known.width.is_some(),
            height: known.height.is_some(),
        },
        parent_size: parent_grid_area,
        available_space: Size {
            width: avail_inline,
            height: known
                .height
                .or(parent_grid_area.height)
                .map_or(AvailableSpace::MaxContent, AvailableSpace::Definite),
        },
        vertical_margins_are_collapsible: Line::FALSE,
    };
    let style = tree.style(node);
    let c = compute_container_constants(tree, &style, inputs);
    let auto_fit_size = c
        .outer_node_size
        .or(c.max_size)
        .or(c.min_size)
        .maybe_clamp(c.min_size, c.max_size)
        .maybe_max(c.padding_border_size)
        .maybe_sub(c.content_box_inset.sum_axes());
    let auto_strat = if c.outer_node_size.width.or(c.max_size.width).is_some() {
        AutoRepeatStrategy::MaxRepetitionsThatDoNotOverflow
    } else {
        AutoRepeatStrategy::MinRepetitionsThatDoOverflow
    };
    let (col_auto_rep, explicit_cols) = compute_explicit_grid_size_in_axis(
        &style,
        auto_fit_size.width,
        auto_strat,
        |v, b| tree.resolve_calc_value(v, b),
        AbsoluteAxis::Horizontal,
    );
    drop(style);

    let (child_range, col_counts, _) = place_subgrid_children(
        tree,
        node,
        explicit_cols,
        sg.adopted_row_count,
        None,
        Some(sg.adopted_row_count),
    );
    let mut tracks_buf = core::mem::take(&mut tree.subgrid_scratch.tracks);
    let cols_range = {
        let style = tree.style(node);
        initialize_grid_tracks(
            &mut tracks_buf,
            col_counts,
            &style,
            AbsoluteAxis::Horizontal,
            col_auto_rep,
            |col_idx| {
                let oz = (col_idx as i16) - (col_counts.negative_implicit as i16);
                tree.subgrid_scratch.sub_children[child_range.clone()]
                    .iter()
                    .any(|ch| ch.local_col.start <= oz && oz < ch.local_col.end)
            },
        )
    };
    tree.subgrid_scratch.tracks = tracks_buf;

    let items_base = tree.subgrid_scratch.items.len();
    for ci in child_range {
        let ch = tree.subgrid_scratch.sub_children[ci];
        let mut item = make_grid_item(
            tree,
            ch.node,
            c.align_items,
            c.justify_items,
            ch.local_col,
            ch.local_row,
            Rect::zero(),
            None,
            None,
        );
        let cs = col_counts.oz_to_track_vec_index(item.col_oz.start) as u16;
        let ce = col_counts.oz_to_track_vec_index(item.col_oz.end) as u16;
        item.col_idx = Line {
            start: cs,
            end: ce.max(cs + 1).min(cols_range.len().saturating_sub(1) as u16),
        };
        let cr = item.track_range_excluding_lines(AbstractAxis::Inline);
        let cols = &tree.subgrid_scratch.tracks[cols_range.clone()];
        item.crosses_flexible_col = cols[cr.clone()].iter().any(SubTrack::is_flexible);
        item.crosses_intrinsic_col = cols[cr].iter().any(SubTrack::has_intrinsic_sizing_function);
        tree.subgrid_scratch.items.push(item);
    }
    let items_end = tree.subgrid_scratch.items.len();

    track_sizing_algorithm(
        tree,
        AbstractAxis::Inline,
        c.inner_min_size.width,
        c.inner_max_size.width,
        c.justify_content,
        c.align_content,
        c.available_grid_space,
        c.inner_node_size,
        cols_range.clone(),
        0..0,
        items_base..items_end,
        TrackEstimateMode::MaxDefinite,
    );
    let col_sum: f32 = tree.subgrid_scratch.tracks[cols_range].iter().map(|t| t.base_size).sum();
    tree.subgrid_scratch.restore(mark);
    (col_sum + c.content_box_inset.horizontal_axis_sum())
        .maybe_clamp(c.min_size.width, c.max_size.width)
        .max(c.padding_border_size.width)
}

/// Sizes & aligns a column-only subgrid's independent rows during final positioning.
#[allow(clippy::too_many_arguments)]
pub(super) fn size_and_align_col_subgrid_rows(
    tree: &mut LayoutView<'_>,
    sg_idx: usize,
    adopted_cols: &Range<usize>,
    adopted_col_counts: TrackCounts,
    width: f32,
    content_h: f32,
    padding: Rect<f32>,
    border: Rect<f32>,
    align_content: AlignContent,
    justify_content: AlignContent,
    align_items: AlignItems,
    justify_items: AlignItems,
) -> (Range<usize>, TrackCounts) {
    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    let node = sg.node;
    let (row_auto_rep, explicit_rows) = {
        let style = tree.style(node);
        compute_explicit_grid_size_in_axis(
            &style,
            Some(content_h),
            AutoRepeatStrategy::MaxRepetitionsThatDoNotOverflow,
            |v, b| tree.resolve_calc_value(v, b),
            AbsoluteAxis::Vertical,
        )
    };
    let row_counts = if sg.indep_row_counts.len() > 0 {
        sg.indep_row_counts
    } else {
        TrackCounts { negative_implicit: 0, explicit: explicit_rows.max(1), positive_implicit: 0 }
    };
    let child_range = sg.children_range();
    let mut tracks_buf = core::mem::take(&mut tree.subgrid_scratch.tracks);
    let rows_range = {
        let style = tree.style(node);
        initialize_grid_tracks(
            &mut tracks_buf,
            row_counts,
            &style,
            AbsoluteAxis::Vertical,
            row_auto_rep,
            |r_idx| {
                let oz = (r_idx as i16) - (row_counts.negative_implicit as i16);
                tree.subgrid_scratch.sub_children[child_range.clone()]
                    .iter()
                    .any(|ch| ch.local_row.start <= oz && oz < ch.local_row.end)
            },
        )
    };
    tree.subgrid_scratch.tracks = tracks_buf;

    let items_base = tree.subgrid_scratch.items.len();
    for ci in child_range {
        let ch = tree.subgrid_scratch.sub_children[ci];
        let col_w = compute_adopted_axis_size(
            &tree.subgrid_scratch.tracks[adopted_cols.clone()],
            sg.root_col_oz.start + ch.local_col.start,
            sg.root_col_oz.start + ch.local_col.end,
            adopted_col_counts,
            if ch.local_col.start == 0 { sg.outer_start_inset.width } else { sg.half_gap_diff.width },
            if ch.local_col.end == sg.adopted_col_count as i16 { sg.outer_end_inset.width } else { sg.half_gap_diff.width },
        );
        let item = make_grid_item(tree, ch.node, align_items, justify_items, ch.local_col, ch.local_row, Rect::zero(), Some(col_w), ch.subgrid_idx);
        tree.subgrid_scratch.items.push(item);
    }
    let items_end = tree.subgrid_scratch.items.len();

    let rows_len = rows_range.len();
    for idx in items_base..items_end {
        let item = &mut tree.subgrid_scratch.items[idx];
        let rs = row_counts.oz_to_track_vec_index(item.row_oz.start) as u16;
        let re = row_counts.oz_to_track_vec_index(item.row_oz.end) as u16;
        item.row_idx = Line { start: rs, end: re.max(rs + 1).min(rows_len.saturating_sub(1) as u16) };
        let rr = item.track_range_excluding_lines(AbstractAxis::Block);
        let rows = &tree.subgrid_scratch.tracks[rows_range.clone()];
        item.crosses_flexible_row = rows[rr.clone()].iter().any(SubTrack::is_flexible);
        item.crosses_intrinsic_row = rows[rr].iter().any(SubTrack::has_intrinsic_sizing_function);
    }

    let inner_w = (width - (padding + border).horizontal_axis_sum()).max(0.0);
    track_sizing_algorithm(
        tree,
        AbstractAxis::Block,
        None,
        None,
        align_content,
        justify_content,
        Size { width: AvailableSpace::Definite(inner_w), height: AvailableSpace::Definite(content_h) },
        Size { width: Some(inner_w), height: Some(content_h) },
        rows_range.clone(),
        0..0,
        items_base..items_end,
        TrackEstimateMode::BaseSize,
    );
    tree.subgrid_scratch.items.truncate(items_base);
    align_tracks(
        content_h,
        Line { start: padding.top, end: padding.bottom },
        Line { start: border.top, end: border.bottom },
        &mut tree.subgrid_scratch.tracks[rows_range.clone()],
        align_content,
        false,
    );
    (rows_range, row_counts)
}
