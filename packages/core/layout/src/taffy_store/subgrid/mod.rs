//! W3C CSS Grid Level 2 `subgrid` layout engine layered over crates.io `taffy 0.17.0`.
//!
//! Grids with no direct in-flow subgrid child take the O(N) zero-alloc fast path straight into
//! stock `taffy::compute_grid_layout`. Grids containing one or more 1D, 2D, or nested subgrids
//! execute this zero-alloc solver backed by [`SubgridScratch`].

mod col;
mod compact;
mod distribute;
mod expand;
mod explicit;
mod item_pos;
mod measure;
mod node_build;
mod placement;
mod position;
mod scope;
mod sizing;
mod spanning;
mod types;

use nativeview_tables::tables::{Display as NvDisplay, GridLayout, Layout as NvLayout};

use taffy::geometry::{AbsoluteAxis, AbstractAxis, Line, Point, Rect, Size};
use taffy::style::{BoxGenerationMode, CoreStyle, GridContainerStyle, GridItemStyle};
use taffy::tree::{
    Baselines, LayoutInput, LayoutOutput, LayoutPartialTree, NodeId, OofCandidates,
    OofPositioningArea, RequestedAxis, RunMode, TraversePartialTree,
};
use taffy::util::{MaybeMath, ResolveOrZero};

use super::flex1d::helpers::OverflowContainer;
use super::view::LayoutView;
use expand::{
    build_subgrid_node, expand_col_subgrid_for_inline, expand_row_subgrid_for_block, make_grid_item,
};
use explicit::{
    AutoRepeatStrategy, GridContainerConstants, compute_container_constants,
    compute_explicit_grid_size_in_axis, initialize_grid_tracks,
};
use measure::{TrackEstimateMode, min_content_contribution};
use placement::{OccupancyGrid, estimate_track_counts, place_grid_items};
use position::{
    align_and_position_item, collect_hidden_and_oof_children, finalize_grid_overflow,
    grid_area_from_tracks, position_subgrid,
};
use distribute::align_tracks;
use sizing::{resolve_item_track_indexes_and_flags, track_sizing_algorithm};
use types::{AxisTrackFrame, BothAxes, OzPlacement, SubPlacement, SubTrack, TrackCounts};

pub(in crate::taffy_store) use types::SubgridScratch;

/// O(direct children) zero-alloc fast-path predicate: returns `true` iff `node` has at least one
/// direct in-flow box child with `display: grid` + `subgrid`, OR an `aspect-ratio` item needing
/// resolved track `parent_basis` pre-ratio clamping (`P1-4`: `D1d`–`D1f`).
#[inline]
pub(in crate::taffy_store) fn has_subgrid_child(tree: &LayoutView<'_>, node: NodeId) -> bool {
    let children = tree.box_children(node);
    let check_resp = tree.responsive_node_count > 0;
    for &cid in children {
        if !check_resp
            && tree.store.try_row::<GridLayout>(cid).is_none()
            && !tree
                .store
                .try_row::<NvLayout>(cid)
                .is_some_and(|l| l.aspect_ratio().is_some_and(|r| r.is_finite() && r > 0.0))
        {
            continue;
        }
        let s = tree.style(taffy::NodeId::from(cid.index() as u64));
        if !s.is_hidden()
            && !s.position().is_out_of_flow()
            && ((s.effective_display() == NvDisplay::Grid
                && (s.is_subgrid_columns() || s.is_subgrid_rows()))
                || s.aspect_ratio().is_some())
        {
            return true;
        }
    }
    false
}

/// Computes full W3C CSS Grid Level 2 layout for a grid container with one or more subgrid children.
pub(in crate::taffy_store) fn compute_subgrid_grid_layout(
    tree: &mut LayoutView<'_>,
    node: NodeId,
    inputs: LayoutInput,
) -> LayoutOutput {
    let style = tree.style(node);
    let mut c: GridContainerConstants = compute_container_constants(tree, &style, inputs);
    let flow = style.grid_auto_flow();

    if inputs.run_mode == RunMode::ComputeSize {
        if let Size { width: Some(w), height: Some(h) } = c.outer_node_size {
            return LayoutOutput::from_outer_size(Size { width: w, height: h });
        }
        if inputs.axis == RequestedAxis::Horizontal
            && let Some(w) = c.outer_node_size.width
        {
            return LayoutOutput::from_outer_size(Size { width: w, height: 0.0 });
        }
    }

    let auto_fit_size = c
        .outer_node_size
        .or(c.max_size)
        .or(c.min_size)
        .maybe_clamp(c.min_size, c.max_size)
        .maybe_max(c.padding_border_size)
        .maybe_sub(c.content_box_inset.sum_axes());
    let auto_strat = c.outer_node_size.or(c.max_size).map(|v| match v {
        Some(_) => AutoRepeatStrategy::MaxRepetitionsThatDoNotOverflow,
        None => AutoRepeatStrategy::MinRepetitionsThatDoOverflow,
    });
    let (col_auto_rep, explicit_cols) = compute_explicit_grid_size_in_axis(
        &style,
        auto_fit_size.width,
        auto_strat.width,
        |v, b| tree.resolve_calc_value(v, b),
        AbsoluteAxis::Horizontal,
    );
    let (row_auto_rep, explicit_rows) = compute_explicit_grid_size_in_axis(
        &style,
        auto_fit_size.height,
        auto_strat.height,
        |v, b| tree.resolve_calc_value(v, b),
        AbsoluteAxis::Vertical,
    );
    let gap_lp = style.gap();
    let root_gap = Size {
        width: gap_lp
            .width
            .resolve_or_zero(c.inner_node_size.width, |v, b| tree.resolve_calc_value(v, b)),
        height: gap_lp
            .height
            .resolve_or_zero(c.inner_node_size.height, |v, b| tree.resolve_calc_value(v, b)),
    };
    drop(style);

    let mark = tree.subgrid_scratch.mark();

    // Collect & place direct in-flow items of the root grid `node`.
    let child_count = tree.child_count(node);
    let direct_base = tree.subgrid_scratch.items.len();
    let p_base = tree.subgrid_scratch.placements.len();
    for order in 0..child_count {
        let child = tree.get_child_id(node, order);
        let cs = tree.style(child);
        if cs.box_generation_mode() == BoxGenerationMode::None || cs.position().is_out_of_flow() {
            continue;
        }
        let col = OzPlacement::from_line(&cs.grid_column(), explicit_cols);
        let row = OzPlacement::from_line(&cs.grid_row(), explicit_rows);
        drop(cs);
        tree.subgrid_scratch.placements.push(SubPlacement { col, row });
        let item = make_grid_item(
            tree,
            child,
            c.align_items,
            c.justify_items,
            Line { start: 0, end: 1 },
            Line { start: 0, end: 1 },
            Rect::zero(),
            None,
            None,
        );
        tree.subgrid_scratch.items.push(item);
    }
    let direct_end = tree.subgrid_scratch.items.len();
    let p_end = tree.subgrid_scratch.placements.len();

    let (est_cols, est_rows) = estimate_track_counts(
        explicit_cols,
        explicit_rows,
        &tree.subgrid_scratch.placements[p_base..p_end],
        None,
        None,
    );
    let (final_col_counts, final_row_counts) = {
        let scratch = &mut *tree.subgrid_scratch;
        let mut occ = OccupancyGrid::new(&mut scratch.occupancy, &mut scratch.occupancy_scratch, est_cols, est_rows);
        let placements = &scratch.placements[p_base..p_end];
        let items = &mut scratch.items[direct_base..direct_end];
        place_grid_items(&mut occ, placements, flow, None, None, |idx, col, row| {
            items[idx].col_oz = col;
            items[idx].row_oz = row;
        });
        let fc = occ.col_counts;
        let fr = occ.row_counts;
        scratch.placements.truncate(p_base);
        (fc, fr)
    };
    let mut tracks_buf = core::mem::take(&mut tree.subgrid_scratch.tracks);
    let (cols_range, rows_range) = {
        let style = tree.style(node);
        let col_len = final_col_counts.len();
        let row_len = final_row_counts.len();
        let occ_cells = &tree.subgrid_scratch.occupancy;
        let cr = initialize_grid_tracks(&mut tracks_buf, final_col_counts, &style, AbsoluteAxis::Horizontal, col_auto_rep, |c_idx| {
            c_idx < col_len && (0..row_len).any(|r| occ_cells[r * col_len + c_idx] != 0)
        });
        let rr = initialize_grid_tracks(&mut tracks_buf, final_row_counts, &style, AbsoluteAxis::Vertical, row_auto_rep, |r_idx| {
            r_idx < row_len && occ_cells[r_idx * col_len..(r_idx + 1) * col_len].iter().any(|&v| v != 0)
        });
        (cr, rr)
    };
    tree.subgrid_scratch.tracks = tracks_buf;

    {
        let scratch = &mut *tree.subgrid_scratch;
        let cols_slice = &scratch.tracks[cols_range.clone()];
        let rows_slice = &scratch.tracks[rows_range.clone()];
        resolve_item_track_indexes_and_flags(&mut scratch.items[direct_base..direct_end], final_col_counts, final_row_counts, cols_slice, rows_slice);
    }

    // Build inline sizing item list (hoisting all column-subgrid descendants).
    let inline_base = tree.subgrid_scratch.items.len();
    for di in direct_base..direct_end {
        let item = tree.subgrid_scratch.items[di];
        let child = item.node.expect("direct item has node");
        let cs = tree.style(child);
        let is_grid = cs.effective_display() == NvDisplay::Grid;
        let sg_c = is_grid && cs.is_subgrid_columns();
        let sg_r = is_grid && cs.is_subgrid_rows();
        drop(cs);

        if sg_c || sg_r {
            let sg = build_subgrid_node(
                tree,
                child,
                sg_c,
                sg_r,
                item.col_oz,
                item.row_oz,
                item.col_oz,
                item.row_oz,
                0,
                0,
                Size::ZERO,
                Size::ZERO,
                root_gap,
                root_gap,
                c.inner_node_size,
                c.direction,
            );
            let sg_idx = tree.subgrid_scratch.subgrids.len();
            tree.subgrid_scratch.subgrids.push(sg);
            tree.subgrid_scratch.items[di].subgrid_idx = Some(sg_idx as u32);
            if sg_c {
                expand_col_subgrid_for_inline(tree, sg_idx, root_gap, c.inner_node_size, final_col_counts, final_row_counts, c.direction);
                continue;
            }
        }
        tree.subgrid_scratch.items.push(tree.subgrid_scratch.items[di]);
    }
    let inline_end = tree.subgrid_scratch.items.len();
    {
        let scratch = &mut *tree.subgrid_scratch;
        let cols_slice = &scratch.tracks[cols_range.clone()];
        let rows_slice = &scratch.tracks[rows_range.clone()];
        resolve_item_track_indexes_and_flags(&mut scratch.items[inline_base..inline_end], final_col_counts, final_row_counts, cols_slice, rows_slice);
    }

    // Inline (Column) track sizing pass.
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
        rows_range.clone(),
        inline_base..inline_end,
        TrackEstimateMode::MaxDefinite,
        true,
    );
    let initial_col_sum: f32 = tree.subgrid_scratch.tracks[cols_range.clone()].iter().map(|t| t.base_size).sum();
    c.inner_node_size.width = c.inner_node_size.width.or(Some(initial_col_sum));

    if inputs.run_mode == RunMode::ComputeSize && inputs.axis == RequestedAxis::Horizontal {
        let width = (initial_col_sum + c.content_box_inset.horizontal_axis_sum())
            .maybe_clamp(c.min_size.width, c.max_size.width)
            .max(c.padding_border_size.width);
        tree.subgrid_scratch.restore(mark);
        return LayoutOutput::from_outer_size(Size { width, height: 0.0 });
    }

    // Build block sizing item list (sizing row-only subgrid independent columns + hoisting row items).
    let block_base = tree.subgrid_scratch.items.len();
    let mut block_end = build_block_items(
        tree,
        direct_base..direct_end,
        cols_range.clone(),
        rows_range.clone(),
        final_col_counts,
        final_row_counts,
        root_gap,
        c.inner_node_size,
        c.direction,
    );

    // Block (Row) track sizing pass.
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
        cols_range.clone(),
        block_base..block_end,
        TrackEstimateMode::BaseSize,
        true,
    );
    let initial_row_sum: f32 = tree.subgrid_scratch.tracks[rows_range.clone()].iter().map(|t| t.base_size).sum();

    let resolved_style_size = inputs.known_dimensions.or(c.preferred_size);
    let mut border_box = Size {
        width: resolved_style_size
            .width
            .unwrap_or(initial_col_sum + c.content_box_inset.horizontal_axis_sum())
            .maybe_clamp(c.min_size.width, c.max_size.width)
            .max(c.padding_border_size.width),
        height: resolved_style_size
            .height
            .unwrap_or(initial_row_sum + c.content_box_inset.vertical_axis_sum())
            .maybe_clamp(c.min_size.height, c.max_size.height)
            .max(c.padding_border_size.height),
    };
    let mut content_box = Size {
        width: (border_box.width - c.content_box_inset.horizontal_axis_sum()).max(0.0),
        height: (border_box.height - c.content_box_inset.vertical_axis_sum()).max(0.0),
    };

    if inputs.run_mode == RunMode::ComputeSize {
        tree.subgrid_scratch.restore(mark);
        return LayoutOutput::from_outer_size(border_box);
    }

    // Percentage / intrinsic contribution re-run pass.
    c.inner_node_size = content_box.map(Some);
    let has_pct_col = tree.subgrid_scratch.tracks[cols_range.clone()].iter().any(SubTrack::uses_percentage);
    let has_pct_row = tree.subgrid_scratch.tracks[rows_range.clone()].iter().any(SubTrack::uses_percentage);
    let mut rerun_cols = c.outer_node_size.width.is_none() && has_pct_col;
    let mut intr_col_changed = false;
    if !rerun_cols {
        for idx in inline_base..inline_end {
            let it = tree.subgrid_scratch.items[idx];
            if !it.crosses_intrinsic_col {
                continue;
            }
            let prev = it.min_content_cache.width;
            // Skip items whose min-content was never queried in pass 1 (unless aspect-ratio may
            // transfer the newly resolved row height into inline size).
            if prev.is_none() && it.aspect_ratio.is_none() {
                continue;
            }
            tree.subgrid_scratch.items[idx].clear_intrinsic_caches(AbstractAxis::Inline);
            let _ = min_content_contribution(tree, idx, AbstractAxis::Inline, cols_range.clone(), rows_range.clone(), c.inner_node_size, TrackEstimateMode::BaseSize);
            if prev.is_some_and(|p| tree.subgrid_scratch.items[idx].min_content_cache.width != Some(p))
                || (prev.is_none() && it.aspect_ratio.is_some())
            {
                intr_col_changed = true;
            }
        }
        rerun_cols = intr_col_changed;
    } else {
        for item in &mut tree.subgrid_scratch.items[inline_base..inline_end] {
            item.clear_intrinsic_caches(AbstractAxis::Inline);
        }
    }

    let mut rerun_rows = c.outer_node_size.height.is_none() && has_pct_row;
    let mut intr_row_changed = false;
    if rerun_rows {
        for item in &mut tree.subgrid_scratch.items[block_base..block_end] {
            item.clear_intrinsic_caches(AbstractAxis::Block);
        }
    }
    if rerun_cols {
        track_sizing_algorithm(tree, AbstractAxis::Inline, c.inner_min_size.width, c.inner_max_size.width, c.justify_content, c.align_content, c.available_grid_space, c.inner_node_size, cols_range.clone(), rows_range.clone(), inline_base..inline_end, TrackEstimateMode::BaseSize, true);
        // Rebuild block items with post-rerun column widths (refreshing `known_other_axis_size`
        // and row-only subgrid independent columns before checking/running block rerun).
        tree.subgrid_scratch.items.truncate(block_base);
        block_end = build_block_items(
            tree,
            direct_base..direct_end,
            cols_range.clone(),
            rows_range.clone(),
            final_col_counts,
            final_row_counts,
            root_gap,
            c.inner_node_size,
            c.direction,
        );
        if !rerun_rows {
            intr_row_changed = true;
            rerun_rows = true;
        }
    }
    if rerun_rows {
        track_sizing_algorithm(tree, AbstractAxis::Block, c.inner_min_size.height, c.inner_max_size.height, c.align_content, c.justify_content, c.available_grid_space, c.inner_node_size, rows_range.clone(), cols_range.clone(), block_base..block_end, TrackEstimateMode::BaseSize, true);
    }
    if intr_col_changed && !has_pct_col {
        let sum: f32 = tree.subgrid_scratch.tracks[cols_range.clone()].iter().map(|t| t.base_size).sum();
        border_box.width = resolved_style_size.width.unwrap_or(sum + c.content_box_inset.horizontal_axis_sum()).maybe_clamp(c.min_size.width, c.max_size.width).max(c.padding_border_size.width);
        content_box.width = (border_box.width - c.content_box_inset.horizontal_axis_sum()).max(0.0);
    }
    if intr_row_changed && !has_pct_row {
        let sum: f32 = tree.subgrid_scratch.tracks[rows_range.clone()].iter().map(|t| t.base_size).sum();
        border_box.height = resolved_style_size.height.unwrap_or(sum + c.content_box_inset.vertical_axis_sum()).maybe_clamp(c.min_size.height, c.max_size.height).max(c.padding_border_size.height);
        content_box.height = (border_box.height - c.content_box_inset.vertical_axis_sum()).max(0.0);
    }

    // Track alignment.
    let sb_align = c.scrollbar_gutter.x.min((border_box.width - c.padding_border_size.width).max(0.0));
    align_tracks(
        content_box.width,
        Line {
            start: c.padding.left + if c.direction.is_rtl() { sb_align } else { 0.0 },
            end: c.padding.right + if c.direction.is_rtl() { 0.0 } else { sb_align },
        },
        Line { start: c.border.left, end: c.border.right },
        &mut tree.subgrid_scratch.tracks[cols_range.clone()],
        c.justify_content,
        c.direction.is_rtl(),
    );
    align_tracks(
        content_box.height,
        Line { start: c.padding.top, end: c.padding.bottom },
        Line { start: c.border.top, end: c.border.bottom },
        &mut tree.subgrid_scratch.tracks[rows_range.clone()],
        c.align_content,
        false,
    );

    let padding_box_inset = c.border
        + Rect {
            left: if c.direction.is_rtl() { c.scrollbar_gutter.x } else { 0.0 },
            right: if c.direction.is_rtl() { 0.0 } else { c.scrollbar_gutter.x },
            top: 0.0,
            bottom: c.scrollbar_gutter.y,
        };
    let overflow_container = OverflowContainer {
        parent_is_scroll_container: c.is_scroll_container,
        parent_size: Size {
            width: border_box.width - padding_box_inset.horizontal_axis_sum(),
            height: border_box.height - padding_box_inset.vertical_axis_sum(),
        },
        reversed: Point { x: c.direction.is_rtl(), y: false },
        padding: c.padding,
    };
    let container_align = BothAxes { horizontal: c.justify_items, vertical: c.align_items };
    let mut item_overflow_rect = Rect::ZERO;
    let mut oof_candidates = OofCandidates::new();
    let mut first_row_idx = u16::MAX;
    let mut first_baseline: Option<f32> = None;

    for (ord, di) in (direct_base..direct_end).enumerate() {
        let item = tree.subgrid_scratch.items[di];
        let area = grid_area_from_tracks(
            &tree.subgrid_scratch.tracks[cols_range.clone()],
            &tree.subgrid_scratch.tracks[rows_range.clone()],
            item.col_idx,
            item.row_idx,
            c.direction,
        );
        let cb = Size { width: Some(area.right - area.left), height: Some(area.bottom - area.top) };
        let (contrib, y_pos, h, base) = if let Some(sg_idx) = item.subgrid_idx {
            position_subgrid(
                tree,
                sg_idx as usize,
                ord as u32,
                area,
                cb,
                container_align,
                c.direction,
                c.direction,
                cols_range.clone(),
                final_col_counts,
                0.0,
                rows_range.clone(),
                final_row_counts,
                0.0,
                Size::ZERO,
                Size::ZERO,
                padding_box_inset,
                &overflow_container,
                &mut oof_candidates,
            )
        } else {
            align_and_position_item(
                tree,
                item.node.expect("direct item"),
                ord as u32,
                area,
                cb,
                container_align,
                item.baseline_shim,
                c.direction,
                padding_box_inset,
                &overflow_container,
                &mut oof_candidates,
            )
        };
        item_overflow_rect = item_overflow_rect.union(contrib);
        if item.row_idx.start < first_row_idx {
            first_row_idx = item.row_idx.start;
            first_baseline = Some(y_pos + base.unwrap_or(h));
        }
    }

    let root_col_frame = AxisTrackFrame::root_grid(cols_range, final_col_counts, c.direction.is_rtl());
    let root_row_frame = AxisTrackFrame::root_grid(rows_range, final_row_counts, false);
    collect_hidden_and_oof_children(
        tree,
        node,
        (direct_end - direct_base) as u32,
        border_box,
        c.padding,
        c.border,
        c.scrollbar_gutter,
        c.direction,
        c.justify_items,
        c.align_items,
        c.containing_block_claims,
        root_col_frame,
        root_row_frame,
        &mut oof_candidates,
    );
    tree.subgrid_scratch.restore(mark);

    let scrollable_overflow = finalize_grid_overflow(
        item_overflow_rect,
        border_box,
        c.padding,
        c.border,
        c.scrollbar_gutter,
        c.direction,
        c.is_scroll_container,
    );
    let baselines = if c.contain.suppresses_baseline() {
        Baselines::NONE
    } else {
        Baselines::from_first(first_baseline)
    };
    let mut output = LayoutOutput::from_sizes_and_baselines(border_box, scrollable_overflow, baselines);
    output.oof_candidates = oof_candidates;
    output.oof_positioning_area = Some(OofPositioningArea {
        size: border_box - padding_box_inset.sum_axes(),
        offset: Point { x: padding_box_inset.left, y: padding_box_inset.top },
    });
    output
}

#[allow(clippy::too_many_arguments)]
fn build_block_items(
    tree: &mut LayoutView<'_>,
    direct_range: core::ops::Range<usize>,
    cols_range: core::ops::Range<usize>,
    rows_range: core::ops::Range<usize>,
    final_col_counts: TrackCounts,
    final_row_counts: TrackCounts,
    root_gap: Size<f32>,
    inner_node_size: Size<Option<f32>>,
    direction: taffy::style::Direction,
) -> usize {
    let block_base = tree.subgrid_scratch.items.len();
    for di in direct_range {
        let item = tree.subgrid_scratch.items[di];
        if let Some(sg_idx) = item.subgrid_idx
            && tree.subgrid_scratch.subgrids[sg_idx as usize].subgrid_rows
        {
            expand_row_subgrid_for_block(
                tree,
                sg_idx as usize,
                cols_range.clone(),
                final_col_counts,
                final_row_counts,
                root_gap,
                inner_node_size,
                direction,
                cols_range.clone(),
                final_col_counts,
            );
            continue;
        }
        let mut copy = item;
        copy.grid_area_size_cache = None;
        tree.subgrid_scratch.items.push(copy);
    }
    let block_end = tree.subgrid_scratch.items.len();
    let scratch = &mut *tree.subgrid_scratch;
    let cols_slice = &scratch.tracks[cols_range];
    let rows_slice = &scratch.tracks[rows_range];
    resolve_item_track_indexes_and_flags(
        &mut scratch.items[block_base..block_end],
        final_col_counts,
        final_row_counts,
        cols_slice,
        rows_slice,
    );
    block_end
}
