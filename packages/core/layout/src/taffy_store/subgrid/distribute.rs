//! Space distribution across spanned tracks, track maximisation (§11.6), flexible (`fr`) track
//! expansion (§11.7), `auto` track stretching (§11.8), and track alignment.

use core::ops::Range;

use taffy::geometry::{AbstractAxis, Line, Size};
use taffy::style::{AlignContent, AlignContentKeyword, AvailableSpace};

use super::super::flex1d::helpers::{apply_alignment_fallback, compute_alignment_offset};
use super::super::view::LayoutView;
use super::measure::{TrackEstimateMode, max_content_contribution};
use super::types::{SubGridItem, SubTrack};

#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum ContributionKind {
    Minimum,
    Maximum,
}

#[inline]
fn reverse_align_content(kw: AlignContentKeyword) -> AlignContentKeyword {
    match kw {
        AlignContentKeyword::Start => AlignContentKeyword::End,
        AlignContentKeyword::FlexStart => AlignContentKeyword::FlexEnd,
        AlignContentKeyword::End => AlignContentKeyword::Start,
        AlignContentKeyword::FlexEnd => AlignContentKeyword::FlexStart,
        other => other,
    }
}

#[inline(always)]
pub(super) fn item_abs_range(item: &SubGridItem, axis: AbstractAxis, track_base: usize) -> Range<usize> {
    let r = item.track_range_excluding_lines(axis);
    (track_base + r.start)..(track_base + r.end)
}

#[inline(always)]
pub(super) fn crossed_flex_sum(tracks: &[SubTrack]) -> f32 {
    tracks.iter().filter(|t| t.is_flexible()).map(SubTrack::flex_factor).sum()
}

#[inline(always)]
pub(super) fn flush_base_increases(tracks: &mut [SubTrack]) {
    for t in tracks {
        t.base_size += t.base_size_planned_increase;
        t.base_size_planned_increase = 0.0;
    }
}

#[inline(always)]
pub(super) fn flush_growth_increases(tracks: &mut [SubTrack], set_infinitely_growable: bool) {
    for t in tracks {
        if t.growth_limit_planned_increase > 0.0 {
            t.growth_limit = if t.growth_limit == f32::INFINITY {
                t.base_size + t.growth_limit_planned_increase
            } else {
                t.growth_limit + t.growth_limit_planned_increase
            };
            t.infinitely_growable = set_infinitely_growable;
        } else {
            t.infinitely_growable = false;
        }
        t.growth_limit_planned_increase = 0.0;
    }
}

pub(super) fn distribute_to_base_size(
    is_flex: bool,
    space: f32,
    tracks: &mut [SubTrack],
    affected: impl Fn(&SubTrack) -> bool,
    limit: impl Fn(&SubTrack) -> f32,
    kind: ContributionKind,
) {
    if is_flex {
        let filter = |t: &SubTrack| t.is_flexible() && affected(t);
        let flex_sum: f32 = tracks.iter().filter(|t| filter(t)).map(SubTrack::flex_factor).sum();
        if flex_sum > 0.0 {
            distribute_to_base_inner(space, tracks, filter, SubTrack::flex_factor, limit, kind);
        } else {
            distribute_to_base_inner(space, tracks, filter, |_| 1.0, limit, kind);
        }
    } else {
        distribute_to_base_inner(space, tracks, affected, |_| 1.0, limit, kind);
    }
}

fn distribute_to_base_inner(
    space: f32,
    tracks: &mut [SubTrack],
    affected: impl Fn(&SubTrack) -> bool,
    proportion: impl Fn(&SubTrack) -> f32,
    limit: impl Fn(&SubTrack) -> f32,
    kind: ContributionKind,
) {
    if space == 0.0 || !tracks.iter().any(&affected) {
        return;
    }
    let current: f32 = tracks.iter().map(|t| t.base_size).sum();
    let extra = (space - current).max(0.0);
    let rem = distribute_up_to_limits(extra, tracks, &affected, &proportion, |t| t.base_size, &limit);
    if rem > 0.000_001 {
        let mut filter = match kind {
            ContributionKind::Minimum => {
                (|t: &SubTrack| t.max_fn().is_intrinsic()) as fn(&SubTrack) -> bool
            }
            ContributionKind::Maximum => {
                (|t: &SubTrack| t.max_fn().is_max_or_fit_content()) as fn(&SubTrack) -> bool
            }
        };
        if !tracks.iter().any(|t| affected(t) && filter(t)) {
            filter = |_| true;
        }
        distribute_up_to_limits(
            rem,
            tracks,
            |t| affected(t) && filter(t),
            &proportion,
            |t| t.base_size,
            |t| t.fit_content_limit,
        );
    }
    for t in tracks {
        if t.item_incurred_increase > t.base_size_planned_increase {
            t.base_size_planned_increase = t.item_incurred_increase;
        }
        t.item_incurred_increase = 0.0;
    }
}

pub(super) fn distribute_to_growth_limit(
    space: f32,
    tracks: &mut [SubTrack],
    affected: impl Fn(&SubTrack) -> bool,
) {
    if space == 0.0 || !tracks.iter().any(&affected) {
        return;
    }
    let gl_or_base = |t: &SubTrack| {
        if t.growth_limit == f32::INFINITY { t.base_size } else { t.growth_limit }
    };
    let current: f32 = tracks.iter().map(gl_or_base).sum();
    let extra = (space - current).max(0.0);
    let rem = distribute_up_to_limits(
        extra,
        tracks,
        |t| affected(t) && (t.infinitely_growable || t.growth_limit == f32::INFINITY),
        |_| 1.0,
        gl_or_base,
        |t| t.fit_content_limit,
    );
    if rem > 0.0 {
        distribute_up_to_limits(rem, tracks, &affected, |_| 1.0, gl_or_base, |t| t.fit_content_limit);
    }
    for t in tracks {
        if t.item_incurred_increase > t.growth_limit_planned_increase {
            t.growth_limit_planned_increase = t.item_incurred_increase;
        }
        t.item_incurred_increase = 0.0;
    }
}

pub(super) fn maximise_tracks(tracks: &mut [SubTrack], avail: AvailableSpace) {
    let used: f32 = tracks.iter().map(|t| t.base_size).sum();
    let free = avail.compute_free_space(used);
    if free == f32::INFINITY {
        for t in tracks {
            t.base_size = t.growth_limit;
        }
    } else if free > 0.0 {
        distribute_up_to_limits(
            free,
            tracks,
            |_| true,
            |_| 1.0,
            |t| t.base_size,
            SubTrack::fit_content_limited_growth_limit,
        );
        for t in tracks {
            t.base_size += t.item_incurred_increase;
            t.item_incurred_increase = 0.0;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn expand_flexible_tracks(
    tree: &mut LayoutView<'_>,
    axis: AbstractAxis,
    axis_tracks_range: Range<usize>,
    other_tracks_range: Range<usize>,
    items_range: Range<usize>,
    axis_min_size: Option<f32>,
    axis_max_size: Option<f32>,
    avail: AvailableSpace,
    inner_node_size: Size<Option<f32>>,
    est_mode: TrackEstimateMode,
) {
    let flex_fraction = match avail {
        AvailableSpace::Definite(avail_px) => {
            let tracks = &tree.subgrid_scratch.tracks[axis_tracks_range.clone()];
            let used: f32 = tracks.iter().map(|t| t.base_size).sum();
            if avail_px - used <= 0.0 { 0.0 } else { find_size_of_fr(tracks, avail_px) }
        }
        AvailableSpace::MinContent => 0.0,
        AvailableSpace::MaxContent => {
            let mut fr = tree.subgrid_scratch.tracks[axis_tracks_range.clone()]
                .iter()
                .filter(|t| t.is_flexible())
                .map(|t| {
                    let f = t.flex_factor();
                    if f > 1.0 { t.base_size / f } else { t.base_size }
                })
                .fold(0.0f32, f32::max);
            for idx in items_range {
                if !tree.subgrid_scratch.items[idx].crosses_flexible(axis) {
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
                let tr = item_abs_range(&tree.subgrid_scratch.items[idx], axis, axis_tracks_range.start);
                fr = fr.max(find_size_of_fr(&tree.subgrid_scratch.tracks[tr], mxc));
            }
            let tracks = &tree.subgrid_scratch.tracks[axis_tracks_range.clone()];
            let hypo: f32 = tracks
                .iter()
                .map(|t| if t.is_flexible() { t.base_size.max(t.flex_factor() * fr) } else { t.base_size })
                .sum();
            let mn = axis_min_size.unwrap_or(0.0);
            let mx = axis_max_size.unwrap_or(f32::INFINITY);
            if hypo < mn {
                find_size_of_fr(tracks, mn)
            } else if hypo > mx {
                find_size_of_fr(tracks, mx)
            } else {
                fr
            }
        }
    };
    for t in &mut tree.subgrid_scratch.tracks[axis_tracks_range] {
        if t.is_flexible() {
            t.base_size = t.base_size.max(t.flex_factor() * flex_fraction);
        }
    }
}

fn find_size_of_fr(tracks: &[SubTrack], space_to_fill: f32) -> f32 {
    if space_to_fill == 0.0 {
        return 0.0;
    }
    let mut hypo = f32::INFINITY;
    for _ in 0..=tracks.len() {
        let mut used = 0.0;
        let mut flex_sum = 0.0;
        for t in tracks {
            if t.is_flexible() && t.flex_factor() * hypo >= t.base_size {
                flex_sum += t.flex_factor();
            } else {
                used += t.base_size;
            }
        }
        let prev = hypo;
        hypo = (space_to_fill - used) / flex_sum.max(1.0);
        if tracks.iter().all(|t| {
            !t.is_flexible()
                || t.flex_factor() * hypo >= t.base_size
                || t.flex_factor() * prev < t.base_size
        }) {
            break;
        }
    }
    hypo
}

pub(super) fn stretch_auto_tracks(tracks: &mut [SubTrack], axis_min: Option<f32>, avail: AvailableSpace) {
    let count = tracks.iter().filter(|t| t.max_fn().is_auto()).count();
    if count == 0 {
        return;
    }
    let used: f32 = tracks.iter().map(|t| t.base_size).sum();
    let free = if avail.is_definite() {
        avail.compute_free_space(used)
    } else {
        axis_min.map_or(0.0, |m| m - used)
    };
    if free > 0.0 {
        let add = free / count as f32;
        for t in tracks.iter_mut().filter(|t| t.max_fn().is_auto()) {
            t.base_size += add;
        }
    }
}

fn distribute_up_to_limits(
    mut space: f32,
    tracks: &mut [SubTrack],
    affected: impl Fn(&SubTrack) -> bool,
    proportion: impl Fn(&SubTrack) -> f32,
    prop_val: impl Fn(&SubTrack) -> f32,
    limit: impl Fn(&SubTrack) -> f32,
) -> f32 {
    const THRESHOLD: f32 = 0.01;
    for _ in 0..=tracks.len() {
        if space <= THRESHOLD {
            break;
        }
        let mut prop_sum = 0.0;
        let mut min_inc = f32::INFINITY;
        for t in tracks.iter() {
            if affected(t) && prop_val(t) + t.item_incurred_increase < limit(t) {
                let p = proportion(t);
                prop_sum += p;
                let headroom = (limit(t) - prop_val(t) - t.item_incurred_increase) / p;
                if headroom < min_inc {
                    min_inc = headroom;
                }
            }
        }
        if prop_sum == 0.0 {
            break;
        }
        let inc_unit = min_inc.min(space / prop_sum);
        for t in tracks.iter_mut() {
            if !affected(t) {
                continue;
            }
            let inc = inc_unit * proportion(t);
            if inc > 0.0 && prop_val(t) + t.item_incurred_increase + inc <= limit(t) + THRESHOLD {
                t.item_incurred_increase += inc;
                space -= inc;
            }
        }
    }
    space
}

/// Aligns tracks within the container content box (reusing shared `flex1d::helpers` alignment).
pub(super) fn align_tracks(
    content_box_size: f32,
    padding: Line<f32>,
    border: Line<f32>,
    tracks: &mut [SubTrack],
    alignment: AlignContent,
    reversed: bool,
) {
    let used: f32 = tracks.iter().map(|t| t.base_size).sum();
    let free = content_box_size - used;
    let origin = padding.start + border.start;
    let num_tracks = tracks.iter().skip(1).step_by(2).filter(|t| !t.is_collapsed).count();

    let mut kw = apply_alignment_fallback(free, num_tracks, alignment);
    if reversed {
        kw = reverse_align_content(kw);
    }
    let empty_off = if num_tracks == 0 {
        compute_alignment_offset(free, num_tracks, 0.0, kw, true)
    } else {
        0.0
    };
    let mut cursor = origin + empty_off;
    let mut seen = false;
    let mut place = |i: usize, t: &mut SubTrack| {
        let is_non_collapsed = (i % 2 != 0) && !t.is_collapsed;
        let is_first = is_non_collapsed && !seen;
        let off = if is_non_collapsed {
            compute_alignment_offset(free, num_tracks, 0.0, kw, is_first)
        } else {
            0.0
        };
        t.offset = cursor + off;
        cursor += off + t.base_size;
        if is_non_collapsed {
            seen = true;
        }
    };
    if reversed {
        for (i, t) in tracks.iter_mut().rev().enumerate() {
            place(i, t);
        }
    } else {
        for (i, t) in tracks.iter_mut().enumerate() {
            place(i, t);
        }
    }
}
