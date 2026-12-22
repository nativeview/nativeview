//! Independent-axis sizing for 1D subgrids (`grid-template-columns: subgrid` with independent
//! rows and `grid-template-rows: subgrid` with independent columns), supporting nested
//! column/row/orthogonal subgrids and `repeat(auto-fill | auto-fit)` independent tracks.

use core::ops::Range;

use nativeview_tables::tables::Display as NvDisplay;

use taffy::geometry::{AbsoluteAxis, AbstractAxis, Line, Rect, Size};
use taffy::style::{AlignContent, AlignItems, AvailableSpace, CoreStyle, Direction, GridContainerStyle};
use taffy::tree::{LayoutInput, LayoutPartialTree, RequestedAxis, RunMode, SizingMode};
use taffy::util::{MaybeMath, ResolveOrZero};

use super::super::view::LayoutView;
use super::distribute::align_tracks;
use super::expand::{
    build_subgrid_node, expand_col_subgrid_for_inline, expand_row_subgrid_for_block,
    make_grid_item,
};
use super::explicit::{
    AutoRepeatStrategy, compute_container_constants, compute_explicit_grid_size_in_axis,
    initialize_grid_tracks,
};
use super::measure::{TrackEstimateMode, compute_adopted_axis_size};
use super::position::{place_subgrid_children, re_place_subgrid_children_in_place};
use super::sizing::{resolve_single_axis_item_indexes_and_flags, track_sizing_algorithm};
use super::types::TrackCounts;

/// Builds block-sizing items for a column-only subgrid's independent rows, hoisting any nested
/// orthogonal row-subgrid children (Pattern B) directly into `items`.
#[allow(clippy::too_many_arguments)]
fn build_col_subgrid_row_items(
    tree: &mut LayoutView<'_>,
    sg_idx: usize,
    adopted_cols: Range<usize>,
    adopted_col_counts: TrackCounts,
    row_counts: TrackCounts,
    sg_row_gap: f32,
    sg_inner_size: Size<Option<f32>>,
    align_items: AlignItems,
    justify_items: AlignItems,
) -> Range<usize> {
    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    let col_owner_dir = if sg.col_owner_rtl { Direction::Rtl } else { Direction::Ltr };
    let child_range = sg.children_range();
    let items_base = tree.subgrid_scratch.items.len();
    for ci in child_range {
        let ch = tree.subgrid_scratch.sub_children[ci];
        if let Some(n_idx) = ch.subgrid_idx
            && tree.subgrid_scratch.subgrids[n_idx as usize].subgrid_rows
        {
            expand_row_subgrid_for_block(
                tree,
                n_idx as usize,
                adopted_cols.clone(),
                adopted_col_counts,
                row_counts,
                Size { width: sg.effective_gap.width, height: sg_row_gap },
                sg_inner_size,
                col_owner_dir,
                adopted_cols.clone(),
                adopted_col_counts,
            );
            continue;
        }
        let col_w = compute_adopted_axis_size(
            &tree.subgrid_scratch.tracks[adopted_cols.clone()],
            sg.root_col_oz.start + ch.local_col.start,
            sg.root_col_oz.start + ch.local_col.end,
            adopted_col_counts,
            if ch.local_col.start == 0 { sg.outer_start_inset.width } else { sg.half_gap_diff.width },
            if ch.local_col.end == sg.adopted_col_count as i16 { sg.outer_end_inset.width } else { sg.half_gap_diff.width },
        );
        let item = make_grid_item(
            tree,
            ch.node,
            align_items,
            justify_items,
            ch.local_col,
            ch.local_row,
            Rect::zero(),
            Some(col_w),
            ch.subgrid_idx,
        );
        tree.subgrid_scratch.items.push(item);
    }
    items_base..tree.subgrid_scratch.items.len()
}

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
    let sg_row_gap = style.gap().height.resolve_or_zero(c.inner_node_size.height, |v, b| tree.resolve_calc_value(v, b));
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

    let effective_row_counts = if sg.indep_row_counts.len() > 0 && sg.indep_row_counts.explicit == explicit_rows {
        sg.indep_row_counts
    } else if sg.children_placed {
        let (_, rc) = re_place_subgrid_children_in_place(
            tree,
            node,
            sg.children_range(),
            sg.adopted_col_count,
            explicit_rows,
            Some(sg.adopted_col_count),
            None,
        );
        rc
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

    let items_range = build_col_subgrid_row_items(
        tree,
        sg_idx,
        parent_cols_range.clone(),
        sg.indep_col_counts,
        effective_row_counts,
        sg_row_gap,
        c.inner_node_size,
        c.align_items,
        c.justify_items,
    );
    {
        let scratch = &mut *tree.subgrid_scratch;
        let rows = &scratch.tracks[rows_range.clone()];
        resolve_single_axis_item_indexes_and_flags(
            &mut scratch.items[items_range.clone()],
            AbstractAxis::Block,
            effective_row_counts,
            rows,
        );
    }

    // Forward `parent_cols_range` so nested column-only subgrids see real adopted column widths,
    // with `mutate_other_gutters = false` so outer column gutters are never clobbered.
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
        parent_cols_range,
        items_range,
        TrackEstimateMode::BaseSize,
        false,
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
    let sg_col_gap = style.gap().width.resolve_or_zero(c.inner_node_size.width, |v, b| tree.resolve_calc_value(v, b));
    let sg_dir = style.direction();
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
        let cs = tree.style(ch.node);
        let child_sg_c = cs.effective_display() == NvDisplay::Grid && cs.is_subgrid_columns();
        drop(cs);
        if child_sg_c {
            let nested = build_subgrid_node(
                tree,
                ch.node,
                true,
                false,
                ch.local_col,
                ch.local_row,
                ch.local_col,
                ch.local_row,
                0,
                0,
                Size::ZERO,
                Size::ZERO,
                Size { width: sg_col_gap, height: 0.0 },
                Size { width: sg_col_gap, height: 0.0 },
                c.inner_node_size,
                sg_dir,
            );
            let nested_idx = tree.subgrid_scratch.subgrids.len();
            tree.subgrid_scratch.subgrids.push(nested);
            expand_col_subgrid_for_inline(
                tree,
                nested_idx,
                Size { width: sg_col_gap, height: 0.0 },
                c.inner_node_size,
                col_counts,
                TrackCounts::default(),
                sg_dir,
            );
            continue;
        }
        let item = make_grid_item(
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
        tree.subgrid_scratch.items.push(item);
    }
    let items_end = tree.subgrid_scratch.items.len();
    {
        let scratch = &mut *tree.subgrid_scratch;
        let cols = &scratch.tracks[cols_range.clone()];
        resolve_single_axis_item_indexes_and_flags(
            &mut scratch.items[items_base..items_end],
            AbstractAxis::Inline,
            col_counts,
            cols,
        );
    }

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
        false,
    );
    let col_sum: f32 = tree.subgrid_scratch.tracks[cols_range].iter().map(|t| t.base_size).sum();
    tree.subgrid_scratch.restore(mark);
    (col_sum + c.content_box_inset.horizontal_axis_sum())
        .maybe_clamp(c.min_size.width, c.max_size.width)
        .max(c.padding_border_size.width)
}

/// Re-sizes a row-only subgrid's independent columns during `position_subgrid` when its final
/// resolved `content_w` differs from the width used during the block sizing pass.
#[allow(clippy::too_many_arguments)]
pub(super) fn resize_row_subgrid_indep_cols(
    tree: &mut LayoutView<'_>,
    sg_idx: usize,
    content_w: f32,
    justify_content: AlignContent,
    align_content: AlignContent,
    align_items: AlignItems,
    justify_items: AlignItems,
    direction: Direction,
) -> (Range<usize>, TrackCounts) {
    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    let node = sg.node;
    let calc = |v, b| tree.resolve_calc_value(v, b);
    let (col_auto_rep, explicit_cols, sg_col_gap) = {
        let s = tree.style(node);
        let (rep, exp) = compute_explicit_grid_size_in_axis(
            &s,
            Some(content_w),
            AutoRepeatStrategy::MaxRepetitionsThatDoNotOverflow,
            calc,
            AbsoluteAxis::Horizontal,
        );
        let gap = s.gap().width.resolve_or_zero(Some(content_w), calc);
        (rep, exp, gap)
    };

    let col_counts = if sg.indep_col_counts.explicit == explicit_cols && sg.indep_col_counts.len() > 0 {
        sg.indep_col_counts
    } else {
        let (cc, _) = re_place_subgrid_children_in_place(
            tree,
            node,
            sg.children_range(),
            explicit_cols,
            sg.adopted_row_count,
            None,
            Some(sg.adopted_row_count),
        );
        cc
    };
    let children_range = sg.children_range();
    let mut tracks_buf = core::mem::take(&mut tree.subgrid_scratch.tracks);
    let cols_range = {
        let s = tree.style(node);
        initialize_grid_tracks(
            &mut tracks_buf,
            col_counts,
            &s,
            AbsoluteAxis::Horizontal,
            col_auto_rep,
            |col_idx| {
                let oz = (col_idx as i16) - (col_counts.negative_implicit as i16);
                tree.subgrid_scratch.sub_children[children_range.clone()]
                    .iter()
                    .any(|ch| ch.local_col.start <= oz && oz < ch.local_col.end)
            },
        )
    };
    tree.subgrid_scratch.tracks = tracks_buf;

    let items_base = tree.subgrid_scratch.items.len();
    for ci in children_range {
        let ch = tree.subgrid_scratch.sub_children[ci];
        if let Some(n_idx) = ch.subgrid_idx
            && tree.subgrid_scratch.subgrids[n_idx as usize].subgrid_cols
        {
            let slot = &mut tree.subgrid_scratch.subgrids[n_idx as usize];
            slot.col_owner_tracks_start = cols_range.start as u32;
            slot.col_owner_tracks_len = cols_range.len() as u32;
            slot.indep_col_counts = col_counts;
            expand_col_subgrid_for_inline(
                tree,
                n_idx as usize,
                Size { width: sg_col_gap, height: sg.effective_gap.height },
                Size { width: Some(content_w), height: None },
                col_counts,
                TrackCounts::default(),
                direction,
            );
            continue;
        }
        let item = make_grid_item(tree, ch.node, align_items, justify_items, ch.local_col, ch.local_row, Rect::zero(), None, None);
        tree.subgrid_scratch.items.push(item);
    }
    let items_end = tree.subgrid_scratch.items.len();
    {
        let scratch = &mut *tree.subgrid_scratch;
        let cols = &scratch.tracks[cols_range.clone()];
        resolve_single_axis_item_indexes_and_flags(
            &mut scratch.items[items_base..items_end],
            AbstractAxis::Inline,
            col_counts,
            cols,
        );
    }
    track_sizing_algorithm(
        tree,
        AbstractAxis::Inline,
        None,
        None,
        justify_content,
        align_content,
        Size { width: AvailableSpace::Definite(content_w), height: AvailableSpace::MaxContent },
        Size { width: Some(content_w), height: None },
        cols_range.clone(),
        0..0,
        items_base..items_end,
        TrackEstimateMode::MaxDefinite,
        false,
    );
    tree.subgrid_scratch.items.truncate(items_base);
    (cols_range, col_counts)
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
    let calc = |v, b| tree.resolve_calc_value(v, b);
    let (row_auto_rep, explicit_rows, sg_row_gap) = {
        let style = tree.style(node);
        let (rep, exp) = compute_explicit_grid_size_in_axis(
            &style,
            Some(content_h),
            AutoRepeatStrategy::MaxRepetitionsThatDoNotOverflow,
            calc,
            AbsoluteAxis::Vertical,
        );
        let gap = style.gap().height.resolve_or_zero(Some(content_h), calc);
        (rep, exp, gap)
    };
    let row_counts = if sg.indep_row_counts.len() > 0 && sg.indep_row_counts.explicit == explicit_rows {
        sg.indep_row_counts
    } else if sg.children_placed {
        let (_, rc) = re_place_subgrid_children_in_place(
            tree,
            node,
            sg.children_range(),
            sg.adopted_col_count,
            explicit_rows,
            Some(sg.adopted_col_count),
            None,
        );
        rc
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

    let inner_w = (width - (padding + border).horizontal_axis_sum()).max(0.0);
    let items_range = build_col_subgrid_row_items(
        tree,
        sg_idx,
        adopted_cols.clone(),
        adopted_col_counts,
        row_counts,
        sg_row_gap,
        Size { width: Some(inner_w), height: Some(content_h) },
        align_items,
        justify_items,
    );
    {
        let scratch = &mut *tree.subgrid_scratch;
        let rows = &scratch.tracks[rows_range.clone()];
        resolve_single_axis_item_indexes_and_flags(
            &mut scratch.items[items_range.clone()],
            AbstractAxis::Block,
            row_counts,
            rows,
        );
    }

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
        adopted_cols.clone(),
        items_range.clone(),
        TrackEstimateMode::BaseSize,
        false,
    );
    tree.subgrid_scratch.items.truncate(items_range.start);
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
