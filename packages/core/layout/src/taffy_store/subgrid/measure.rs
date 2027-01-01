//! Intrinsic item contribution measurement (`min_content`, `max_content`, `minimum`) and
//! column-only subgrid block sizing for the CSS Grid Level 2 track-sizing algorithm.

use core::ops::Range;

use taffy::geometry::{AbsoluteAxis, AbstractAxis, Size};
use taffy::style::{AvailableSpace, BoxSizing};
use taffy::tree::{LayoutPartialTree, SizingMode};
use taffy::util::{MaybeMath, MaybeResolve, ResolveOrZero};

use super::super::flex1d::helpers::measure_child_axis;
use super::super::view::LayoutView;
use super::col::{measure_col_subgrid_block_size, measure_row_subgrid_inline_size};
use super::types::{AxisExt, KnownDimsCache, SendCompact, SubGridItem, SubTrack, TrackCounts};

#[derive(Copy, Clone)]
pub(super) enum TrackEstimateMode {
    /// Inline pass: estimate block tracks from `max_fn.definite_value`.
    MaxDefinite,
    /// Block / rerun pass: use resolved `track.base_size`.
    BaseSize,
}

#[inline(always)]
pub(super) fn estimate_track(
    tree: &LayoutView<'_>,
    track: &SubTrack,
    parent_size: Option<f32>,
    mode: TrackEstimateMode,
) -> Option<f32> {
    match mode {
        TrackEstimateMode::MaxDefinite => track
            .max_fn()
            .definite_value(parent_size, |v, b| tree.resolve_calc_value(v, b)),
        TrackEstimateMode::BaseSize => Some(track.base_size),
    }
}

#[inline]
pub(super) fn compute_adopted_axis_size(
    owner_tracks: &[SubTrack],
    oz_start: i16,
    oz_end: i16,
    owner_counts: TrackCounts,
    extra_start: f32,
    extra_end: f32,
) -> f32 {
    if owner_tracks.is_empty() {
        return 0.0;
    }
    let s = owner_counts.oz_to_track_vec_index(oz_start);
    let e = owner_counts
        .oz_to_track_vec_index(oz_end)
        .max(s + 1)
        .min(owner_tracks.len().saturating_sub(1));
    let sum: f32 = owner_tracks[(s + 1)..e]
        .iter()
        .map(|t| t.base_size + t.content_alignment_adjustment)
        .sum();
    (sum - extra_start - extra_end).max(0.0)
}

/// Computes an item's estimated grid area size (subtracting any subgrid `extra_margin` insets).
pub(super) fn item_grid_area_size(
    tree: &LayoutView<'_>,
    item: &SubGridItem,
    axis: AbstractAxis,
    axis_tracks_range: Range<usize>,
    other_tracks_range: Range<usize>,
    inner_node_size: Size<Option<f32>>,
    est_mode: TrackEstimateMode,
) -> Size<Option<f32>> {
    let tracks = &tree.subgrid_scratch.tracks;
    let axis_tracks = &tracks[axis_tracks_range];
    let other_tracks = &tracks[other_tracks_range];

    let mut size = Size::NONE;
    let axis_sum = axis_tracks[item.track_range_excluding_lines(axis)]
        .iter()
        .map(|t| {
            let basis = inner_node_size.axis_get(axis);
            let mn = t
                .min_fn()
                .definite_value(basis, |v, b| tree.resolve_calc_value(v, b))?;
            let mx = t
                .max_fn()
                .definite_value(basis, |v, b| tree.resolve_calc_value(v, b))?;
            (mn == mx).then_some(t.base_size)
        })
        .sum::<Option<f32>>()
        .map(|v| (v - item.extra_margin_sum(axis)).max(0.0));
    size.axis_set(axis, axis_sum);

    let other_val = if let Some(known) = item.known_other_axis_size {
        Some(known)
    } else if !other_tracks.is_empty() {
        other_tracks[item.track_range_excluding_lines(axis.other())]
            .iter()
            .map(|t| {
                estimate_track(tree, t, inner_node_size.axis_get(axis.other()), est_mode)
                    .map(|v| v + t.content_alignment_adjustment)
            })
            .sum::<Option<f32>>()
            .map(|v| (v - item.extra_margin_sum(axis.other())).max(0.0))
    } else {
        None
    };
    size.axis_set(axis.other(), other_val);
    size
}

fn item_margins_sum(
    tree: &LayoutView<'_>,
    item: &SubGridItem,
    inner_width: Option<f32>,
) -> Size<f32> {
    let calc = |v, b| tree.resolve_calc_value(v, b);
    Size {
        width: item.margin.left.to_lpa().resolve_or_zero(Some(0.0), calc)
            + item.margin.right.to_lpa().resolve_or_zero(Some(0.0), calc),
        height: item.margin.top.to_lpa().resolve_or_zero(inner_width, calc)
            + item.margin.bottom.to_lpa().resolve_or_zero(inner_width, calc)
            + item.baseline_shim,
    }
}

/// Pre-clamps a single explicit axis of `raw_size` against `(raw_min, raw_max, border-box pb)`
/// before applying `aspect_ratio`. Returns it with the resolved minimum and maximum.
#[inline]
fn pre_clamp_item_size(
    item: &SubGridItem,
    grid_area: Size<Option<f32>>,
    pb: Size<f32>,
    calc: impl Fn(taffy::style::CalcHandle, f32) -> f32 + Copy,
) -> [Size<Option<f32>>; 3] {
    let raw_size = item.size.map(SendCompact::to_dim).maybe_resolve(grid_area, calc);
    let raw_min = item.min_size.map(SendCompact::to_lpa).maybe_resolve(grid_area, calc);
    let mut raw_max = item.max_size.map(SendCompact::to_lpa).maybe_resolve(grid_area, calc);
    if item.box_sizing == BoxSizing::BorderBox {
        raw_max.width = raw_max.width.map(|v| v.max(pb.width));
        raw_max.height = raw_max.height.map(|v| v.max(pb.height));
    }
    let pre_clamped =
        if item.aspect_ratio.is_some() && raw_size.width.is_some() != raw_size.height.is_some() {
            let clamp_ax = |v: f32, lo: Option<f32>, hi: Option<f32>, pb_a: f32| {
                let c = v.maybe_clamp(lo, hi).max(0.0);
                if item.box_sizing == BoxSizing::BorderBox { c.max(pb_a) } else { c }
            };
            Size {
                width: raw_size.width.map(|w| clamp_ax(w, raw_min.width, raw_max.width, pb.width)),
                height: raw_size.height.map(|h| clamp_ax(h, raw_min.height, raw_max.height, pb.height)),
            }
        } else {
            raw_size
        };
    [pre_clamped, raw_min, raw_max]
}

fn item_known_dimensions(
    tree: &LayoutView<'_>,
    item: &SubGridItem,
    grid_area_size: Size<Option<f32>>,
) -> Size<Option<f32>> {
    let calc = |v, b| tree.resolve_calc_value(v, b);
    let margins = item_margins_sum(tree, item, grid_area_size.width);
    let padding = item
        .padding
        .map(SendCompact::to_lp)
        .resolve_or_zero(grid_area_size.width, calc);
    let border = item
        .border
        .map(SendCompact::to_lp)
        .resolve_or_zero(grid_area_size.width, calc);
    let pb = (padding + border).sum_axes();
    let bsa = if item.box_sizing == BoxSizing::ContentBox {
        pb
    } else {
        Size::ZERO
    };
    let [pre_clamped, raw_min, raw_max] = pre_clamp_item_size(item, grid_area_size, pb, calc);
    let inherent = pre_clamped
        .maybe_apply_aspect_ratio(item.aspect_ratio)
        .maybe_add(bsa);
    let min_sz = raw_min
        .maybe_apply_aspect_ratio(item.aspect_ratio)
        .maybe_add(bsa)
        .or(pb.map(Some))
        .maybe_max(pb);
    let max_sz = raw_max
        .maybe_apply_aspect_ratio(item.aspect_ratio)
        .maybe_add(bsa);
    let area_minus_margin = grid_area_size.maybe_sub(margins).maybe_max(Size::ZERO);

    let width = inherent.width.or_else(|| {
        if !item.margin.left.to_lpa().is_auto()
            && !item.margin.right.to_lpa().is_auto()
            && item.is_stretch_aligned(item.justify_self)
        {
            area_minus_margin.width
        } else {
            None
        }
    });
    let Size { width, height } = Size {
        width,
        height: inherent.height,
    }
    .maybe_apply_aspect_ratio(item.aspect_ratio);
    let height = height.or_else(|| {
        if !item.margin.top.to_lpa().is_auto()
            && !item.margin.bottom.to_lpa().is_auto()
            && item.is_stretch_aligned(item.align_self)
        {
            area_minus_margin.height
        } else {
            None
        }
    });
    Size { width, height }
        .maybe_apply_aspect_ratio(item.aspect_ratio)
        .maybe_clamp(min_sz, max_sz)
}

fn measure_item_raw(
    tree: &mut LayoutView<'_>,
    item_idx: usize,
    axis: AbstractAxis,
    other_tracks_range: Range<usize>,
    grid_area_size: Size<Option<f32>>,
    available_space: Size<Option<f32>>,
    fallback_avail: AvailableSpace,
) -> f32 {
    let mut item = tree.subgrid_scratch.items[item_idx];
    let Some(node) = item.node else {
        return item.min_floor;
    };

    let known = if let Some(entry) = item.known_dimensions_cache
        && entry.grid_area_size == grid_area_size
    {
        entry.known_dimensions
    } else {
        let kd = item_known_dimensions(tree, &item, grid_area_size);
        item.known_dimensions_cache = Some(KnownDimsCache {
            grid_area_size,
            known_dimensions: kd,
        });
        tree.subgrid_scratch.items[item_idx].known_dimensions_cache = item.known_dimensions_cache;
        kd
    };
    if let Some(sz) = known.axis_get(axis) {
        return sz;
    }

    if axis == AbstractAxis::Inline
        && let Some(sg_idx) = item.subgrid_idx
        && !tree.subgrid_scratch.subgrids[sg_idx as usize].subgrid_cols
    {
        return measure_row_subgrid_inline_size(
            tree,
            sg_idx as usize,
            known,
            grid_area_size,
            available_space.width.map(AvailableSpace::Definite).unwrap_or(fallback_avail),
        );
    }
    if axis == AbstractAxis::Block
        && let Some(sg_idx) = item.subgrid_idx
    {
        let sg = tree.subgrid_scratch.subgrids[sg_idx as usize];
        if sg.subgrid_cols && !sg.subgrid_rows {
            let adopted_cols = sg.col_owner_tracks_range().unwrap_or(other_tracks_range);
            return measure_col_subgrid_block_size(
                tree,
                sg_idx as usize,
                adopted_cols,
                known,
                grid_area_size,
                fallback_avail,
            );
        }
    }

    let calc = |v, b| tree.resolve_calc_value(v, b);
    let avail_minus_margin = if available_space.width.is_none() && available_space.height.is_none()
    {
        available_space
    } else {
        let m = item
            .margin
            .map(SendCompact::to_lpa)
            .resolve_or_zero(grid_area_size.width, calc);
        Size {
            width: available_space
                .width
                .map(|w| (w - m.horizontal_axis_sum()).max(0.0)),
            height: available_space
                .height
                .map(|h| (h - m.vertical_axis_sum() - item.baseline_shim).max(0.0)),
        }
    };
    let avail = avail_minus_margin.map(|opt| match opt {
        Some(v) => AvailableSpace::Definite(v),
        None => fallback_avail,
    });
    let abs_axis = match axis {
        AbstractAxis::Inline => AbsoluteAxis::Horizontal,
        AbstractAxis::Block => AbsoluteAxis::Vertical,
    };
    measure_child_axis(
        tree,
        node,
        known,
        grid_area_size,
        avail,
        SizingMode::InherentSize,
        abs_axis,
    )
}

fn cached_grid_area_size(
    tree: &mut LayoutView<'_>,
    item_idx: usize,
    axis: AbstractAxis,
    axis_tracks_range: Range<usize>,
    other_tracks_range: Range<usize>,
    inner_node_size: Size<Option<f32>>,
    est_mode: TrackEstimateMode,
) -> Size<Option<f32>> {
    if let Some(cached) = tree.subgrid_scratch.items[item_idx].grid_area_size_cache {
        return cached;
    }
    let item = tree.subgrid_scratch.items[item_idx];
    let sz = item_grid_area_size(
        tree,
        &item,
        axis,
        axis_tracks_range,
        other_tracks_range,
        inner_node_size,
        est_mode,
    );
    tree.subgrid_scratch.items[item_idx].grid_area_size_cache = Some(sz);
    sz
}

#[allow(clippy::too_many_arguments)]
pub(super) fn min_content_contribution(
    tree: &mut LayoutView<'_>,
    item_idx: usize,
    axis: AbstractAxis,
    axis_tracks_range: Range<usize>,
    other_tracks_range: Range<usize>,
    inner_node_size: Size<Option<f32>>,
    est_mode: TrackEstimateMode,
) -> f32 {
    let item = tree.subgrid_scratch.items[item_idx];
    if item.node.is_none() {
        return item.min_floor;
    }
    let grid_area = cached_grid_area_size(
        tree,
        item_idx,
        axis,
        axis_tracks_range,
        other_tracks_range.clone(),
        inner_node_size,
        est_mode,
    );
    let avail = grid_area.axis_with(axis, None);
    let m = item_margins_sum(tree, &item, avail.width);
    let raw = match tree.subgrid_scratch.items[item_idx]
        .min_content_cache
        .axis_get(axis)
    {
        Some(v) => v,
        None => {
            let v = measure_item_raw(
                tree,
                item_idx,
                axis,
                other_tracks_range,
                grid_area,
                avail,
                AvailableSpace::MinContent,
            );
            tree.subgrid_scratch.items[item_idx]
                .min_content_cache
                .axis_set(axis, Some(v));
            v
        }
    };
    (raw + m.axis_get(axis) + item.extra_margin_sum(axis)).max(0.0)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn max_content_contribution(
    tree: &mut LayoutView<'_>,
    item_idx: usize,
    axis: AbstractAxis,
    axis_tracks_range: Range<usize>,
    other_tracks_range: Range<usize>,
    inner_node_size: Size<Option<f32>>,
    est_mode: TrackEstimateMode,
) -> f32 {
    let item = tree.subgrid_scratch.items[item_idx];
    if item.node.is_none() {
        return item.min_floor;
    }
    let grid_area = cached_grid_area_size(
        tree,
        item_idx,
        axis,
        axis_tracks_range,
        other_tracks_range.clone(),
        inner_node_size,
        est_mode,
    );
    let avail = grid_area.axis_with(axis, None);
    let m = item_margins_sum(tree, &item, avail.width);
    let raw = match tree.subgrid_scratch.items[item_idx]
        .max_content_cache
        .axis_get(axis)
    {
        Some(v) => v,
        None => {
            let v = measure_item_raw(
                tree,
                item_idx,
                axis,
                other_tracks_range,
                grid_area,
                avail,
                AvailableSpace::MaxContent,
            );
            tree.subgrid_scratch.items[item_idx]
                .max_content_cache
                .axis_set(axis, Some(v));
            v
        }
    };
    (raw + m.axis_get(axis) + item.extra_margin_sum(axis)).max(0.0)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn minimum_contribution(
    tree: &mut LayoutView<'_>,
    item_idx: usize,
    axis: AbstractAxis,
    axis_tracks_range: Range<usize>,
    other_tracks_range: Range<usize>,
    inner_node_size: Size<Option<f32>>,
    est_mode: TrackEstimateMode,
) -> f32 {
    let item = tree.subgrid_scratch.items[item_idx];
    if item.node.is_none() {
        return item.min_floor;
    }
    let grid_area = cached_grid_area_size(
        tree,
        item_idx,
        axis,
        axis_tracks_range.clone(),
        other_tracks_range.clone(),
        inner_node_size,
        est_mode,
    );
    let avail = grid_area.axis_with(axis, None);
    let m = item_margins_sum(tree, &item, avail.width);
    let raw = match tree.subgrid_scratch.items[item_idx]
        .minimum_cache
        .axis_get(axis)
    {
        Some(v) => v,
        None => {
            let calc = |v, b| tree.resolve_calc_value(v, b);
            let pb = (item.padding.map(SendCompact::to_lp).resolve_or_zero(grid_area.width, calc)
                + item.border.map(SendCompact::to_lp).resolve_or_zero(grid_area.width, calc))
            .sum_axes();
            let bsa = if item.box_sizing == BoxSizing::ContentBox {
                pb
            } else {
                Size::ZERO
            };
            let [pre_clamped, raw_min, raw_max] = pre_clamp_item_size(&item, grid_area, pb, calc);
            let explicit = pre_clamped
                .maybe_apply_aspect_ratio(item.aspect_ratio)
                .maybe_add(bsa)
                .axis_get(axis)
                .map(|sz| {
                    sz.maybe_clamp(
                        raw_min.axis_get(axis).maybe_add(bsa.axis_get(axis)),
                        raw_max.axis_get(axis).maybe_add(bsa.axis_get(axis)),
                    )
                })
                .or_else(|| {
                    item.min_size
                        .map(SendCompact::to_lpa)
                        .maybe_resolve(grid_area.map(|s| s.unwrap_or(0.0)), calc)
                        .maybe_apply_aspect_ratio(item.aspect_ratio)
                        .maybe_add(bsa)
                        .axis_get(axis)
                })
                .or_else(|| item.overflow.axis_get(axis).is_scroll_container().then_some(0.0));

            let v = match explicit {
                Some(v) => v,
                None => {
                    let tr_range = item.track_range_excluding_lines(axis);
                    let tracks = &tree.subgrid_scratch.tracks[axis_tracks_range.clone()];
                    let spanned = &tracks[tr_range];
                    let spans_auto = spanned
                        .iter()
                        .any(|t| t.min_fn().behaves_as_auto(inner_node_size.axis_get(axis)));
                    let single = spanned.len() == 1;
                    let use_content =
                        spans_auto && (single || !spanned.iter().any(SubTrack::is_flexible));
                    if use_content {
                        let mc = match tree.subgrid_scratch.items[item_idx]
                            .min_content_cache
                            .axis_get(axis)
                        {
                            Some(v) => v,
                            None => {
                                let v = measure_item_raw(
                                    tree,
                                    item_idx,
                                    axis,
                                    other_tracks_range,
                                    grid_area,
                                    avail,
                                    AvailableSpace::MinContent,
                                );
                                tree.subgrid_scratch.items[item_idx]
                                    .min_content_cache
                                    .axis_set(axis, Some(v));
                                v
                            }
                        };
                        let fixed_limit: Option<f32> = {
                            let tracks = &tree.subgrid_scratch.tracks[axis_tracks_range];
                            let spanned = &tracks[item.track_range_excluding_lines(axis)];
                            let basis = inner_node_size.axis_get(axis);
                            let mut sum = 0.0;
                            let mut ok = true;
                            for t in spanned {
                                if let Some(d) = t
                                    .max_fn()
                                    .definite_value(basis, |v, b| tree.resolve_calc_value(v, b))
                                {
                                    sum += d;
                                } else {
                                    ok = false;
                                    break;
                                }
                            }
                            ok.then_some(sum)
                        };
                        let margin_sum = m.axis_get(axis) + item.extra_margin_sum(axis);
                        let clamped_limit = fixed_limit.map(|lim| (lim - margin_sum).max(0.0));
                        mc.maybe_min(clamped_limit).max(pb.axis_get(axis))
                    } else {
                        0.0
                    }
                }
            };
            tree.subgrid_scratch.items[item_idx]
                .minimum_cache
                .axis_set(axis, Some(v));
            v
        }
    };
    (raw + m.axis_get(axis) + item.extra_margin_sum(axis)).max(0.0)
}
