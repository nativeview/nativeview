//! Multi-track spanning item resolution batches for CSS Grid §11.5 intrinsic sizing.

use core::ops::Range;

use taffy::geometry::{AbstractAxis, Size};
use taffy::style::AvailableSpace;
use taffy::tree::LayoutPartialTree;
use taffy::util::MaybeMath;

use super::super::view::LayoutView;
use super::distribute::{
    ContributionKind, crossed_flex_sum, distribute_to_base_size, distribute_to_growth_limit,
    flush_base_increases, flush_growth_increases, item_abs_range,
};
use super::measure::{
    TrackEstimateMode, max_content_contribution, min_content_contribution, minimum_contribution,
};
use super::types::{AxisExt, SubTrack};

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_spanning_batch(
    tree: &mut LayoutView<'_>,
    axis: AbstractAxis,
    axis_tracks_range: Range<usize>,
    other_tracks_range: Range<usize>,
    batch: Range<usize>,
    is_flex: bool,
    axis_avail: AvailableSpace,
    inner_node_size: Size<Option<f32>>,
    est_mode: TrackEstimateMode,
) {
    let axis_inner = inner_node_size.axis_get(axis);

    // 1. Intrinsic minimums.
    for pos in batch.clone() {
        let idx = tree.subgrid_scratch.sort_indices[pos];
        if !tree.subgrid_scratch.items[idx].crosses_intrinsic(axis) {
            continue;
        }
        let is_scroll = tree.subgrid_scratch.items[idx]
            .overflow
            .axis_get(axis)
            .is_scroll_container();
        let space = match axis_avail {
            AvailableSpace::MinContent | AvailableSpace::MaxContent if !is_scroll => {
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
                let lim = spanned_track_limit(tree, idx, axis, axis_tracks_range.clone(), axis_inner);
                let lim_mc = mc.maybe_min(lim).max(mn);
                if is_flex {
                    let tr = item_abs_range(&tree.subgrid_scratch.items[idx], axis, axis_tracks_range.start);
                    let spanned = &tree.subgrid_scratch.tracks[tr];
                    let inflex: f32 = spanned
                        .iter()
                        .filter(|t| !t.is_flexible())
                        .map(|t| t.base_size)
                        .sum();
                    let scale = crossed_flex_sum(spanned).min(1.0);
                    mn.max(inflex + (lim_mc - inflex).max(0.0) * scale)
                } else {
                    lim_mc
                }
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
        if space > 0.0 {
            let tr = item_abs_range(&tree.subgrid_scratch.items[idx], axis, axis_tracks_range.start);
            let calc_ctx = tree.calc_ctx;
            let store = tree.store;
            let affected = |t: &SubTrack| {
                t.min_fn()
                    .definite_value(axis_inner, |v, b| calc_ctx.resolve_handle(store, v, b))
                    .is_none()
            };
            let tracks = &mut tree.subgrid_scratch.tracks[tr];
            let limit_fn: fn(&SubTrack) -> f32 = if is_scroll {
                SubTrack::fit_content_limited_growth_limit
            } else {
                |t| t.growth_limit
            };
            distribute_to_base_size(is_flex, space, tracks, affected, limit_fn, ContributionKind::Minimum);
        }
    }
    flush_base_increases(&mut tree.subgrid_scratch.tracks[axis_tracks_range.clone()]);

    // 2. Content-based minimums.
    for pos in batch.clone() {
        let idx = tree.subgrid_scratch.sort_indices[pos];
        let tr = item_abs_range(&tree.subgrid_scratch.items[idx], axis, axis_tracks_range.start);
        if !tree.subgrid_scratch.tracks[tr.clone()]
            .iter()
            .any(|t| t.min_fn().is_min_or_max_content())
        {
            continue;
        }
        let space = min_content_contribution(
            tree,
            idx,
            axis,
            axis_tracks_range.clone(),
            other_tracks_range.clone(),
            inner_node_size,
            est_mode,
        );
        if space > 0.0 {
            let is_scroll = tree.subgrid_scratch.items[idx]
                .overflow
                .axis_get(axis)
                .is_scroll_container();
            let limit_fn: fn(&SubTrack) -> f32 = if is_scroll {
                SubTrack::fit_content_limited_growth_limit
            } else {
                |t| t.growth_limit
            };
            distribute_to_base_size(
                is_flex,
                space,
                &mut tree.subgrid_scratch.tracks[tr],
                |t| t.min_fn().is_min_or_max_content(),
                limit_fn,
                ContributionKind::Minimum,
            );
        }
    }
    flush_base_increases(&mut tree.subgrid_scratch.tracks[axis_tracks_range.clone()]);

    // 3. Max-content minimums.
    if axis_avail == AvailableSpace::MaxContent {
        let is_auto_min = |t: &SubTrack| t.min_fn().is_auto() && !t.max_fn().is_min_content();
        for pos in batch.clone() {
            let idx = tree.subgrid_scratch.sort_indices[pos];
            let tr = item_abs_range(&tree.subgrid_scratch.items[idx], axis, axis_tracks_range.start);
            if !tree.subgrid_scratch.tracks[tr.clone()]
                .iter()
                .any(|t| is_auto_min(t) || t.min_fn().is_max_content())
            {
                continue;
            }
            let mxc = max_content_contribution(
                tree,
                idx,
                axis,
                axis_tracks_range.clone(),
                other_tracks_range.clone(),
                inner_node_size,
                est_mode,
            );
            let lim = spanned_track_limit(tree, idx, axis, axis_tracks_range.clone(), axis_inner);
            let mut space = mxc.maybe_min(lim);
            if is_flex {
                let spanned = &tree.subgrid_scratch.tracks[tr.clone()];
                let inflex: f32 = spanned
                    .iter()
                    .filter(|t| !t.is_flexible())
                    .map(|t| t.base_size)
                    .sum();
                let scale = crossed_flex_sum(spanned).min(1.0);
                space = inflex + (space - inflex).max(0.0) * scale;
            }
            if space > 0.0 {
                let tracks = &mut tree.subgrid_scratch.tracks[tr];
                if tracks.iter().any(|t| t.min_fn().is_max_content()) {
                    distribute_to_base_size(
                        is_flex,
                        space,
                        tracks,
                        |t| t.min_fn().is_max_content(),
                        |_| f32::INFINITY,
                        ContributionKind::Maximum,
                    );
                } else {
                    distribute_to_base_size(
                        is_flex,
                        space,
                        tracks,
                        is_auto_min,
                        SubTrack::fit_content_limited_growth_limit,
                        ContributionKind::Maximum,
                    );
                }
            }
        }
        flush_base_increases(&mut tree.subgrid_scratch.tracks[axis_tracks_range.clone()]);
    }

    for pos in batch.clone() {
        let idx = tree.subgrid_scratch.sort_indices[pos];
        let tr = item_abs_range(&tree.subgrid_scratch.items[idx], axis, axis_tracks_range.start);
        if !tree.subgrid_scratch.tracks[tr.clone()]
            .iter()
            .any(|t| t.min_fn().is_max_content())
        {
            continue;
        }
        let space = max_content_contribution(
            tree,
            idx,
            axis,
            axis_tracks_range.clone(),
            other_tracks_range.clone(),
            inner_node_size,
            est_mode,
        );
        if space > 0.0 {
            distribute_to_base_size(
                is_flex,
                space,
                &mut tree.subgrid_scratch.tracks[tr],
                |t| t.min_fn().is_max_content(),
                |t| t.growth_limit,
                ContributionKind::Maximum,
            );
        }
    }
    flush_base_increases(&mut tree.subgrid_scratch.tracks[axis_tracks_range.clone()]);

    for t in &mut tree.subgrid_scratch.tracks[axis_tracks_range.clone()] {
        if t.growth_limit < t.base_size {
            t.growth_limit = t.base_size;
        }
    }

    if !is_flex {
        for pos in batch.clone() {
            let idx = tree.subgrid_scratch.sort_indices[pos];
            let tr = item_abs_range(&tree.subgrid_scratch.items[idx], axis, axis_tracks_range.start);
            if !tree.subgrid_scratch.tracks[tr.clone()]
                .iter()
                .any(|t| !t.max_fn().has_definite_value(axis_inner))
            {
                continue;
            }
            let space = min_content_contribution(
                tree,
                idx,
                axis,
                axis_tracks_range.clone(),
                other_tracks_range.clone(),
                inner_node_size,
                est_mode,
            );
            if space > 0.0 {
                distribute_to_growth_limit(space, &mut tree.subgrid_scratch.tracks[tr], |t| {
                    !t.max_fn().has_definite_value(axis_inner)
                });
            }
        }
        flush_growth_increases(&mut tree.subgrid_scratch.tracks[axis_tracks_range.clone()], true);

        for pos in batch {
            let idx = tree.subgrid_scratch.sort_indices[pos];
            let tr = item_abs_range(&tree.subgrid_scratch.items[idx], axis, axis_tracks_range.start);
            let is_mxc_max = |t: &SubTrack| {
                t.max_fn().is_max_content_alike()
                    || (t.max_fn().uses_percentage() && axis_inner.is_none())
            };
            if !tree.subgrid_scratch.tracks[tr.clone()].iter().any(is_mxc_max) {
                continue;
            }
            let space = max_content_contribution(
                tree,
                idx,
                axis,
                axis_tracks_range.clone(),
                other_tracks_range.clone(),
                inner_node_size,
                est_mode,
            );
            if space > 0.0 {
                distribute_to_growth_limit(space, &mut tree.subgrid_scratch.tracks[tr], is_mxc_max);
            }
        }
        flush_growth_increases(&mut tree.subgrid_scratch.tracks[axis_tracks_range], false);
    }
}

pub(super) fn spanned_track_limit(
    tree: &LayoutView<'_>,
    item_idx: usize,
    axis: AbstractAxis,
    axis_tracks_range: Range<usize>,
    axis_inner: Option<f32>,
) -> Option<f32> {
    let tr = item_abs_range(&tree.subgrid_scratch.items[item_idx], axis, axis_tracks_range.start);
    let mut sum = 0.0;
    for t in &tree.subgrid_scratch.tracks[tr] {
        sum += t
            .max_fn()
            .definite_limit(axis_inner, |v, b| tree.resolve_calc_value(v, b))?;
    }
    Some(sum)
}
