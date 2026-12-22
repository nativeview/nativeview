//! Main-axis Flexbox steps (Steps 3, 5b, and 6) over a slice of `FlexScratch::items`.

use taffy::geometry::Size;
use taffy::style::{AlignSelf, AvailableSpace};
use taffy::style_helpers::{TaffyMaxContent, TaffyMinContent};
use taffy::tree::SizingMode;
use taffy::util::MaybeMath;

use super::super::view::LayoutView;
use super::helpers::{
    FlexDirExt, FlexRectExt, FlexRectSumExt, FlexSizeExt, measure_child_axis,
    overflow_auto_min_main, sum_axis_gaps,
};
use super::{Algo1D, FlexItem1D};

/// Step 3: Determine flex base size, resolved minimum main size, and hypothetical main size.
pub(super) fn determine_flex_base_size(
    tree: &mut LayoutView<'_>,
    c: &Algo1D,
    available_space: Size<AvailableSpace>,
    base: usize,
    count: usize,
) {
    let dir = c.dir;
    let cross_axis_parent_size = c.node_inner_size.cross_val(dir);
    let child_parent_size = Size::NONE.with_cross_val(dir, cross_axis_parent_size);

    for idx in base..base + count {
        let item = tree.flex_scratch.items[idx];
        let child_min_cross = item.min_size.cross_val(dir);
        let child_max_cross = item.max_size.cross_val(dir);

        let cross_axis_available_space: AvailableSpace = match available_space.cross_val(dir) {
            AvailableSpace::Definite(val) => AvailableSpace::Definite(
                (cross_axis_parent_size.unwrap_or(val) - item.margin.cross_sum(dir))
                    .max(0.0)
                    .maybe_clamp(child_min_cross, child_max_cross),
            ),
            AvailableSpace::MinContent => match child_min_cross {
                Some(min) => AvailableSpace::Definite(min),
                None => AvailableSpace::MinContent,
            },
            AvailableSpace::MaxContent => match child_max_cross {
                Some(max) => AvailableSpace::Definite(max),
                None => AvailableSpace::MaxContent,
            },
        };

        let child_known_dimensions = {
            let mut ckd = item.size.with_main_val(dir, None);
            ckd.set_cross_val(
                dir,
                ckd.cross_val(dir)
                    .maybe_clamp(child_min_cross, child_max_cross),
            );
            if item.align_self == AlignSelf::STRETCH
                && !item.margin_is_auto.cross_start_val(dir)
                && !item.margin_is_auto.cross_end_val(dir)
                && ckd.cross_val(dir).is_none()
            {
                ckd.set_cross_val(dir, cross_axis_available_space.into_option());
            }
            ckd
        };

        let (flex_basis_raw, flex_basis_is_definite) = if let Some(fb) = item
            .flex_basis_resolved
            .or(item.size.main_val(dir).filter(|_| item.flex_basis_is_auto))
        {
            (fb, true)
        } else {
            let child_available_space = Size::MAX_CONTENT
                .with_main_val(
                    dir,
                    if available_space.main_val(dir) == AvailableSpace::MinContent {
                        AvailableSpace::MinContent
                    } else {
                        AvailableSpace::MaxContent
                    },
                )
                .with_cross_val(dir, cross_axis_available_space);
            let measured = measure_child_axis(
                tree,
                item.node,
                child_known_dimensions,
                child_parent_size,
                child_available_space,
                SizingMode::ContentSize,
                dir.main_abs_axis(),
            );
            (measured, false)
        };

        let pb_main = item.padding.main_sum(dir) + item.border.main_sum(dir);
        let flex_basis = flex_basis_raw.max(pb_main);
        let inner_flex_basis = flex_basis - pb_main;

        let style_min_main_size = item
            .min_size
            .main_val(dir)
            .or(overflow_auto_min_main(item.overflow, dir));
        let resolved_minimum_main_size = match style_min_main_size {
            Some(v) => v,
            None => {
                let child_available_space =
                    Size::MIN_CONTENT.with_cross_val(dir, cross_axis_available_space);
                let min_content_main_size = measure_child_axis(
                    tree,
                    item.node,
                    child_known_dimensions,
                    child_parent_size,
                    child_available_space,
                    SizingMode::ContentSize,
                    dir.main_abs_axis(),
                );
                min_content_main_size
                    .maybe_min(item.size.main_val(dir))
                    .maybe_min(item.max_size.main_val(dir))
                    .max(pb_main)
            }
        };

        let hypothetical_inner_min_main = resolved_minimum_main_size
            .maybe_max(item.min_size.main_val(dir))
            .max(pb_main);
        let hypothetical_inner_main = flex_basis
            .maybe_clamp(Some(hypothetical_inner_min_main), item.max_size.main_val(dir));
        let hypothetical_outer_main = hypothetical_inner_main + item.margin.main_sum(dir);

        let slot = &mut tree.flex_scratch.items[idx];
        slot.flex_basis_is_definite = flex_basis_is_definite;
        slot.flex_basis = flex_basis;
        slot.inner_flex_basis = inner_flex_basis;
        slot.resolved_minimum_main_size = resolved_minimum_main_size;
        slot.hypothetical_inner_size
            .set_main_val(dir, hypothetical_inner_main);
        slot.hypothetical_outer_size
            .set_main_val(dir, hypothetical_outer_main);
    }
}

/// Step 5b: Determine container's main size when not already definite.
pub(super) fn determine_container_main_size(
    tree: &mut LayoutView<'_>,
    available_space: Size<AvailableSpace>,
    base: usize,
    count: usize,
    c: &mut Algo1D,
) {
    let dir = c.dir;
    let main_content_box_inset = c.content_box_inset.main_sum(dir);

    let outer_main_size: f32 = c.node_outer_size.main_val(dir).unwrap_or_else(|| {
        match available_space.main_val(dir) {
            AvailableSpace::Definite(_) => {
                let main_axis_gap = c.gap.main_val(dir);
                let line_main_axis_gap = sum_axis_gaps(main_axis_gap, count);
                let total_target_size: f32 = tree.flex_scratch.items[base..base + count]
                    .iter()
                    .map(|child| {
                        let pb = (child.padding + child.border).main_sum(dir);
                        (child.flex_basis.maybe_max(child.min_size.main_val(dir))
                            + child.margin.main_sum(dir))
                        .max(pb)
                    })
                    .sum();
                total_target_size + line_main_axis_gap + main_content_box_inset
            }
            AvailableSpace::MinContent | AvailableSpace::MaxContent => {
                let cross_axis_parent_size = c.node_inner_size.cross_val(dir);
                for idx in base..base + count {
                    let item = tree.flex_scratch.items[idx];
                    let style_min = item.min_size.main_val(dir);
                    let margin_sum = item.margin.main_sum(dir);
                    let style_preferred = item.size.main_val(dir);
                    let style_max = item.max_size.main_val(dir);

                    let clamping_basis = if c.is_row {
                        Some(item.flex_basis).maybe_max(style_preferred)
                    } else {
                        Some(item.flex_basis)
                    };
                    let flex_basis_min = clamping_basis.filter(|_| item.flex_shrink == 0.0);
                    let flex_basis_max = clamping_basis.filter(|_| item.flex_grow == 0.0);

                    let min_main_size = style_min
                        .maybe_max(flex_basis_min)
                        .or(flex_basis_min)
                        .unwrap_or(item.resolved_minimum_main_size)
                        .max(item.resolved_minimum_main_size);
                    let max_main_size = style_max
                        .maybe_min(flex_basis_max)
                        .or(flex_basis_max)
                        .unwrap_or(f32::INFINITY);

                    let content_contribution = match (min_main_size, style_preferred, max_main_size)
                    {
                        (min, Some(pref), max) if max <= min || max <= pref => {
                            pref.min(max).max(min) + margin_sum
                        }
                        (min, _, max) if max <= min => min + margin_sum,
                        _ if item.is_scroll_container() => item.flex_basis + margin_sum,
                        (_, Some(pref), _) => {
                            let item_pb_main =
                                item.padding.main_sum(dir) + item.border.main_sum(dir);
                            let inner_main_size = pref.max(item_pb_main);
                            if c.is_row {
                                (inner_main_size + margin_sum).maybe_clamp(style_min, style_max)
                            } else {
                                (inner_main_size.max(item.flex_basis) + margin_sum)
                                    .maybe_clamp(style_min, style_max)
                            }
                        }
                        _ => {
                            let child_min_cross = item.min_size.cross_val(dir);
                            let child_max_cross = item.max_size.cross_val(dir);
                            let cross_axis_available_space = available_space
                                .cross_val(dir)
                                .map_definite_value(|val| {
                                    (cross_axis_parent_size.unwrap_or(val)
                                        - item.margin.cross_sum(dir))
                                    .max(0.0)
                                })
                                .maybe_clamp(child_min_cross, child_max_cross);
                            let child_available_space =
                                available_space.with_cross_val(dir, cross_axis_available_space);
                            let child_known_dimensions = {
                                let mut ckd = item.size.with_main_val(dir, None);
                                ckd.set_cross_val(
                                    dir,
                                    ckd.cross_val(dir)
                                        .maybe_clamp(child_min_cross, child_max_cross),
                                );
                                if item.align_self == AlignSelf::STRETCH
                                    && ckd.cross_val(dir).is_none()
                                {
                                    ckd.set_cross_val(dir, cross_axis_available_space.into_option());
                                }
                                ckd
                            };
                            let inner_main_size = measure_child_axis(
                                tree,
                                item.node,
                                child_known_dimensions,
                                c.node_inner_size,
                                child_available_space,
                                SizingMode::ContentSize,
                                dir.main_abs_axis(),
                            );
                            if c.is_row {
                                (inner_main_size + margin_sum).maybe_clamp(style_min, style_max)
                            } else {
                                (inner_main_size.max(item.flex_basis) + margin_sum)
                                    .maybe_clamp(style_min, style_max)
                            }
                        }
                    };
                    let diff = content_contribution - margin_sum - item.flex_basis;
                    let fraction = if diff > 0.0 {
                        diff / 1.0f32.max(item.flex_grow)
                    } else if diff < 0.0 {
                        let scaled_shrink_factor =
                            1.0f32.max(item.flex_shrink) * item.inner_flex_basis;
                        diff / scaled_shrink_factor
                    } else {
                        0.0
                    };
                    tree.flex_scratch.items[idx].content_flex_fraction = fraction;
                }

                let item_main_size_sum: f32 = tree.flex_scratch.items[base..base + count]
                    .iter()
                    .map(|item| {
                        let flex_fraction = item.content_flex_fraction;
                        let flex_contribution = if flex_fraction > 0.0 {
                            if item.flex_grow == 0.0 {
                                0.0
                            } else {
                                1.0f32.max(item.flex_grow) * flex_fraction
                            }
                        } else if flex_fraction < 0.0 {
                            let scaled_shrink_factor =
                                1.0f32.max(item.flex_shrink) * item.inner_flex_basis;
                            if scaled_shrink_factor == 0.0 {
                                0.0
                            } else {
                                scaled_shrink_factor * flex_fraction
                            }
                        } else {
                            0.0
                        };
                        // CSS Flexbox §9.9.1 step 4: clamp by max main size floored by min main size.
                        (item.flex_basis + flex_contribution)
                            .maybe_clamp(
                                Some(item.resolved_minimum_main_size),
                                item.max_size.main_val(dir),
                            )
                            + item.margin.main_sum(dir)
                    })
                    .sum();
                let gap_sum = sum_axis_gaps(c.gap.main_val(dir), count);
                (item_main_size_sum + gap_sum).max(0.0) + main_content_box_inset
            }
        }
    });

    let outer_main_size = outer_main_size
        .maybe_clamp(c.min_size.main_val(dir), c.max_size.main_val(dir))
        .max(main_content_box_inset);
    let inner_main_size = (outer_main_size - main_content_box_inset).max(0.0);
    c.container_size.set_main_val(dir, outer_main_size);
    c.inner_container_size.set_main_val(dir, inner_main_size);
    c.node_inner_size.set_main_val(dir, Some(inner_main_size));
}

/// Step 6: Resolve flexible lengths (exact CSS Flexbox §9.7 / Taffy 0.17.0 freeze loop).
#[inline]
pub(super) fn resolve_flexible_lengths(items: &mut [FlexItem1D], c: &Algo1D) {
    let dir = c.dir;
    let total_main_axis_gap = sum_axis_gaps(c.gap.main_val(dir), items.len());

    let total_hypothetical_outer_main_size: f32 = items
        .iter()
        .map(|child| child.hypothetical_outer_size.main_val(dir))
        .sum();
    let used_flex_factor = total_main_axis_gap + total_hypothetical_outer_main_size;
    let node_inner_main = c.node_inner_size.main_val(dir);
    let target_inner = node_inner_main.unwrap_or(0.0);
    let growing = used_flex_factor < target_inner;
    let shrinking = used_flex_factor > target_inner;
    let exactly_sized = !growing & !shrinking;

    for child in items.iter_mut() {
        let inner_target_size = child.hypothetical_inner_size.main_val(dir);
        child.target_size.set_main_val(dir, inner_target_size);

        if exactly_sized
            || (child.flex_grow == 0.0 && child.flex_shrink == 0.0)
            || (growing && child.flex_basis > inner_target_size)
            || (shrinking && child.flex_basis < inner_target_size)
        {
            child.frozen = true;
            let outer_target_size = inner_target_size + child.margin.main_sum(dir);
            child.outer_target_size.set_main_val(dir, outer_target_size);
        }
    }

    if exactly_sized {
        return;
    }

    let used_space: f32 = total_main_axis_gap
        + items
            .iter()
            .map(|child| {
                if child.frozen {
                    child.outer_target_size.main_val(dir)
                } else {
                    child.flex_basis + child.margin.main_sum(dir)
                }
            })
            .sum::<f32>();

    let initial_free_space = node_inner_main.maybe_sub(used_space).unwrap_or(0.0);

    loop {
        let mut all_frozen = true;
        let mut items_space: f32 = 0.0;
        let mut sum_flex_grow: f32 = 0.0;
        let mut sum_flex_shrink: f32 = 0.0;
        for child in items.iter() {
            if child.frozen {
                items_space += child.outer_target_size.main_val(dir);
            } else {
                all_frozen = false;
                items_space += child.flex_basis + child.margin.main_sum(dir);
                sum_flex_grow += child.flex_grow;
                sum_flex_shrink += child.flex_shrink;
            }
        }
        if all_frozen {
            break;
        }

        let used_space = total_main_axis_gap + items_space;
        let free_space = if growing && sum_flex_grow < 1.0 {
            (initial_free_space * sum_flex_grow)
                .maybe_min(node_inner_main.maybe_sub(used_space))
        } else if shrinking && sum_flex_shrink < 1.0 {
            (initial_free_space * sum_flex_shrink)
                .maybe_max(node_inner_main.maybe_sub(used_space))
        } else {
            node_inner_main
                .maybe_sub(used_space)
                .unwrap_or(used_flex_factor - used_space)
        };

        if free_space.is_normal() {
            if growing && sum_flex_grow > 0.0 {
                for child in items.iter_mut().filter(|child| !child.frozen) {
                    child.target_size.set_main_val(
                        dir,
                        child.flex_basis + free_space * (child.flex_grow / sum_flex_grow),
                    );
                }
            } else if shrinking && sum_flex_shrink > 0.0 {
                let sum_scaled_shrink_factor: f32 = items
                    .iter()
                    .filter(|child| !child.frozen)
                    .map(|child| child.inner_flex_basis * child.flex_shrink)
                    .sum();
                if sum_scaled_shrink_factor > 0.0 {
                    for child in items.iter_mut().filter(|child| !child.frozen) {
                        let scaled_shrink_factor = child.inner_flex_basis * child.flex_shrink;
                        child.target_size.set_main_val(
                            dir,
                            child.flex_basis
                                + free_space * (scaled_shrink_factor / sum_scaled_shrink_factor),
                        );
                    }
                }
            }
        }

        let mut total_violation: f32 = 0.0;
        for child in items.iter_mut().filter(|child| !child.frozen) {
            let resolved_min_main: Option<f32> = Some(child.resolved_minimum_main_size);
            let max_main = child.max_size.main_val(dir);
            let raw = child.target_size.main_val(dir);
            let clamped = raw.maybe_clamp(resolved_min_main, max_main).max(0.0);
            child.violation = clamped - raw;
            child.target_size.set_main_val(dir, clamped);
            child
                .outer_target_size
                .set_main_val(dir, clamped + child.margin.main_sum(dir));
            total_violation += child.violation;
        }

        for child in items.iter_mut().filter(|child| !child.frozen) {
            child.frozen = if total_violation > 0.0 {
                child.violation > 0.0
            } else if total_violation < 0.0 {
                child.violation < 0.0
            } else {
                true
            };
        }
    }
}
