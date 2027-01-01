//! Final item & recursive subgrid positioning, independent-axis alignment, `@container`
//! registration, and clamped subgrid child placement.

use core::ops::Range;

use taffy::compute_oof_layout;
use taffy::geometry::{AbstractAxis, Line, Point, Rect, Size};
use taffy::style::{
    AlignItems, AlignItemsKeyword, AlignSelf, BoxGenerationMode, BoxSizing, CoreStyle, Direction,
    GridContainerStyle, GridItemStyle, Overflow,
};
use taffy::tree::{
    Layout, LayoutOutput, LayoutPartialTree, NodeId, OofCandidates, OofPositioningArea,
    TraversePartialTree,
};
use taffy::util::{MaybeMath, MaybeResolve, ResolveOrZero};

use super::super::flex1d::helpers::{
    OverflowContainer, child_first_baseline, compute_scrollable_overflow_contribution,
};
use super::super::view::LayoutView;
use super::col::{resize_row_subgrid_indep_cols, size_and_align_col_subgrid_rows};
use super::distribute::align_tracks;
pub(super) use super::item_pos::{
    align_and_position_item, collect_hidden_and_oof_children, finalize_grid_overflow,
};
use super::item_pos::{align_item_within_area, relative_offset};
use super::placement::{OccupancyGrid, estimate_track_counts, place_grid_items};
use super::scope::{
    enter_subgrid_container_scope, leave_subgrid_container_scope, resolve_frame_interval,
};
use super::types::{
    AxisTrackFrame, BothAxes, OzPlacement, SubChildPlacement, SubPlacement, SubTrack, TrackCounts,
};

#[inline]
pub(super) fn grid_area_from_tracks(
    cols: &[SubTrack],
    rows: &[SubTrack],
    col_idx: Line<u16>,
    row_idx: Line<u16>,
    direction: Direction,
) -> Rect<f32> {
    let cs = col_idx.start as usize;
    let ce = col_idx.end as usize;
    let rs = row_idx.start as usize;
    let re = row_idx.end as usize;
    let top = rows.get(rs + 1).unwrap_or(&rows[rs]).offset;
    let bottom = rows[re].offset;
    let (left, right) = if direction.is_rtl() {
        (cols[ce.saturating_sub(1)].offset, cols[cs].offset)
    } else {
        (cols.get(cs + 1).unwrap_or(&cols[cs]).offset, cols[ce].offset)
    };
    Rect {
        top,
        bottom: bottom.max(top),
        left,
        right: right.max(left),
    }
}

/// Positions a subgrid container and recursively lays out all its in-flow, nested-subgrid,
/// hidden, and out-of-flow children.
#[allow(clippy::too_many_arguments)]
pub(super) fn position_subgrid(
    tree: &mut LayoutView<'_>,
    sg_idx: usize,
    order: u32,
    grid_area: Rect<f32>,
    containing_block_size: Size<Option<f32>>,
    container_align: BothAxes<AlignItems>,
    parent_direction: Direction,
    col_owner_direction: Direction,
    col_owner_tracks: Range<usize>,
    col_owner_counts: TrackCounts,
    col_owner_origin_x: f32,
    row_owner_tracks: Range<usize>,
    row_owner_counts: TrackCounts,
    row_owner_origin_y: f32,
    parent_inset_delta_start: Size<f32>,
    parent_inset_delta_end: Size<f32>,
    parent_padding_box_inset: Rect<f32>,
    parent_overflow_container: &OverflowContainer,
    bubbled_candidates: &mut OofCandidates,
) -> (Rect<f32>, f32, f32, Option<f32>) {
    let sg = tree.subgrid_scratch.subgrids[sg_idx];
    let node = sg.node;
    let nv_id = tree.id_of(node);
    if let Some(br) = tree.boundary_records.as_deref_mut() {
        br.clear_slot(nv_id.index());
    }

    let grid_area_size = Size {
        width: (grid_area.right - grid_area.left).max(0.0),
        height: (grid_area.bottom - grid_area.top).max(0.0),
    };
    let calc = |v, b| tree.resolve_calc_value(v, b);
    let style = tree.style_with_ctx(node, containing_block_size, 0);
    let direction = style.direction();
    let container_type = style.effective_container_type();
    let contain = style.contain();
    let containing_block_claims = style.is_containing_block();
    let overflow = style.overflow();
    let is_scroll_container = overflow.x.is_scroll_container() || overflow.y.is_scroll_container();
    let scrollbar_width = style.scrollbar_width();
    let scrollbar_gutter = overflow.transpose().map(|ov| match ov {
        Overflow::Scroll => scrollbar_width,
        _ => 0.0,
    });
    let aspect_ratio = style.aspect_ratio();
    let position = style.position();
    let inset_h = style.inset().horizontal_components().map(|s| s.maybe_resolve(containing_block_size.width, calc));
    let inset_v = style.inset().vertical_components().map(|s| s.maybe_resolve(containing_block_size.height, calc));
    let padding = style.padding().map(|p| p.resolve_or_zero(containing_block_size.width, calc));
    let border = style.border().map(|p| p.resolve_or_zero(containing_block_size.width, calc));
    let pb = (padding + border).sum_axes();
    let bsa = if style.box_sizing() == BoxSizing::ContentBox { pb } else { Size::ZERO };
    let inherent = style.size().maybe_resolve(containing_block_size, calc).maybe_apply_aspect_ratio(aspect_ratio).maybe_add(bsa);
    let min_sz = style.min_size().maybe_resolve(containing_block_size, calc).maybe_apply_aspect_ratio(aspect_ratio).maybe_add(bsa).or(pb.map(Some)).maybe_max(pb);
    let max_sz = style.max_size().maybe_resolve(containing_block_size, calc).maybe_apply_aspect_ratio(aspect_ratio).maybe_add(bsa);
    let margin = style.margin().map(|m| m.maybe_resolve(containing_block_size.width, calc));
    let align_content = style.grid_align_content(AbstractAxis::Block);
    let justify_content = style.grid_align_content(AbstractAxis::Inline);
    let align_items = style.align_items();
    let justify_items = style.justify_items();
    let justify_self = style.justify_self().unwrap_or(container_align.horizontal).resolve_self_relative(direction, parent_direction, true);
    let align_self = style.align_self().unwrap_or(container_align.vertical).resolve_self_relative(direction, parent_direction, false);
    drop(style);

    let area_minus_margin = Size {
        width: grid_area_size.width.maybe_sub(margin.left).maybe_sub(margin.right).max(0.0),
        height: grid_area_size.height.maybe_sub(margin.top).maybe_sub(margin.bottom).max(0.0),
    };
    let width = inherent.width.unwrap_or(area_minus_margin.width).maybe_clamp(min_sz.width, max_sz.width).max(pb.width);
    let height = inherent.height.unwrap_or(area_minus_margin.height).maybe_clamp(min_sz.height, max_sz.height).max(pb.height);
    let align_h = match justify_self.keyword {
        AlignItemsKeyword::Normal => if inherent.width.is_some() { AlignSelf::START } else { AlignSelf::STRETCH },
        _ => justify_self,
    };
    let align_v = match align_self.keyword {
        AlignItemsKeyword::Normal => if inherent.height.is_some() { AlignSelf::START } else { AlignSelf::STRETCH },
        _ => align_self,
    };
    let (x_raw, x_margin) = align_item_within_area(Line { start: grid_area.left, end: grid_area.right }, align_h, width, margin.horizontal_components(), 0.0, parent_direction);
    let (y_raw, y_margin) = align_item_within_area(Line { start: grid_area.top, end: grid_area.bottom }, align_v, height, margin.vertical_components(), 0.0, Direction::Ltr);
    let sx = x_raw + relative_offset(position, inset_h, parent_direction);
    let sy = y_raw + relative_offset(position, inset_v, Direction::Ltr);

    let mut content_box_inset = padding + border;
    content_box_inset.bottom += scrollbar_gutter.y;
    match direction {
        Direction::Ltr => content_box_inset.right += scrollbar_gutter.x,
        Direction::Rtl => content_box_inset.left += scrollbar_gutter.x,
    }
    let content_w = (width - content_box_inset.horizontal_axis_sum()).max(0.0);
    let content_h = (height - content_box_inset.vertical_axis_sum()).max(0.0);

    // Keep actual outer edge insets synchronized with the subgrid's resolved padding/border/margin
    // box (fixing percentage MBP resolved against `containing_block_size` vs `parent_inner_size`).
    let child_col_owner_dir = if sg.subgrid_cols { col_owner_direction } else { direction };
    let (actual_own_x_start, actual_own_x_end) = if child_col_owner_dir.is_rtl() {
        (x_margin.end + border.right + padding.right, x_margin.start + border.left + padding.left)
    } else {
        (x_margin.start + border.left + padding.left, x_margin.end + border.right + padding.right)
    };
    let actual_own_y_start = y_margin.start + border.top + padding.top;
    let actual_own_y_end = y_margin.end + border.bottom + padding.bottom;
    let actual_outer_start = Size {
        width: if sg.subgrid_cols {
            sg.outer_start_inset.width + parent_inset_delta_start.width + (actual_own_x_start - sg.own_mbp_start.width)
        } else {
            0.0
        },
        height: if sg.subgrid_rows {
            sg.outer_start_inset.height + parent_inset_delta_start.height + (actual_own_y_start - sg.own_mbp_start.height)
        } else {
            0.0
        },
    };
    let actual_outer_end = Size {
        width: if sg.subgrid_cols {
            sg.outer_end_inset.width + parent_inset_delta_end.width + (actual_own_x_end - sg.own_mbp_end.width)
        } else {
            0.0
        },
        height: if sg.subgrid_rows {
            sg.outer_end_inset.height + parent_inset_delta_end.height + (actual_own_y_end - sg.own_mbp_end.height)
        } else {
            0.0
        },
    };
    let my_delta_start = Size {
        width: actual_outer_start.width - sg.outer_start_inset.width,
        height: actual_outer_start.height - sg.outer_start_inset.height,
    };
    let my_delta_end = Size {
        width: actual_outer_end.width - sg.outer_end_inset.width,
        height: actual_outer_end.height - sg.outer_end_inset.height,
    };

    let has_any_children = tree.child_count(node) > 0;
    let cq_guard = enter_subgrid_container_scope(
        tree,
        node,
        container_type,
        Size { width, height },
        pb,
        has_any_children,
        tree.dry_run,
    );

    let mark = tree.subgrid_scratch.mark();
    // Use pre-relative-offset `x_raw` / `y_raw` for owner origin so `position: relative` offsets
    // move the subgrid AND all of its children together!
    let (child_col_tracks, child_col_counts, child_col_origin_x) = if sg.subgrid_cols {
        (col_owner_tracks.clone(), col_owner_counts, col_owner_origin_x + x_raw)
    } else {
        let (cr, cc) = if sg.indep_col_len == 0 || (content_w - sg.indep_col_inner_w).abs() > 0.01 {
            resize_row_subgrid_indep_cols(
                tree,
                sg_idx,
                content_w,
                justify_content,
                align_content,
                align_items,
                justify_items,
                direction,
            )
        } else {
            (sg.indep_col_range(), sg.indep_col_counts)
        };
        let sb_align = scrollbar_gutter.x.min((width - pb.width).max(0.0));
        align_tracks(
            content_w,
            Line {
                start: padding.left + if direction.is_rtl() { sb_align } else { 0.0 },
                end: padding.right + if direction.is_rtl() { 0.0 } else { sb_align },
            },
            Line { start: border.left, end: border.right },
            &mut tree.subgrid_scratch.tracks[cr.clone()],
            justify_content,
            direction.is_rtl(),
        );
        (cr, cc, 0.0)
    };
    let (child_row_tracks, child_row_counts, child_row_origin_y) = if sg.subgrid_rows {
        (row_owner_tracks.clone(), row_owner_counts, row_owner_origin_y + y_raw)
    } else {
        let (rr, r_counts) = size_and_align_col_subgrid_rows(
            tree,
            sg_idx,
            &child_col_tracks,
            child_col_counts,
            width,
            content_h,
            padding,
            border,
            align_content,
            justify_content,
            align_items,
            justify_items,
        );
        (rr, r_counts, 0.0)
    };

    let col_frame = AxisTrackFrame {
        tracks_start: child_col_tracks.start as u32,
        tracks_len: child_col_tracks.len() as u32,
        counts: child_col_counts,
        is_subgridded: sg.subgrid_cols,
        root_oz_start: sg.root_col_oz.start,
        adopted_count: sg.adopted_col_count,
        owner_origin: child_col_origin_x,
        outer_start_inset: actual_outer_start.width,
        outer_end_inset: actual_outer_end.width,
        half_gap_diff: sg.half_gap_diff.width,
        reversed: child_col_owner_dir.is_rtl(),
    };
    let row_frame = AxisTrackFrame {
        tracks_start: child_row_tracks.start as u32,
        tracks_len: child_row_tracks.len() as u32,
        counts: child_row_counts,
        is_subgridded: sg.subgrid_rows,
        root_oz_start: sg.root_row_oz.start,
        adopted_count: sg.adopted_row_count,
        owner_origin: child_row_origin_y,
        outer_start_inset: actual_outer_start.height,
        outer_end_inset: actual_outer_end.height,
        half_gap_diff: sg.half_gap_diff.height,
        reversed: false,
    };

    let padding_box_inset = border
        + Rect {
            left: if direction.is_rtl() { scrollbar_gutter.x } else { 0.0 },
            right: if direction.is_rtl() { 0.0 } else { scrollbar_gutter.x },
            top: 0.0,
            bottom: scrollbar_gutter.y,
        };
    let overflow_container = OverflowContainer {
        parent_is_scroll_container: is_scroll_container,
        parent_size: Size {
            width: width - padding_box_inset.horizontal_axis_sum(),
            height: height - padding_box_inset.vertical_axis_sum(),
        },
        reversed: Point { x: direction.is_rtl(), y: false },
        padding,
    };

    let mut item_overflow_rect = Rect::ZERO;
    let mut oof_candidates = OofCandidates::new();
    let child_align = BothAxes { horizontal: justify_items, vertical: align_items };
    let children_range = tree.subgrid_scratch.subgrids[sg_idx].children_range();
    let mut first_baseline: Option<f32> = None;
    let mut first_row_start = i16::MAX;

    for (idx_in_sg, ci) in children_range.clone().enumerate() {
        let ch = tree.subgrid_scratch.sub_children[ci];
        let h_line = resolve_frame_interval(&tree.subgrid_scratch.tracks, &col_frame, ch.local_col);
        let v_line = resolve_frame_interval(&tree.subgrid_scratch.tracks, &row_frame, ch.local_row);
        let child_area = Rect {
            left: h_line.start,
            right: h_line.end.max(h_line.start),
            top: v_line.start,
            bottom: v_line.end.max(v_line.start),
        };
        let child_cb = Size {
            width: Some(child_area.right - child_area.left),
            height: Some(child_area.bottom - child_area.top),
        };
        let (contrib, cy, ch_h, cbase) = if let Some(nested_sg) = ch.subgrid_idx {
            let next_delta_start = Size {
                width: if sg.subgrid_cols && ch.local_col.start == 0 { my_delta_start.width } else { 0.0 },
                height: if sg.subgrid_rows && ch.local_row.start == 0 { my_delta_start.height } else { 0.0 },
            };
            let next_delta_end = Size {
                width: if sg.subgrid_cols && ch.local_col.end == sg.adopted_col_count as i16 { my_delta_end.width } else { 0.0 },
                height: if sg.subgrid_rows && ch.local_row.end == sg.adopted_row_count as i16 { my_delta_end.height } else { 0.0 },
            };
            position_subgrid(
                tree,
                nested_sg as usize,
                idx_in_sg as u32,
                child_area,
                child_cb,
                child_align,
                direction,
                child_col_owner_dir,
                child_col_tracks.clone(),
                child_col_counts,
                child_col_origin_x,
                child_row_tracks.clone(),
                child_row_counts,
                child_row_origin_y,
                next_delta_start,
                next_delta_end,
                padding_box_inset,
                &overflow_container,
                &mut oof_candidates,
            )
        } else {
            align_and_position_item(
                tree,
                ch.node,
                idx_in_sg as u32,
                child_area,
                child_cb,
                child_align,
                0.0,
                direction,
                padding_box_inset,
                &overflow_container,
                &mut oof_candidates,
            )
        };
        item_overflow_rect = item_overflow_rect.union(contrib);
        if ch.local_row.start < first_row_start {
            first_row_start = ch.local_row.start;
            first_baseline = Some(cy + cbase.unwrap_or(ch_h));
        }
    }

    collect_hidden_and_oof_children(
        tree,
        node,
        children_range.len() as u32,
        Size { width, height },
        padding,
        border,
        scrollbar_gutter,
        direction,
        justify_items,
        align_items,
        containing_block_claims,
        col_frame,
        row_frame,
        &mut oof_candidates,
    );
    tree.subgrid_scratch.restore(mark);

    let scrollable_overflow = finalize_grid_overflow(
        item_overflow_rect,
        Size { width, height },
        padding,
        border,
        scrollbar_gutter,
        direction,
        is_scroll_container,
    );
    let mut sub_out = LayoutOutput::from_sizes(Size { width, height }, scrollable_overflow);
    sub_out.oof_candidates = oof_candidates;
    sub_out.oof_positioning_area = Some(OofPositioningArea {
        size: Size { width, height } - padding_box_inset.sum_axes(),
        offset: Point { x: padding_box_inset.left, y: padding_box_inset.top },
    });
    if !tree.dry_run {
        let oof_basis = Size {
            width: Some((width - border.left - border.right).max(0.0)),
            height: Some((height - border.top - border.bottom).max(0.0)),
        };
        let prev = (tree.parent_cross_indefinite, tree.flex_item_ctx);
        (tree.parent_cross_indefinite, tree.flex_item_ctx) =
            (Size { width: false, height: false }, (oof_basis, 0));
        compute_oof_layout(tree, node, &mut sub_out);
        (tree.parent_cross_indefinite, tree.flex_item_ctx) = prev;
    }
    leave_subgrid_container_scope(tree, cq_guard);

    let mut remaining = sub_out.oof_candidates.take();
    if !remaining.is_empty() {
        remaining.translate(Point { x: sx, y: sy });
        bubbled_candidates.append(&mut remaining);
    }

    let resolved_margin = Rect { left: x_margin.start, right: x_margin.end, top: y_margin.start, bottom: y_margin.end };
    tree.set_unrounded_layout(
        node,
        &Layout {
            order,
            location: Point { x: sx, y: sy },
            size: Size { width, height },
            scrollable_overflow_rect: sub_out.scrollable_overflow_rect,
            scrollbar_size: Size {
                width: if overflow.y == Overflow::Scroll { scrollbar_width } else { 0.0 },
                height: if overflow.x == Overflow::Scroll { scrollbar_width } else { 0.0 },
            },
            padding,
            border,
            margin: resolved_margin,
        },
    );
    let contrib = compute_scrollable_overflow_contribution(
        Point { x: sx - parent_padding_box_inset.left, y: sy - parent_padding_box_inset.top },
        Size { width, height },
        sub_out.scrollable_overflow_rect.rect(),
        border,
        overflow,
        contain,
        parent_overflow_container,
        resolved_margin,
    );
    let baseline = if contain.suppresses_baseline() { None } else { child_first_baseline(first_baseline, height, overflow.y) };
    (contrib, y_raw, height, baseline)
}

/// Places a subgrid's direct in-flow children with clamping on any subgridded axis.
pub(super) fn place_subgrid_children(
    tree: &mut LayoutView<'_>,
    sg_node: NodeId,
    explicit_cols: u16,
    explicit_rows: u16,
    clamp_cols: Option<u16>,
    clamp_rows: Option<u16>,
) -> (Range<usize>, TrackCounts, TrackCounts) {
    let flow = tree.style(sg_node).grid_auto_flow();
    let child_count = tree.child_count(sg_node);
    let c_base = tree.subgrid_scratch.sub_children.len();
    for order in 0..child_count {
        let child = tree.get_child_id(sg_node, order);
        let cs = tree.style(child);
        if cs.box_generation_mode() == BoxGenerationMode::None || cs.position().is_out_of_flow() {
            continue;
        }
        drop(cs);
        tree.subgrid_scratch.sub_children.push(SubChildPlacement {
            node: child,
            local_col: Line { start: 0, end: 1 },
            local_row: Line { start: 0, end: 1 },
            subgrid_idx: None,
        });
    }
    let c_end = tree.subgrid_scratch.sub_children.len();
    let (fc, fr) = run_subgrid_placement(tree, c_base..c_end, flow, explicit_cols, explicit_rows, clamp_cols, clamp_rows);
    (c_base..c_end, fc, fr)
}

/// Re-runs placement in-place over an existing `children_range` (preserving `subgrid_idx` links)
/// when definite `content_w`/`content_h` changes `repeat(auto-fill | auto-fit)` explicit count.
pub(super) fn re_place_subgrid_children_in_place(
    tree: &mut LayoutView<'_>,
    sg_node: NodeId,
    children_range: Range<usize>,
    explicit_cols: u16,
    explicit_rows: u16,
    clamp_cols: Option<u16>,
    clamp_rows: Option<u16>,
) -> (TrackCounts, TrackCounts) {
    let flow = tree.style(sg_node).grid_auto_flow();
    run_subgrid_placement(tree, children_range, flow, explicit_cols, explicit_rows, clamp_cols, clamp_rows)
}

fn run_subgrid_placement(
    tree: &mut LayoutView<'_>,
    children_range: Range<usize>,
    flow: taffy::style::GridAutoFlow,
    explicit_cols: u16,
    explicit_rows: u16,
    clamp_cols: Option<u16>,
    clamp_rows: Option<u16>,
) -> (TrackCounts, TrackCounts) {
    let p_base = tree.subgrid_scratch.placements.len();
    for ci in children_range.clone() {
        let child = tree.subgrid_scratch.sub_children[ci].node;
        let cs = tree.style(child);
        let col = OzPlacement::from_line(&cs.grid_column(), clamp_cols.unwrap_or(explicit_cols));
        let row = OzPlacement::from_line(&cs.grid_row(), clamp_rows.unwrap_or(explicit_rows));
        drop(cs);
        tree.subgrid_scratch.placements.push(SubPlacement { col, row });
    }
    let p_end = tree.subgrid_scratch.placements.len();
    let (est_cols, est_rows) = estimate_track_counts(
        explicit_cols,
        explicit_rows,
        &tree.subgrid_scratch.placements[p_base..p_end],
        clamp_cols,
        clamp_rows,
    );
    let scratch = &mut *tree.subgrid_scratch;
    let mut occ = OccupancyGrid::new(&mut scratch.occupancy, &mut scratch.occupancy_scratch, est_cols, est_rows);
    let placements = &scratch.placements[p_base..p_end];
    let sub_children = &mut scratch.sub_children[children_range];
    place_grid_items(&mut occ, placements, flow, clamp_cols, clamp_rows, |idx, col, row| {
        sub_children[idx].local_col = col;
        sub_children[idx].local_row = row;
    });
    let final_cols = occ.col_counts;
    let final_rows = occ.row_counts;
    scratch.placements.truncate(p_base);
    (final_cols, final_rows)
}
