//! Subgrid tree construction, MBP / gap-difference inset propagation, and recursive hoisting
//! of subgrid items into the owning grid's inline and block track sizing passes.

use core::ops::Range;

use nativeview_tables::tables::Display as NvDisplay;

use taffy::geometry::{AbsoluteAxis, AbstractAxis, Line, Rect, Size};
use taffy::style::{AvailableSpace, CoreStyle, Direction, GridContainerStyle};
use taffy::tree::LayoutPartialTree;
use taffy::util::ResolveOrZero;

use super::super::view::LayoutView;
use super::explicit::{
    AutoRepeatStrategy, compute_explicit_grid_size_in_axis, initialize_grid_tracks,
};
use super::measure::{TrackEstimateMode, compute_adopted_axis_size};
pub(super) use super::node_build::{build_subgrid_node, make_grid_item};
use super::node_build::{push_subgrid_floors, resolve_subgrid_box_width};
use super::position::place_subgrid_children;
use super::scope::{enter_subgrid_container_scope, leave_subgrid_container_scope};
use super::sizing::{resolve_single_axis_item_indexes_and_flags, track_sizing_algorithm};
use super::types::TrackCounts;

/// Recursively places a column-subgrid's children and hoists all participating items into
/// `scratch.items` for the column-owning grid's inline track sizing pass.
#[allow(clippy::too_many_arguments)]
pub(super) fn expand_col_subgrid_for_inline(
    tree: &mut LayoutView<'_>,
    sg_idx: usize,
    root_gap: Size<f32>,
    parent_inner_size: Size<Option<f32>>,
    col_owner_counts: TrackCounts,
    row_owner_counts: TrackCounts,
    col_owner_direction: Direction,
) {
    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    let calc = |v, b| tree.resolve_calc_value(v, b);
    let s = tree.style(sg.node);
    let align_items = s.align_items();
    let justify_items = s.justify_items();
    let sg_own_row_gap = s.gap().height.resolve_or_zero(parent_inner_size.height, calc);
    let (_, explicit_rows) = if sg.subgrid_rows {
        (0, sg.adopted_row_count)
    } else {
        compute_explicit_grid_size_in_axis(
            &s,
            None,
            AutoRepeatStrategy::MaxRepetitionsThatDoNotOverflow,
            calc,
            AbsoluteAxis::Vertical,
        )
    };
    drop(s);

    let children_range = if sg.children_placed {
        sg.children_range()
    } else {
        let (cr, _, indep_row_counts) = place_subgrid_children(
            tree,
            sg.node,
            sg.adopted_col_count,
            explicit_rows,
            Some(sg.adopted_col_count),
            sg.subgrid_rows.then_some(sg.adopted_row_count),
        );
        let slot = &mut tree.subgrid_scratch.subgrids[sg_idx];
        slot.children_start = cr.start as u32;
        slot.children_len = cr.len() as u32;
        slot.children_placed = true;
        slot.indep_col_counts = col_owner_counts;
        if !slot.subgrid_rows {
            slot.indep_row_counts = indep_row_counts;
        }
        cr
    };

    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    push_subgrid_floors(tree, &sg, AbstractAxis::Inline, parent_inner_size, col_owner_counts, row_owner_counts);

    for ci in children_range {
        let ch = tree.subgrid_scratch.sub_children[ci];
        let cs = tree.style(ch.node);
        let child_is_grid = cs.effective_display() == NvDisplay::Grid;
        let child_sg_c = child_is_grid && cs.is_subgrid_columns();
        // Pattern B orthogonal support: allow `subgrid_rows` inside a col-only subgrid (adopting
        // `sg`'s independent rows) as well as inside a 2D subgrid (adopting the outer grid's rows).
        let child_sg_r = child_is_grid && cs.is_subgrid_rows();
        drop(cs);

        let mapped_col = Line {
            start: sg.root_col_oz.start + ch.local_col.start,
            end: sg.root_col_oz.start + ch.local_col.end,
        };
        let (mapped_row, p_row_cnt, p_row_os, p_row_oe, p_row_eg, row_rg) = if sg.subgrid_rows {
            (
                Line { start: sg.root_row_oz.start + ch.local_row.start, end: sg.root_row_oz.start + ch.local_row.end },
                sg.adopted_row_count,
                sg.outer_start_inset.height,
                sg.outer_end_inset.height,
                sg.effective_gap.height,
                root_gap.height,
            )
        } else {
            (ch.local_row, 0, 0.0, 0.0, sg_own_row_gap, sg_own_row_gap)
        };

        if child_sg_c || child_sg_r {
            let nested_idx = if let Some(existing) = ch.subgrid_idx {
                existing as usize
            } else {
                let mut nested = build_subgrid_node(
                    tree,
                    ch.node,
                    child_sg_c,
                    child_sg_r,
                    mapped_col,
                    mapped_row,
                    ch.local_col,
                    ch.local_row,
                    sg.adopted_col_count,
                    p_row_cnt,
                    Size { width: sg.outer_start_inset.width, height: p_row_os },
                    Size { width: sg.outer_end_inset.width, height: p_row_oe },
                    Size { width: sg.effective_gap.width, height: p_row_eg },
                    Size { width: root_gap.width, height: row_rg },
                    parent_inner_size,
                    col_owner_direction,
                );
                nested.col_owner_tracks_start = sg.col_owner_tracks_start;
                nested.col_owner_tracks_len = sg.col_owner_tracks_len;
                let idx = tree.subgrid_scratch.subgrids.len();
                tree.subgrid_scratch.subgrids.push(nested);
                tree.subgrid_scratch.sub_children[ci].subgrid_idx = Some(idx as u32);
                idx
            };
            if child_sg_c {
                expand_col_subgrid_for_inline(
                    tree,
                    nested_idx,
                    Size { width: root_gap.width, height: row_rg },
                    parent_inner_size,
                    col_owner_counts,
                    row_owner_counts,
                    col_owner_direction,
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
            if sg.subgrid_rows { mapped_row } else { sg.root_row_oz },
            Rect { left: extra_left, right: extra_right, top: 0.0, bottom: 0.0 },
            None,
            tree.subgrid_scratch.sub_children[ci].subgrid_idx,
        );
        tree.subgrid_scratch.items.push(item);
    }
}

/// Refreshes a subgrid's vertical `own_mbp` / `outer_*_inset` once an inline percentage basis
/// (`basis_w`) is resolved, keeping percentage top/bottom margin+padding in sync across passes.
fn refresh_vertical_pct_insets(tree: &mut LayoutView<'_>, sg_idx: usize, basis_w: f32) {
    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    let calc = |v, b| tree.resolve_calc_value(v, b);
    let s = tree.style(sg.node);
    let m = s.margin().resolve_or_zero(Some(basis_w), calc);
    let b = s.border().resolve_or_zero(Some(basis_w), calc);
    let p = s.padding().resolve_or_zero(Some(basis_w), calc);
    drop(s);
    let new_top = m.top + b.top + p.top;
    let new_bot = m.bottom + b.bottom + p.bottom;
    let slot = &mut tree.subgrid_scratch.subgrids[sg_idx];
    let d_top = new_top - slot.own_mbp_start.height;
    let d_bot = new_bot - slot.own_mbp_end.height;
    if d_top.abs() > 0.001 || d_bot.abs() > 0.001 {
        slot.own_mbp_start.height = new_top;
        slot.own_mbp_end.height = new_bot;
        slot.outer_start_inset.height += d_top;
        slot.outer_end_inset.height += d_bot;
    }
}

/// Sizes a row-only subgrid's independent column tracks using its known inline width from its
/// column owner, placing its children (clamped to `adopted_row_count`) and hoisting block items.
#[allow(clippy::too_many_arguments)]
pub(super) fn expand_row_subgrid_for_block(
    tree: &mut LayoutView<'_>,
    sg_idx: usize,
    root_cols_range: Range<usize>,
    root_col_counts: TrackCounts,
    root_row_counts: TrackCounts,
    root_gap: Size<f32>,
    parent_inner_size: Size<Option<f32>>,
    col_owner_direction: Direction,
    owner_cols_range: Range<usize>,
    owner_col_counts: TrackCounts,
) {
    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    let sg_area_w = compute_adopted_axis_size(
        &tree.subgrid_scratch.tracks[owner_cols_range.clone()],
        sg.root_col_oz.start,
        sg.root_col_oz.end,
        owner_col_counts,
        0.0,
        0.0,
    );
    if sg_area_w > 0.0 {
        refresh_vertical_pct_insets(tree, sg_idx, sg_area_w);
    }

    let (sg_outer_w, sg_inner_w, sg_pb) = resolve_subgrid_box_width(tree, sg.node, sg_area_w);
    let s = tree.style(sg.node);
    let sg_ct = s.effective_container_type();
    let sg_dir = s.direction();
    let justify_content = s.grid_align_content(AbstractAxis::Inline);
    let align_content = s.grid_align_content(AbstractAxis::Block);
    let align_items = s.align_items();
    let justify_items = s.justify_items();
    let sg_own_col_gap = s.gap().width.resolve_or_zero(Some(sg_inner_w), |v, b| tree.resolve_calc_value(v, b));
    drop(s);

    let cq_guard = enter_subgrid_container_scope(
        tree,
        sg.node,
        sg_ct,
        Size { width: sg_outer_w, height: 0.0 },
        sg_pb,
        true,
        true,
    );

    let (child_col_tracks, child_col_counts, use_owner_cols_for_width, child_col_dir) = if !sg.subgrid_cols {
        let (col_auto_rep, explicit_cols) = {
            let s = tree.style(sg.node);
            compute_explicit_grid_size_in_axis(
                &s,
                Some(sg_inner_w),
                AutoRepeatStrategy::MaxRepetitionsThatDoNotOverflow,
                |v, b| tree.resolve_calc_value(v, b),
                AbsoluteAxis::Horizontal,
            )
        };

        let (children_range, indep_col_counts) = if sg.children_placed && sg.indep_col_counts.explicit == explicit_cols {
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

        // Build inline items for `sg`'s independent columns, supporting Pattern A orthogonal
        // nested column-subgrids adopting `sg`'s independent columns!
        let tmp_base = tree.subgrid_scratch.items.len();
        let sg_snap = tree.subgrid_scratch.subgrids[sg_idx];
        for ci in children_range {
            let ch = tree.subgrid_scratch.sub_children[ci];
            let cs = tree.style(ch.node);
            let child_is_grid = cs.effective_display() == NvDisplay::Grid;
            let child_sg_c = child_is_grid && cs.is_subgrid_columns();
            let child_sg_r = child_is_grid && cs.is_subgrid_rows();
            drop(cs);
            if child_sg_c {
                let mapped_row = Line {
                    start: sg_snap.root_row_oz.start + ch.local_row.start,
                    end: sg_snap.root_row_oz.start + ch.local_row.end,
                };
                let nested_idx = if let Some(existing) = ch.subgrid_idx {
                    let s = &mut tree.subgrid_scratch.subgrids[existing as usize];
                    s.col_owner_tracks_start = indep_cols.start as u32;
                    s.col_owner_tracks_len = indep_cols.len() as u32;
                    s.indep_col_counts = indep_col_counts;
                    existing as usize
                } else {
                    let mut nested = build_subgrid_node(
                        tree,
                        ch.node,
                        true,
                        child_sg_r,
                        ch.local_col,
                        mapped_row,
                        ch.local_col,
                        ch.local_row,
                        0,
                        sg_snap.adopted_row_count,
                        Size { width: 0.0, height: sg_snap.outer_start_inset.height },
                        Size { width: 0.0, height: sg_snap.outer_end_inset.height },
                        Size { width: sg_own_col_gap, height: sg_snap.effective_gap.height },
                        Size { width: sg_own_col_gap, height: root_gap.height },
                        Size { width: Some(sg_inner_w), height: parent_inner_size.height },
                        sg_dir,
                    );
                    nested.col_owner_tracks_start = indep_cols.start as u32;
                    nested.col_owner_tracks_len = indep_cols.len() as u32;
                    let idx = tree.subgrid_scratch.subgrids.len();
                    tree.subgrid_scratch.subgrids.push(nested);
                    tree.subgrid_scratch.sub_children[ci].subgrid_idx = Some(idx as u32);
                    idx
                };
                expand_col_subgrid_for_inline(
                    tree,
                    nested_idx,
                    Size { width: sg_own_col_gap, height: root_gap.height },
                    Size { width: Some(sg_inner_w), height: parent_inner_size.height },
                    indep_col_counts,
                    root_row_counts,
                    sg_dir,
                );
                continue;
            }
            let item = make_grid_item(tree, ch.node, align_items, justify_items, ch.local_col, ch.local_row, Rect::zero(), None, None);
            tree.subgrid_scratch.items.push(item);
        }
        let tmp_end = tree.subgrid_scratch.items.len();
        {
            let scratch = &mut *tree.subgrid_scratch;
            let cols = &scratch.tracks[indep_cols.clone()];
            resolve_single_axis_item_indexes_and_flags(&mut scratch.items[tmp_base..tmp_end], AbstractAxis::Inline, indep_col_counts, cols);
        }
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
            false,
        );
        tree.subgrid_scratch.items.truncate(tmp_base);

        let slot = &mut tree.subgrid_scratch.subgrids[sg_idx];
        slot.indep_col_start = indep_cols.start as u32;
        slot.indep_col_len = indep_cols.len() as u32;
        slot.indep_col_counts = indep_col_counts;
        slot.indep_col_inner_w = sg_inner_w;
        slot.indep_col_auto_rep = col_auto_rep;
        (indep_cols, indep_col_counts, false, sg_dir)
    } else {
        (owner_cols_range.clone(), owner_col_counts, true, col_owner_direction)
    };

    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    push_subgrid_floors(tree, &sg, AbstractAxis::Block, parent_inner_size, root_col_counts, root_row_counts);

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
                    child_col_dir,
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
                child_col_dir,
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
        let item_col_oz = if use_owner_cols_for_width && child_col_tracks == root_cols_range {
            mapped_col
        } else {
            sg.root_col_oz
        };
        let item = make_grid_item(
            tree,
            ch.node,
            align_items,
            justify_items,
            item_col_oz,
            mapped_row,
            Rect { left: extra_left, right: extra_right, top: extra_top, bottom: extra_bottom },
            Some(known_width),
            nested_idx.map(|i| i as u32),
        );
        tree.subgrid_scratch.items.push(item);
    }

    leave_subgrid_container_scope(tree, cq_guard);
}
