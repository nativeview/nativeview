//! Zero-alloc CSS Grid Level 1 §11 + Level 2 §2.3/§2.4 track sizing and track alignment.

use core::ops::Range;

use taffy::geometry::{AbstractAxis, Line, Size};
use taffy::style::{AlignContent, AlignContentKeyword, AvailableSpace, CompactLength};
use taffy::tree::LayoutPartialTree;
use taffy::util::MaybeMath;

use super::super::view::LayoutView;
use super::distribute::{expand_flexible_tracks, maximise_tracks, stretch_auto_tracks};
use super::measure::{
    TrackEstimateMode, estimate_track, max_content_contribution, min_content_contribution,
    minimum_contribution,
};
use super::spanning::resolve_spanning_batch;
use super::types::{AxisExt, SubGridItem, SubTrack, TrackCounts};

#[inline]
pub(super) fn resolve_axis_track_line(
    counts: TrackCounts,
    oz: Line<i16>,
    tracks_len: usize,
) -> Line<u16> {
    let max_start = tracks_len.saturating_sub(2) as u16;
    let max_end = tracks_len.saturating_sub(1) as u16;
    let s = (counts.oz_to_track_vec_index(oz.start) as u16).min(max_start);
    let e = (counts.oz_to_track_vec_index(oz.end) as u16)
        .max(s.saturating_add(1))
        .min(max_end);
    Line { start: s, end: e }
}

/// Maps each item's OriginZero lines to `SubTrack` slice indices and computes flexible/intrinsic
/// flags along a single axis (shared by independent-axis subgrid sizing passes).
pub(super) fn resolve_single_axis_item_indexes_and_flags(
    items: &mut [SubGridItem],
    axis: AbstractAxis,
    counts: TrackCounts,
    tracks: &[SubTrack],
) {
    let len = tracks.len();
    for item in items {
        let oz = match axis {
            AbstractAxis::Inline => item.col_oz,
            AbstractAxis::Block => item.row_oz,
        };
        let line = resolve_axis_track_line(counts, oz, len);
        match axis {
            AbstractAxis::Inline => item.col_idx = line,
            AbstractAxis::Block => item.row_idx = line,
        }
        let r = item.track_range_excluding_lines(axis);
        let flex = tracks[r.clone()].iter().any(SubTrack::is_flexible);
        let intr = tracks[r].iter().any(SubTrack::has_intrinsic_sizing_function);
        match axis {
            AbstractAxis::Inline => {
                item.crosses_flexible_col = flex;
                item.crosses_intrinsic_col = intr;
            }
            AbstractAxis::Block => {
                item.crosses_flexible_row = flex;
                item.crosses_intrinsic_row = intr;
            }
        }
    }
}

/// Maps each item's OriginZero lines to `SubTrack` slice indices and computes flexible/intrinsic flags.
pub(super) fn resolve_item_track_indexes_and_flags(
    items: &mut [SubGridItem],
    col_counts: TrackCounts,
    row_counts: TrackCounts,
    cols: &[SubTrack],
    rows: &[SubTrack],
) {
    resolve_single_axis_item_indexes_and_flags(items, AbstractAxis::Inline, col_counts, cols);
    resolve_single_axis_item_indexes_and_flags(items, AbstractAxis::Block, row_counts, rows);
}

/// Runs the CSS Grid track sizing algorithm along `axis` over `axis_tracks_range`.
#[allow(clippy::too_many_arguments)]
pub(super) fn track_sizing_algorithm(
    tree: &mut LayoutView<'_>,
    axis: AbstractAxis,
    axis_min_size: Option<f32>,
    axis_max_size: Option<f32>,
    axis_alignment: AlignContent,
    other_axis_alignment: AlignContent,
    available_grid_space: Size<AvailableSpace>,
    inner_node_size: Size<Option<f32>>,
    axis_tracks_range: Range<usize>,
    other_tracks_range: Range<usize>,
    items_range: Range<usize>,
    est_mode: TrackEstimateMode,
    mutate_other_gutters: bool,
) {
    let pct_basis = inner_node_size.axis_get(axis).or(axis_min_size);
    let axis_inner = inner_node_size.axis_get(axis);
    let mut all_fixed_done = true;

    // 11.4 Initialise track sizes.
    for i in axis_tracks_range.clone() {
        let (min_fn, max_fn) = {
            let t = &tree.subgrid_scratch.tracks[i];
            (t.min_fn(), t.max_fn())
        };
        let min_def = min_fn.definite_value(pct_basis, |v, b| tree.resolve_calc_value(v, b));
        let max_def = max_fn.definite_value(pct_basis, |v, b| tree.resolve_calc_value(v, b));
        let base = min_def.unwrap_or(0.0);
        let gl = max_def.unwrap_or(f32::INFINITY).max(base);
        let fc = max_fn
            .fit_content_limit(axis_inner, |v, b| tree.resolve_calc_value(v, b))
            .unwrap_or(f32::INFINITY);
        let t = &mut tree.subgrid_scratch.tracks[i];
        t.base_size = base;
        t.growth_limit = gl;
        t.fit_content_limit = fc;
        if !(base == gl && min_def.is_some()) {
            all_fixed_done = false;
        }
    }
    if all_fixed_done {
        return;
    }

    // Gutter alignment adjustment on opposite axis (skipped when borrowing parent tracks).
    if mutate_other_gutters && other_tracks_range.len() > 3 {
        let adj = compute_alignment_gutter_adjustment(
            tree,
            other_axis_alignment,
            inner_node_size.axis_get(axis.other()),
            other_tracks_range.clone(),
            est_mode,
        );
        let start = other_tracks_range.start;
        let len = other_tracks_range.len();
        for t in tree.subgrid_scratch.tracks[start + 2..start + len]
            .iter_mut()
            .step_by(2)
        {
            t.content_alignment_adjustment = adj;
        }
    }

    // 11.5 Resolve intrinsic track sizes.
    resolve_intrinsic_track_sizes(
        tree,
        axis,
        axis_tracks_range.clone(),
        other_tracks_range.clone(),
        items_range.clone(),
        available_grid_space.axis_get(axis),
        inner_node_size,
        est_mode,
    );

    // 11.6 Maximise tracks.
    maximise_tracks(
        &mut tree.subgrid_scratch.tracks[axis_tracks_range.clone()],
        available_grid_space.axis_get(axis),
    );

    // 11.7 Expand flexible tracks.
    let exp_avail = if let Some(v) = inner_node_size.axis_get(axis) {
        AvailableSpace::Definite(v)
    } else {
        match available_grid_space.axis_get(axis) {
            AvailableSpace::MinContent if axis == AbstractAxis::Inline => AvailableSpace::MinContent,
            _ => AvailableSpace::MaxContent,
        }
    };
    expand_flexible_tracks(
        tree,
        axis,
        axis_tracks_range.clone(),
        other_tracks_range,
        items_range,
        axis_min_size,
        axis_max_size,
        exp_avail,
        inner_node_size,
        est_mode,
    );

    // 11.8 Stretch auto tracks.
    if axis_alignment == AlignContent::STRETCH {
        stretch_auto_tracks(
            &mut tree.subgrid_scratch.tracks[axis_tracks_range],
            axis_min_size,
            exp_avail,
        );
    }
}

fn compute_alignment_gutter_adjustment(
    tree: &LayoutView<'_>,
    alignment: AlignContent,
    axis_inner: Option<f32>,
    tracks_range: Range<usize>,
    est_mode: TrackEstimateMode,
) -> f32 {
    if tracks_range.len() <= 1 {
        return 0.0;
    }
    let outer_w: usize = match alignment.keyword() {
        AlignContentKeyword::Start
        | AlignContentKeyword::FlexStart
        | AlignContentKeyword::End
        | AlignContentKeyword::FlexEnd
        | AlignContentKeyword::Center
        | AlignContentKeyword::SpaceAround
        | AlignContentKeyword::SpaceEvenly => 1,
        AlignContentKeyword::Normal
        | AlignContentKeyword::Stretch
        | AlignContentKeyword::SpaceBetween => 0,
    };
    let inner_w: usize = match alignment.keyword() {
        AlignContentKeyword::SpaceBetween | AlignContentKeyword::SpaceEvenly => 1,
        AlignContentKeyword::SpaceAround => 2,
        _ => 0,
    };
    if inner_w == 0 {
        return 0.0;
    }
    let Some(inner_sz) = axis_inner else {
        return 0.0;
    };
    let tracks = &tree.subgrid_scratch.tracks[tracks_range.clone()];
    let free = tracks
        .iter()
        .map(|t| estimate_track(tree, t, Some(inner_sz), est_mode))
        .sum::<Option<f32>>()
        .map(|sum| (inner_sz - sum).max(0.0))
        .unwrap_or(0.0);
    let denom = (((tracks_range.len() - 3) / 2) * inner_w) + (2 * outer_w);
    if denom == 0 {
        0.0
    } else {
        (free / denom as f32) * inner_w as f32
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_intrinsic_track_sizes(
    tree: &mut LayoutView<'_>,
    axis: AbstractAxis,
    axis_tracks_range: Range<usize>,
    other_tracks_range: Range<usize>,
    items_range: Range<usize>,
    axis_avail: AvailableSpace,
    inner_node_size: Size<Option<f32>>,
    est_mode: TrackEstimateMode,
) {
    let sort_base = tree.subgrid_scratch.sort_indices.len();
    let mut non_flex_count = 0usize;
    let mut needs_sort = false;
    for idx in items_range.clone() {
        if !tree.subgrid_scratch.items[idx].crosses_flexible(axis) {
            if tree.subgrid_scratch.items[idx].span(axis) > 1 {
                needs_sort = true;
            }
            tree.subgrid_scratch.sort_indices.push(idx);
            non_flex_count += 1;
        }
    }
    for idx in items_range {
        if tree.subgrid_scratch.items[idx].crosses_flexible(axis) {
            tree.subgrid_scratch.sort_indices.push(idx);
        }
    }
    let sort_end = tree.subgrid_scratch.sort_indices.len();
    if needs_sort {
        let items = &tree.subgrid_scratch.items;
        tree.subgrid_scratch.sort_indices[sort_base..sort_base + non_flex_count]
            .sort_unstable_by_key(|&idx| items[idx].span(axis));
    }

    let axis_inner = inner_node_size.axis_get(axis);
    let mut cursor = sort_base;
    while cursor < sort_end {
        let first_idx = tree.subgrid_scratch.sort_indices[cursor];
        let is_flex = tree.subgrid_scratch.items[first_idx].crosses_flexible(axis);
        let batch_span = tree.subgrid_scratch.items[first_idx].span(axis);
        let next_cursor = if is_flex {
            sort_end
        } else {
            let mut k = cursor + 1;
            while k < sort_base + non_flex_count {
                let idx = tree.subgrid_scratch.sort_indices[k];
                if tree.subgrid_scratch.items[idx].span(axis) > batch_span {
                    break;
                }
                k += 1;
            }
            k
        };

        if !is_flex && batch_span == 1 {
            for pos in cursor..next_cursor {
                let idx = tree.subgrid_scratch.sort_indices[pos];
                let tr_local = tree.subgrid_scratch.items[idx].placement_idx(axis).start as usize + 1;
                let tr_abs = axis_tracks_range.start + tr_local;
                let (min_fn, max_fn, base_sz, fc_limit, has_intr) = {
                    let t = &tree.subgrid_scratch.tracks[tr_abs];
                    (
                        t.min_fn(),
                        t.max_fn(),
                        t.base_size,
                        t.fit_content_limit,
                        t.has_intrinsic_sizing_function(),
                    )
                };
                let new_base = match min_fn.into_raw().tag() {
                    CompactLength::MIN_CONTENT_TAG => base_sz.max(min_content_contribution(
                        tree,
                        idx,
                        axis,
                        axis_tracks_range.clone(),
                        other_tracks_range.clone(),
                        inner_node_size,
                        est_mode,
                    )),
                    CompactLength::MAX_CONTENT_TAG => base_sz.max(max_content_contribution(
                        tree,
                        idx,
                        axis,
                        axis_tracks_range.clone(),
                        other_tracks_range.clone(),
                        inner_node_size,
                        est_mode,
                    )),
                    _ if min_fn.behaves_as_auto(axis_inner) => {
                        let is_scroll = tree.subgrid_scratch.items[idx]
                            .overflow
                            .axis_get(axis)
                            .is_scroll_container();
                        let space = match axis_avail {
                            AvailableSpace::MinContent | AvailableSpace::MaxContent
                                if !is_scroll =>
                            {
                                let mn = minimum_contribution(
                                    tree,
                                    idx,
                                    axis,
                                    axis_tracks_range.clone(),
                                    other_tracks_range.clone(),
                                    inner_node_size,
                                    est_mode,
                                );
                                let mc = min_content_contribution(
                                    tree,
                                    idx,
                                    axis,
                                    axis_tracks_range.clone(),
                                    other_tracks_range.clone(),
                                    inner_node_size,
                                    est_mode,
                                );
                                let lim = max_fn
                                    .definite_limit(axis_inner, |v, b| tree.resolve_calc_value(v, b));
                                mc.maybe_min(lim).max(mn)
                            }
                            _ => minimum_contribution(
                                tree,
                                idx,
                                axis,
                                axis_tracks_range.clone(),
                                other_tracks_range.clone(),
                                inner_node_size,
                                est_mode,
                            ),
                        };
                        base_sz.max(space)
                    }
                    _ => base_sz,
                };
                tree.subgrid_scratch.tracks[tr_abs].base_size = new_base;

                let mc = has_intr.then(|| {
                    min_content_contribution(
                        tree,
                        idx,
                        axis,
                        axis_tracks_range.clone(),
                        other_tracks_range.clone(),
                        inner_node_size,
                        est_mode,
                    )
                });
                let planned = if max_fn.is_fit_content() {
                    let mxc = max_content_contribution(
                        tree,
                        idx,
                        axis,
                        axis_tracks_range.clone(),
                        other_tracks_range.clone(),
                        inner_node_size,
                        est_mode,
                    )
                    .min(fc_limit);
                    let is_scroll = tree.subgrid_scratch.items[idx]
                        .overflow
                        .axis_get(axis)
                        .is_scroll_container();
                    match mc {
                        Some(mc) if !is_scroll => Some(mc.max(mxc)),
                        _ => Some(mxc),
                    }
                } else if max_fn.is_max_content_alike()
                    || (max_fn.uses_percentage() && axis_inner.is_none())
                {
                    Some(max_content_contribution(
                        tree,
                        idx,
                        axis,
                        axis_tracks_range.clone(),
                        other_tracks_range.clone(),
                        inner_node_size,
                        est_mode,
                    ))
                } else if max_fn.is_intrinsic() {
                    mc
                } else {
                    None
                };
                if let Some(p) = planned {
                    let t = &mut tree.subgrid_scratch.tracks[tr_abs];
                    t.growth_limit_planned_increase = t.growth_limit_planned_increase.max(p);
                }
            }

            for t in &mut tree.subgrid_scratch.tracks[axis_tracks_range.clone()] {
                if t.growth_limit_planned_increase > 0.0 {
                    t.growth_limit = if t.growth_limit == f32::INFINITY {
                        t.growth_limit_planned_increase
                    } else {
                        t.growth_limit.max(t.growth_limit_planned_increase)
                    };
                }
                t.infinitely_growable = false;
                t.growth_limit_planned_increase = 0.0;
                if t.growth_limit < t.base_size {
                    t.growth_limit = t.base_size;
                }
            }
            cursor = next_cursor;
            continue;
        }

        resolve_spanning_batch(
            tree,
            axis,
            axis_tracks_range.clone(),
            other_tracks_range.clone(),
            cursor..next_cursor,
            is_flex,
            axis_avail,
            inner_node_size,
            est_mode,
        );
        cursor = next_cursor;
    }

    tree.subgrid_scratch.sort_indices.truncate(sort_base);
    for t in &mut tree.subgrid_scratch.tracks[axis_tracks_range] {
        if t.growth_limit == f32::INFINITY {
            t.growth_limit = t.base_size;
        }
    }
}


