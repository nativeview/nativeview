//! Final item & recursive subgrid positioning, independent-axis alignment, and shared hidden/OOF
//! child collection.

use core::ops::Range;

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
use taffy::compute_oof_layout;

use super::super::flex1d::helpers::{
    OverflowContainer, child_first_baseline, compute_scrollable_overflow_contribution,
};
use super::super::view::LayoutView;
use super::col_subgrid::size_and_align_col_subgrid_rows;
use super::distribute::align_tracks;
pub(super) use super::item_pos::{
    align_and_position_item, collect_hidden_and_oof_children, finalize_grid_overflow,
};
use super::item_pos::{align_item_within_area, relative_offset};
use super::placement::{OccupancyGrid, estimate_track_counts, place_grid_items};
use super::types::{
    BothAxes, OzPlacement, SubChildPlacement, SubPlacement, SubTrack, TrackCounts,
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

#[inline]
fn apply_axis_insets(line: Line<f32>, extra_start: f32, extra_end: f32, reversed: bool) -> Line<f32> {
    if reversed {
        let end = line.end - extra_start;
        let start = (line.start + extra_end).min(end);
        Line { start, end }
    } else {
        let start = line.start + extra_start;
        let end = (line.end - extra_end).max(start);
        Line { start, end }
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
    col_owner_tracks: Range<usize>,
    col_owner_counts: TrackCounts,
    col_owner_origin_x: f32,
    row_owner_tracks: Range<usize>,
    row_owner_counts: TrackCounts,
    row_owner_origin_y: f32,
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
    let style = tree.style(node);
    let direction = style.direction();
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
    let min_sz = style.min_size().maybe_resolve(containing_block_size, calc).maybe_add(bsa).or(pb.map(Some)).maybe_max(pb).maybe_apply_aspect_ratio(aspect_ratio);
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

    let mark = tree.subgrid_scratch.mark();
    let (child_col_tracks, child_col_counts, child_col_origin_x) = if sg.subgrid_cols {
        (col_owner_tracks.clone(), col_owner_counts, col_owner_origin_x + sx)
    } else {
        let cr = sg.indep_col_range();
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
        (cr, sg.indep_col_counts, 0.0)
    };
    let (child_row_tracks, child_row_counts, child_row_origin_y) = if sg.subgrid_rows {
        (row_owner_tracks.clone(), row_owner_counts, row_owner_origin_y + sy)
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
    let children_range = sg.children_range();
    let mut first_baseline: Option<f32> = None;
    let mut first_row_start = i16::MAX;

    for (idx_in_sg, ci) in children_range.clone().enumerate() {
        let ch = tree.subgrid_scratch.sub_children[ci];
        let h_line = resolve_child_axis_interval(
            &tree.subgrid_scratch.tracks[child_col_tracks.clone()],
            child_col_counts,
            sg.subgrid_cols,
            sg.root_col_oz.start,
            sg.adopted_col_count,
            ch.local_col,
            child_col_origin_x,
            sg.outer_start_inset.width,
            sg.outer_end_inset.width,
            sg.half_gap_diff.width,
            direction.is_rtl(),
        );
        let v_line = resolve_child_axis_interval(
            &tree.subgrid_scratch.tracks[child_row_tracks.clone()],
            child_row_counts,
            sg.subgrid_rows,
            sg.root_row_oz.start,
            sg.adopted_row_count,
            ch.local_row,
            child_row_origin_y,
            sg.outer_start_inset.height,
            sg.outer_end_inset.height,
            sg.half_gap_diff.height,
            false,
        );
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
            position_subgrid(
                tree,
                nested_sg as usize,
                idx_in_sg as u32,
                child_area,
                child_cb,
                child_align,
                direction,
                child_col_tracks.clone(),
                child_col_counts,
                child_col_origin_x,
                child_row_tracks.clone(),
                child_row_counts,
                child_row_origin_y,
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
        compute_oof_layout(tree, node, &mut sub_out);
    }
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

#[allow(clippy::too_many_arguments)]
fn resolve_child_axis_interval(
    tracks: &[SubTrack],
    counts: TrackCounts,
    is_subgridded: bool,
    root_oz_start: i16,
    adopted_count: u16,
    local_span: Line<i16>,
    owner_origin: f32,
    outer_start_inset: f32,
    outer_end_inset: f32,
    half_gap_diff: f32,
    reversed: bool,
) -> Line<f32> {
    let last = tracks.len().saturating_sub(1);
    let (s, e) = if is_subgridded {
        (
            counts.oz_to_track_vec_index(root_oz_start + local_span.start),
            counts.oz_to_track_vec_index(root_oz_start + local_span.end),
        )
    } else {
        (
            counts.oz_to_track_vec_index(local_span.start),
            counts.oz_to_track_vec_index(local_span.end),
        )
    };
    let origin = if is_subgridded { owner_origin } else { 0.0 };
    let (raw_start, raw_end) = if reversed {
        (
            tracks[e.saturating_sub(1).min(last)].offset - origin,
            tracks[s.min(last)].offset - origin,
        )
    } else {
        (
            tracks.get(s + 1).unwrap_or(&tracks[s.min(last)]).offset - origin,
            tracks[e.min(last)].offset - origin,
        )
    };
    if !is_subgridded {
        return Line { start: raw_start, end: raw_end };
    }
    let ex_s = if local_span.start == 0 { outer_start_inset } else { half_gap_diff };
    let ex_e = if local_span.end == adopted_count as i16 { outer_end_inset } else { half_gap_diff };
    apply_axis_insets(Line { start: raw_start, end: raw_end }, ex_s, ex_e, reversed)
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
    let style = tree.style(sg_node);
    let flow = style.grid_auto_flow();
    drop(style);

    let child_count = tree.child_count(sg_node);
    let p_base = tree.subgrid_scratch.placements.len();
    let c_base = tree.subgrid_scratch.sub_children.len();
    for order in 0..child_count {
        let child = tree.get_child_id(sg_node, order);
        let cs = tree.style(child);
        if cs.box_generation_mode() == BoxGenerationMode::None || cs.position().is_out_of_flow() {
            continue;
        }
        let col = OzPlacement::from_line(&cs.grid_column(), clamp_cols.unwrap_or(explicit_cols));
        let row = OzPlacement::from_line(&cs.grid_row(), clamp_rows.unwrap_or(explicit_rows));
        drop(cs);
        tree.subgrid_scratch.placements.push(SubPlacement { col, row });
        tree.subgrid_scratch.sub_children.push(SubChildPlacement {
            node: child,
            local_col: Line { start: 0, end: 1 },
            local_row: Line { start: 0, end: 1 },
            subgrid_idx: None,
        });
    }
    let p_end = tree.subgrid_scratch.placements.len();
    let c_end = tree.subgrid_scratch.sub_children.len();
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
    let sub_children = &mut scratch.sub_children[c_base..c_end];
    place_grid_items(&mut occ, placements, flow, clamp_cols, clamp_rows, |idx, col, row| {
        sub_children[idx].local_col = col;
        sub_children[idx].local_row = row;
    });
    let final_cols = occ.col_counts;
    let final_rows = occ.row_counts;
    scratch.placements.truncate(p_base);
    (c_base..c_end, final_cols, final_rows)
}
