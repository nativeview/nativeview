//! Container constants, explicit grid resolution (`auto-fill`/`auto-fit`/`repeat(N)`/`calc()`),
//! and zero-alloc `SubTrack` initialization matching Taffy 0.17.0 semantics.

use core::ops::Range;

use taffy::geometry::{AbsoluteAxis, AbstractAxis, Point, Rect, Size};
use taffy::prelude::TaffyAuto;
use taffy::style::{
    AlignContent, AlignItems, AvailableSpace, BoxSizing, CalcHandle, Contain,
    ContainingBlockClaims, CoreStyle, Direction, GenericGridTemplateComponent, GenericRepetition,
    GridContainerStyle, LengthPercentage, Overflow, RepetitionCount, TrackSizingFunction,
};
use taffy::tree::{LayoutInput, LayoutPartialTree, SizingMode};
use taffy::util::{MaybeMath, MaybeResolve, ResolveOrZero};

use super::super::style::StyleView;
use super::super::view::LayoutView;
use super::types::{MAX_GRID_TRACKS, SubTrack, TrackCounts, TrackKind};

/// Resolved grid container constants (exact mirror of Taffy 0.17.0 `GridContainerConstants`).
#[derive(Copy, Clone)]
pub(super) struct GridContainerConstants {
    pub(super) direction: Direction,
    pub(super) contain: Contain,
    pub(super) containing_block_claims: ContainingBlockClaims,
    pub(super) padding: Rect<f32>,
    pub(super) border: Rect<f32>,
    pub(super) padding_border_size: Size<f32>,
    pub(super) min_size: Size<Option<f32>>,
    pub(super) max_size: Size<Option<f32>>,
    pub(super) preferred_size: Size<Option<f32>>,
    pub(super) scrollbar_gutter: Point<f32>,
    pub(super) is_scroll_container: bool,
    pub(super) content_box_inset: Rect<f32>,
    pub(super) align_content: AlignContent,
    pub(super) justify_content: AlignContent,
    pub(super) align_items: AlignItems,
    pub(super) justify_items: AlignItems,
    pub(super) available_grid_space: Size<AvailableSpace>,
    pub(super) outer_node_size: Size<Option<f32>>,
    pub(super) inner_min_size: Size<Option<f32>>,
    pub(super) inner_max_size: Size<Option<f32>>,
    pub(super) inner_node_size: Size<Option<f32>>,
}

#[derive(Copy, Clone)]
pub(super) enum AutoRepeatStrategy {
    MaxRepetitionsThatDoNotOverflow,
    MinRepetitionsThatDoOverflow,
}

/// Resolves container box edges, constraints, alignment, and available grid space.
pub(super) fn compute_container_constants(
    tree: &LayoutView<'_>,
    style: &StyleView<'_>,
    inputs: LayoutInput,
) -> GridContainerConstants {
    let LayoutInput {
        known_dimensions,
        parent_size,
        available_space,
        ..
    } = inputs;
    let calc = |val, basis| tree.resolve_calc_value(val, basis);

    let direction = style.direction();
    let contain = style.contain();
    let containing_block_claims = style.is_containing_block();
    let aspect_ratio = style.aspect_ratio();

    let padding = style.padding().resolve_or_zero(parent_size.width, calc);
    let border = style.border().resolve_or_zero(parent_size.width, calc);
    let padding_border = padding + border;
    let padding_border_size = padding_border.sum_axes();
    let box_sizing_adjustment = if style.box_sizing() == BoxSizing::ContentBox {
        padding_border_size
    } else {
        Size::ZERO
    };

    let min_size = style
        .min_size()
        .maybe_resolve(parent_size, calc)
        .maybe_apply_aspect_ratio(aspect_ratio)
        .maybe_add(box_sizing_adjustment);
    let max_size = style
        .max_size()
        .maybe_resolve(parent_size, calc)
        .maybe_apply_aspect_ratio(aspect_ratio)
        .maybe_add(box_sizing_adjustment);
    let preferred_size = if inputs.sizing_mode == SizingMode::InherentSize {
        style
            .size()
            .maybe_resolve(parent_size, calc)
            .maybe_apply_aspect_ratio(aspect_ratio)
            .maybe_add(box_sizing_adjustment)
    } else {
        Size::NONE
    };

    let overflow = style.overflow();
    let is_scroll_container = overflow.x.is_scroll_container() || overflow.y.is_scroll_container();
    let scrollbar_gutter = overflow.transpose().map(|ov| match ov {
        Overflow::Scroll => style.scrollbar_width(),
        _ => 0.0,
    });
    let mut content_box_inset = padding_border;
    content_box_inset.bottom += scrollbar_gutter.y;
    match direction {
        Direction::Ltr => content_box_inset.right += scrollbar_gutter.x,
        Direction::Rtl => content_box_inset.left += scrollbar_gutter.x,
    }

    let align_content = style.grid_align_content(AbstractAxis::Block);
    let justify_content = style.grid_align_content(AbstractAxis::Inline);
    let align_items = style.align_items();
    let justify_items = style.justify_items();

    let constrained_available_space = known_dimensions
        .or(preferred_size)
        .map(|s| s.map(AvailableSpace::Definite))
        .unwrap_or(available_space)
        .maybe_clamp(min_size, max_size)
        .maybe_max(padding_border_size);

    let available_grid_space = Size {
        width: constrained_available_space
            .width
            .map_definite_value(|s| s - content_box_inset.horizontal_axis_sum()),
        height: constrained_available_space
            .height
            .map_definite_value(|s| s - content_box_inset.vertical_axis_sum()),
    };

    let outer_node_size = known_dimensions
        .or(preferred_size)
        .maybe_clamp(min_size, max_size)
        .maybe_max(padding_border_size);

    let inner_min_size = min_size.maybe_sub(content_box_inset.sum_axes());
    let inner_max_size = max_size.maybe_sub(content_box_inset.sum_axes());
    let inner_node_size = Size {
        width: outer_node_size
            .width
            .map(|s| s - content_box_inset.horizontal_axis_sum()),
        height: outer_node_size
            .height
            .map(|s| s - content_box_inset.vertical_axis_sum()),
    };

    GridContainerConstants {
        direction,
        contain,
        containing_block_claims,
        padding,
        border,
        padding_border_size,
        min_size,
        max_size,
        preferred_size,
        scrollbar_gutter,
        is_scroll_container,
        content_box_inset,
        align_content,
        justify_content,
        align_items,
        justify_items,
        available_grid_space,
        outer_node_size,
        inner_min_size,
        inner_max_size,
        inner_node_size,
    }
}

#[inline]
fn track_definite_value(
    tf: TrackSizingFunction,
    parent_size: Option<f32>,
    calc: &impl Fn(CalcHandle, f32) -> f32,
) -> f32 {
    let max_size = tf.max.definite_value(parent_size, calc);
    let min_size = tf.min.definite_value(parent_size, calc);
    max_size
        .map(|mx| mx.maybe_max(min_size))
        .or(min_size)
        .unwrap_or(0.0)
}

/// Computes `(auto_repetition_count, explicit_track_count)` on `axis` (exact Taffy 0.17.0 parity).
pub(super) fn compute_explicit_grid_size_in_axis(
    style: &StyleView<'_>,
    auto_fit_container_size: Option<f32>,
    auto_fit_strategy: AutoRepeatStrategy,
    calc: impl Fn(CalcHandle, f32) -> f32,
    axis: AbsoluteAxis,
) -> (u16, u16) {
    let Some(template) = style.grid_template_tracks(axis) else {
        return (0, 0);
    };
    if template.len() == 0 {
        return (0, 0);
    }
    let has_zero_repeat = template.clone().any(|def| match def {
        GenericGridTemplateComponent::Single(_) => false,
        GenericGridTemplateComponent::Repeat(r) => r.track_count() == 0,
    });
    if has_zero_repeat {
        return (0, 0);
    }

    let non_auto_count = template
        .clone()
        .fold(0u32, |acc, def| {
            let add = match def {
                GenericGridTemplateComponent::Single(_) => 1u32,
                GenericGridTemplateComponent::Repeat(r) => match r.count() {
                    RepetitionCount::Count(c) => (c as u32) * (r.track_count() as u32),
                    RepetitionCount::AutoFit | RepetitionCount::AutoFill => 0,
                },
            };
            acc.saturating_add(add)
        })
        .min(MAX_GRID_TRACKS as u32) as u16;

    let auto_rep_defs = template.clone().filter(|d| d.is_auto_repetition()).count();
    let all_fixed = template.clone().all(|def| match def {
        GenericGridTemplateComponent::Single(tf) => tf.has_fixed_component(),
        GenericGridTemplateComponent::Repeat(r) => r.tracks().all(|tf| tf.has_fixed_component()),
    });
    if auto_rep_defs > 1 || (auto_rep_defs == 1 && !all_fixed) {
        return (0, 0);
    }
    if auto_rep_defs == 0 {
        return (0, non_auto_count);
    }

    let mut insertion_point = 0u32;
    let rep_def = template
        .clone()
        .find_map(|def| match def {
            GenericGridTemplateComponent::Single(_) => {
                insertion_point = insertion_point.saturating_add(1);
                None
            }
            GenericGridTemplateComponent::Repeat(r) => match r.count() {
                RepetitionCount::Count(c) => {
                    insertion_point =
                        insertion_point.saturating_add((c as u32) * (r.track_count() as u32));
                    None
                }
                RepetitionCount::AutoFit | RepetitionCount::AutoFill => Some(r),
            },
        })
        .expect("auto_rep_defs == 1");
    let rep_track_count = rep_def.tracks().len().min(u16::MAX as usize) as u16;

    let num_reps: u32 = match auto_fit_container_size {
        None => 1,
        Some(inner_size) => {
            let psize = Some(inner_size);
            let non_rep_used: f32 = template
                .clone()
                .map(|def| match def {
                    GenericGridTemplateComponent::Single(tf) => {
                        track_definite_value(tf, psize, &calc)
                    }
                    GenericGridTemplateComponent::Repeat(r) => match r.count() {
                        RepetitionCount::Count(c) => {
                            let s: f32 = r
                                .tracks()
                                .map(|tf| track_definite_value(tf, psize, &calc))
                                .sum();
                            s * (c as f32)
                        }
                        RepetitionCount::AutoFit | RepetitionCount::AutoFill => 0.0,
                    },
                })
                .sum();
            let gap_size = style.gap().get_abs(axis).resolve_or_zero(psize, &calc);
            let per_rep_tracks: f32 = rep_def
                .tracks()
                .map(|tf| track_definite_value(tf, psize, &calc))
                .sum();
            let first_rep_used = non_rep_used
                + per_rep_tracks
                + ((non_auto_count as u32 + rep_track_count as u32).saturating_sub(1) as f32
                    * gap_size);
            if first_rep_used > inner_size {
                1
            } else {
                let per_rep_used = (per_rep_tracks + (rep_track_count as f32) * gap_size).max(1.0);
                let fit = (inner_size - first_rep_used) / per_rep_used;
                match auto_fit_strategy {
                    AutoRepeatStrategy::MaxRepetitionsThatDoNotOverflow => {
                        (fit.floor() as u32).saturating_add(1)
                    }
                    AutoRepeatStrategy::MinRepetitionsThatDoOverflow => {
                        (fit.ceil() as u32).saturating_add(1)
                    }
                }
            }
        }
    };

    let remaining = (MAX_GRID_TRACKS as u32).saturating_sub(insertion_point);
    let clamped_reps = if remaining == 0 {
        0
    } else {
        let max_reps = remaining.div_ceil(rep_track_count as u32);
        num_reps.clamp(1, max_reps) as u16
    };
    let explicit = (non_auto_count as u32 + (rep_track_count as u32) * (clamped_reps as u32))
        .min(MAX_GRID_TRACKS as u32) as u16;
    (clamped_reps, explicit)
}

#[inline]
fn push_implicit_tracks(
    tracks: &mut Vec<SubTrack>,
    count: u16,
    mut auto_iter: impl Iterator<Item = TrackSizingFunction>,
    gap: LengthPercentage,
) {
    for _ in 0..count {
        let tf = auto_iter.next().unwrap_or(TrackSizingFunction::AUTO);
        tracks.push(SubTrack::track(tf.min_sizing_function(), tf.max_sizing_function()));
        tracks.push(SubTrack::gutter(gap));
    }
}

/// Appends explicit, implicit, and gutter [`SubTrack`]s for `axis` into `tracks`, returning the
/// slice range `start..end` (reusing `tracks`'s existing allocation).
pub(super) fn initialize_grid_tracks(
    tracks: &mut Vec<SubTrack>,
    counts: TrackCounts,
    style: &StyleView<'_>,
    axis: AbsoluteAxis,
    auto_rep_count: u16,
    track_has_items: impl Fn(usize) -> bool,
) -> Range<usize> {
    let start = tracks.len();
    let template = style.grid_template_tracks(axis);
    let auto_tracks = match axis {
        AbsoluteAxis::Horizontal => style.grid_auto_columns(),
        AbsoluteAxis::Vertical => style.grid_auto_rows(),
    };
    let gap = style.gap().get_abs(axis);

    tracks.reserve((counts.len() * 2) + 1);
    tracks.push(SubTrack::gutter(gap));

    let auto_len = auto_tracks.len();
    if counts.negative_implicit > 0 {
        if auto_len == 0 {
            push_implicit_tracks(
                tracks,
                counts.negative_implicit,
                core::iter::repeat(TrackSizingFunction::AUTO),
                gap,
            );
        } else {
            let offset = auto_len - (counts.negative_implicit as usize % auto_len);
            push_implicit_tracks(
                tracks,
                counts.negative_implicit,
                auto_tracks.clone().cycle().skip(offset),
                gap,
            );
        }
    }

    let mut cur_track = counts.negative_implicit as usize;
    let explicit_limit = (counts.negative_implicit + counts.explicit) as usize;
    if counts.explicit > 0
        && let Some(template) = template
    {
        for comp in template {
            match comp {
                GenericGridTemplateComponent::Single(tf) => {
                    if cur_track < explicit_limit {
                        tracks.push(SubTrack::track(
                            tf.min_sizing_function(),
                            tf.max_sizing_function(),
                        ));
                        tracks.push(SubTrack::gutter(gap));
                        cur_track += 1;
                    }
                }
                GenericGridTemplateComponent::Repeat(rep) => match rep.count() {
                    RepetitionCount::Count(c) => {
                        let rep_count = (rep.track_count() as usize * c as usize)
                            .min(explicit_limit.saturating_sub(cur_track));
                        for tf in rep.tracks().cycle().take(rep_count) {
                            tracks.push(SubTrack::track(
                                tf.min_sizing_function(),
                                tf.max_sizing_function(),
                            ));
                            tracks.push(SubTrack::gutter(gap));
                            cur_track += 1;
                        }
                    }
                    RepetitionCount::AutoFit | RepetitionCount::AutoFill => {
                        let rep_count = (rep.track_count() as usize * auto_rep_count as usize)
                            .min(explicit_limit.saturating_sub(cur_track));
                        for tf in rep.tracks().cycle().take(rep_count) {
                            let mut tr =
                                SubTrack::track(tf.min_sizing_function(), tf.max_sizing_function());
                            let mut gu = SubTrack::gutter(gap);
                            if rep.count() == RepetitionCount::AutoFit && !track_has_items(cur_track)
                            {
                                tr.collapse();
                                gu.collapse();
                            }
                            tracks.push(tr);
                            tracks.push(gu);
                            cur_track += 1;
                        }
                        if rep.count() == RepetitionCount::AutoFit && cur_track == counts.len() {
                            for prev in tracks[start..].iter_mut().rev() {
                                if prev.kind == TrackKind::Track && !prev.is_collapsed {
                                    break;
                                }
                                prev.collapse();
                            }
                        }
                    }
                },
            }
        }
    }

    let extra_explicit = (counts.negative_implicit + counts.explicit)
        .saturating_sub(cur_track as u16);
    let pos_count = counts.positive_implicit + extra_explicit;
    if auto_len == 0 {
        push_implicit_tracks(tracks, pos_count, core::iter::repeat(TrackSizingFunction::AUTO), gap);
    } else {
        push_implicit_tracks(tracks, pos_count, auto_tracks.cycle(), gap);
    }

    let end = tracks.len();
    if end > start {
        tracks[start].collapse();
        tracks[end - 1].collapse();
    }
    start..end
}
