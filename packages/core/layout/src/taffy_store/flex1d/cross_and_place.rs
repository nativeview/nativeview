//! Cross-axis determination, alignment, and final document-order placement over `FlexScratch`.

use taffy::geometry::{Line, Point, Rect, Size};
use taffy::style::{AlignContent, AvailableSpace, BoxGenerationMode, CoreStyle};
use taffy::tree::{
    Layout, LayoutFlexboxContainer, LayoutInput, LayoutOutput, LayoutPartialTree, NodeId,
    OofCandidates, RequestedAxis, RunMode, SizingMode, TraversePartialTree,
};
use taffy::util::MaybeMath;

use super::super::view::LayoutView;
use super::helpers::{
    FlexDirExt, FlexRectExt, FlexRectSumExt, FlexSizeExt, OverflowContainer, align_item_cross,
    apply_alignment_fallback, child_first_baseline, compute_alignment_offset,
    compute_scrollable_overflow_contribution, sum_axis_gaps,
};
use super::marker::push_flex1d_oof_marker;
use super::{Algo1D, FlexItem1D};

/// Compute whether each of an item's known dimensions should be treated as definite.
///
/// A width is always definite (it is resolved before the item's contents are laid out). A height
/// is definite as the main size when the container's main size or the item's flex basis is
/// definite, and as the cross size only when the item is stretched or its cross size style resolved
/// (a content-based cross height is indefinite), mirroring Taffy 0.17.0.
#[inline]
fn item_known_dimension_definiteness(c: &Algo1D, item: &FlexItem1D) -> Size<bool> {
    let height = if c.is_row {
        item.is_stretched(c.dir) || item.size.cross_val(c.dir).is_some()
    } else {
        c.has_definite_main_size || item.flex_basis_is_definite
    };
    Size {
        width: true,
        height,
    }
}

/// Step 7: Determine the hypothetical cross size of each item.
pub(super) fn determine_hypothetical_cross_size(
    tree: &mut LayoutView<'_>,
    c: &Algo1D,
    node_size: Size<Option<f32>>,
    available_space: Size<AvailableSpace>,
    base: usize,
    count: usize,
) {
    let dir = c.dir;
    let line_cross_size_is_known = node_size.cross_val(dir).is_some();

    for idx in base..base + count {
        let item = tree.flex_scratch.items[idx];
        if line_cross_size_is_known && item.is_stretched(dir) {
            continue;
        }

        let pb_cross = (item.padding + item.border).cross_sum(dir);
        let child_available_main: AvailableSpace =
            (c.container_size.main_val(dir) - item.margin.main_sum(dir))
                .max(0.0)
                .into();
        let min_cross = item.min_size.cross_val(dir);
        let max_cross = item.max_size.cross_val(dir);

        let child_cross = item
            .size
            .cross_val(dir)
            .maybe_clamp(min_cross, max_cross)
            .maybe_max(pb_cross);

        let child_available_cross = available_space
            .cross_val(dir)
            .map_definite_value(|val| (val - item.margin.cross_sum(dir)).max(0.0))
            .maybe_clamp(min_cross, max_cross)
            .maybe_max(pb_cross);

        let child_inner_cross = child_cross.unwrap_or_else(|| {
            tree.compute_child_layout(
                item.node,
                LayoutInput {
                    run_mode: RunMode::ComputeSize,
                    sizing_mode: SizingMode::ContentSize,
                    axis: dir.cross_abs_axis().into(),
                    known_dimensions: Size {
                        width: if c.is_row {
                            Some(item.target_size.width)
                        } else {
                            child_cross
                        },
                        height: if c.is_row {
                            child_cross
                        } else {
                            Some(item.target_size.height)
                        },
                    },
                    known_dimensions_are_definite: item_known_dimension_definiteness(c, &item),
                    parent_size: c.node_inner_size,
                    available_space: Size {
                        width: if c.is_row {
                            child_available_main
                        } else {
                            child_available_cross
                        },
                        height: if c.is_row {
                            child_available_cross
                        } else {
                            child_available_main
                        },
                    },
                    vertical_margins_are_collapsible: Line::FALSE,
                },
            )
            .size
            .get_abs(dir.cross_abs_axis())
            .maybe_clamp(min_cross, max_cross)
            .max(pb_cross)
        });

        let child_outer_cross = child_inner_cross + item.margin.cross_sum(dir);
        let slot = &mut tree.flex_scratch.items[idx];
        slot.hypothetical_inner_size
            .set_cross_val(dir, child_inner_cross);
        slot.hypothetical_outer_size
            .set_cross_val(dir, child_outer_cross);
    }
}

/// Steps 8–16: Single-line cross size, `align-content: stretch`, item used cross size, main-axis
/// alignment + auto margins, cross-axis alignment + auto margins, and container cross size.
/// Returns `(line_cross_size, line_offset_cross)`.
#[inline]
pub(super) fn resolve_cross_and_alignment(
    items: &mut [FlexItem1D],
    node_size: Size<Option<f32>>,
    c: &mut Algo1D,
) -> (f32, f32) {
    let dir = c.dir;
    let cross_pb = c.content_box_inset.cross_sum(dir);
    let min_cross = c.min_size.cross_val(dir);
    let max_cross = c.max_size.cross_val(dir);

    let mut line_cross_size = if let Some(known_cross) = node_size.cross_val(dir) {
        Some(known_cross)
            .maybe_clamp(min_cross, max_cross)
            .maybe_sub(cross_pb)
            .maybe_max(0.0)
            .unwrap_or(0.0)
    } else {
        items
            .iter()
            .map(|child| child.hypothetical_outer_size.cross_val(dir))
            .fold(0.0f32, f32::max)
            .maybe_clamp(min_cross.maybe_sub(cross_pb), max_cross.maybe_sub(cross_pb))
    };

    if c.align_content == AlignContent::STRETCH {
        let container_min_inner_cross = node_size
            .cross_val(dir)
            .or(min_cross)
            .maybe_clamp(min_cross, max_cross)
            .maybe_sub(cross_pb)
            .maybe_max(0.0)
            .unwrap_or(0.0);
        if line_cross_size < container_min_inner_cross {
            let remaining = container_min_inner_cross - line_cross_size;
            line_cross_size += remaining;
        }
    }

    for child in items.iter_mut() {
        let used_cross = if child.is_stretched(dir) {
            (line_cross_size - child.margin.cross_sum(dir))
                .max(0.0)
                .maybe_clamp(child.min_size.cross_val(dir), child.stretch_max_cross)
        } else {
            child.hypothetical_inner_size.cross_val(dir)
        };
        child.target_size.set_cross_val(dir, used_cross);
        child
            .outer_target_size
            .set_cross_val(dir, used_cross + child.margin.cross_sum(dir));
    }

    let num_items = items.len();
    let total_main_axis_gap = sum_axis_gaps(c.gap.main_val(dir), num_items);
    let used_main: f32 = total_main_axis_gap
        + items
            .iter()
            .map(|child| child.outer_target_size.main_val(dir))
            .sum::<f32>();
    let mut main_free_space = c.inner_container_size.main_val(dir) - used_main;
    let mut num_auto_margins = 0usize;
    for child in items.iter() {
        if child.margin_is_auto.main_start_val(dir) {
            num_auto_margins += 1;
        }
        if child.margin_is_auto.main_end_val(dir) {
            num_auto_margins += 1;
        }
    }
    if main_free_space > 0.0 && num_auto_margins > 0 {
        let margin = main_free_space / num_auto_margins as f32;
        for child in items.iter_mut() {
            if child.margin_is_auto.main_start_val(dir) {
                if c.is_row {
                    child.margin.left = margin;
                } else {
                    child.margin.top = margin;
                }
            }
            if child.margin_is_auto.main_end_val(dir) {
                if c.is_row {
                    child.margin.right = margin;
                } else {
                    child.margin.bottom = margin;
                }
            }
        }
        main_free_space = 0.0;
    }
    let gap_main = c.gap.main_val(dir);
    let justify_mode = apply_alignment_fallback(main_free_space, num_items, c.justify_content);
    for (i, child) in items.iter_mut().enumerate() {
        child.offset_main =
            compute_alignment_offset(main_free_space, num_items, gap_main, justify_mode, i == 0);
    }

    for child in items.iter_mut() {
        let free_space = line_cross_size - child.outer_target_size.cross_val(dir);
        let auto_start = child.margin_is_auto.cross_start_val(dir);
        let auto_end = child.margin_is_auto.cross_end_val(dir);
        if auto_start && auto_end {
            if c.is_row {
                child.margin.top = free_space / 2.0;
                child.margin.bottom = free_space / 2.0;
            } else {
                child.margin.left = free_space / 2.0;
                child.margin.right = free_space / 2.0;
            }
        } else if auto_start {
            if c.is_row {
                child.margin.top = free_space;
            } else {
                child.margin.left = free_space;
            }
        } else if auto_end {
            if c.is_row {
                child.margin.bottom = free_space;
            } else {
                child.margin.right = free_space;
            }
        } else {
            child.offset_cross =
                align_item_cross(child.align_self, free_space, c.is_column, c.layout_direction);
        }
    }

    let outer_cross = node_size
        .cross_val(dir)
        .unwrap_or(line_cross_size + cross_pb)
        .maybe_clamp(min_cross, max_cross)
        .max(cross_pb);
    let inner_cross = (outer_cross - cross_pb).max(0.0);
    c.container_size.set_cross_val(dir, outer_cross);
    c.inner_container_size.set_cross_val(dir, inner_cross);

    let line_free_cross = inner_cross - line_cross_size;
    let align_content_mode = apply_alignment_fallback(line_free_cross, 1, c.align_content);
    let line_offset_cross =
        compute_alignment_offset(line_free_cross, 1, c.gap.cross_val(dir), align_content_mode, true);

    (line_cross_size, line_offset_cross)
}

/// Final layout pass: lay out each in-flow child in document order, record unrounded boxes,
/// accumulate scrollable overflow, bubble any child OOF candidates (interleaved with direct
/// outside list-marker OOF children in document order), and compute first baseline.
#[allow(clippy::too_many_arguments)]
pub(super) fn final_layout_pass(
    tree: &mut LayoutView<'_>,
    node: NodeId,
    child_count: usize,
    has_oof_markers: bool,
    all_markers_simple: bool,
    c: &Algo1D,
    line_cross_size: f32,
    line_offset_cross: f32,
    base: usize,
    count: usize,
) -> (Rect<f32>, OofCandidates, Option<f32>, bool) {
    let dir = c.dir;
    let is_rtl = c.layout_direction.is_rtl();
    let is_rtl_row = c.is_row && is_rtl;
    let is_rtl_column = c.is_column && is_rtl;

    let overflow_container = OverflowContainer {
        parent_is_scroll_container: c.is_scroll_container,
        parent_size: c.container_size - c.border.sum_axes(),
        reversed: Point { x: is_rtl, y: false },
        padding: c.padding,
    };

    let mut total_offset_main = if is_rtl_row {
        c.container_size.width - c.content_box_inset.main_end_val(dir)
    } else {
        c.content_box_inset.main_start_val(dir)
    };
    let mut total_offset_cross = if is_rtl_column {
        c.container_size.width - c.content_box_inset.cross_end_val(dir)
    } else {
        c.content_box_inset.cross_start_val(dir)
    };
    if is_rtl_column {
        total_offset_cross -= line_offset_cross + line_cross_size;
    }
    let effective_line_offset_cross = if is_rtl_column { 0.0 } else { line_offset_cross };

    let mut overflow_rect = Rect::ZERO;
    let mut candidates = OofCandidates::new();
    let mut first_baseline: Option<f32> = None;
    let mut oof_cursor = 0usize;
    let flush_oof_markers = |tree: &LayoutView<'_>, until: usize, cursor: &mut usize, out: &mut OofCandidates| {
        while *cursor < until {
            let child = tree.get_child_id(node, *cursor);
            let is_oof = {
                let st = tree.get_flexbox_child_style(child);
                st.box_generation_mode() != BoxGenerationMode::None && st.position().is_out_of_flow()
            };
            if is_oof {
                push_flex1d_oof_marker(tree, child, *cursor as u32, c, out);
            }
            *cursor += 1;
        }
    };
    let mut defer_direct_markers = has_oof_markers && all_markers_simple;

    for idx in base..base + count {
        let item = tree.flex_scratch.items[idx];
        if has_oof_markers && !defer_direct_markers {
            flush_oof_markers(tree, item.order as usize, &mut oof_cursor, &mut candidates);
        }
        let known_def = item_known_dimension_definiteness(c, &item);
        let mut layout_output = tree.compute_child_layout(
            item.node,
            LayoutInput {
                run_mode: RunMode::PerformLayout,
                sizing_mode: SizingMode::ContentSize,
                axis: RequestedAxis::Both,
                known_dimensions: item.target_size.map(Some),
                known_dimensions_are_definite: known_def,
                parent_size: c.node_inner_size,
                available_space: (c.container_size - item.margin.sum_axes())
                    .map(|s| AvailableSpace::Definite(s.max(0.0))),
                vertical_margins_are_collapsible: Line::FALSE,
            },
        );
        let LayoutOutput {
            size,
            scrollable_overflow_rect,
            ..
        } = layout_output;

        let main_rel = item.relative_inset.main_val(dir);
        let cross_rel = item.relative_inset.cross_val(dir);
        let offset_main = if is_rtl_row {
            total_offset_main
                - item.offset_main
                - item.margin.main_end_val(dir)
                - main_rel
                - size.width
        } else {
            total_offset_main + item.offset_main + item.margin.main_start_val(dir) + main_rel
        };
        let offset_cross = total_offset_cross
            + item.offset_cross
            + effective_line_offset_cross
            + item.margin.cross_start_val(dir)
            + cross_rel;

        if idx == base {
            let inner_baseline =
                child_first_baseline(layout_output.baselines.first, size.height, item.overflow.y)
                    .unwrap_or(size.height);
            first_baseline = Some(if c.is_row {
                let baseline_offset_cross = total_offset_cross
                    + item.offset_cross
                    + effective_line_offset_cross
                    + item.margin.cross_start_val(dir);
                baseline_offset_cross + inner_baseline
            } else {
                let baseline_offset_main =
                    total_offset_main + item.offset_main + item.margin.main_start_val(dir);
                baseline_offset_main + inner_baseline
            });
        }

        let location = if c.is_row {
            Point {
                x: offset_main,
                y: offset_cross,
            }
        } else {
            Point {
                x: offset_cross,
                y: offset_main,
            }
        };

        tree.set_unrounded_layout(
            item.node,
            &Layout {
                order: item.order,
                size,
                scrollable_overflow_rect,
                scrollbar_size: Size::ZERO,
                location,
                padding: item.padding,
                border: item.border,
                margin: item.margin,
            },
        );

        if !layout_output.oof_candidates.is_empty() {
            if defer_direct_markers {
                defer_direct_markers = false;
                flush_oof_markers(tree, item.order as usize, &mut oof_cursor, &mut candidates);
            }
            layout_output.oof_candidates.translate(location);
            candidates.append(&mut layout_output.oof_candidates);
        }
        if has_oof_markers && !defer_direct_markers && oof_cursor == item.order as usize {
            oof_cursor += 1;
        }

        if is_rtl_row {
            total_offset_main -=
                item.offset_main + item.margin.main_sum(dir) + size.main_val(dir);
        } else {
            total_offset_main +=
                item.offset_main + item.margin.main_sum(dir) + size.main_val(dir);
        }

        let contribution_location = Point {
            x: location.x - c.padding_box_inset.left,
            y: location.y - c.padding_box_inset.top,
        };
        let contribution = compute_scrollable_overflow_contribution(
            contribution_location,
            size,
            scrollable_overflow_rect.rect(),
            item.border,
            item.overflow,
            item.contain,
            &overflow_container,
            item.margin,
        );
        overflow_rect = overflow_rect.union(contribution);
    }
    if has_oof_markers && !defer_direct_markers {
        flush_oof_markers(tree, child_count, &mut oof_cursor, &mut candidates);
    }

    if is_rtl {
        let client_width = (c.container_size.width - c.border.horizontal_axis_sum()).max(0.0);
        overflow_rect = overflow_rect.union(Rect {
            right: client_width,
            ..Rect::ZERO
        });
    }

    if c.is_scroll_container {
        let client_width = (c.container_size.width - c.border.horizontal_axis_sum()).max(0.0);
        overflow_rect = overflow_rect.union(Rect {
            left: if is_rtl {
                (client_width - (c.content_box_inset.left - c.border.left)).min(0.0)
            } else {
                0.0
            },
            right: if is_rtl {
                client_width
            } else {
                c.content_box_inset.right - c.border.right
            },
            top: 0.0,
            bottom: c.content_box_inset.bottom - c.border.bottom,
        });
    }

    (overflow_rect, candidates, first_baseline, defer_direct_markers)
}

#[cfg(test)]
mod list_marker_fast_path_tests {
    use nativeview_engine::Viewport;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        Accessibility, AriaRole, Direction, FlexDirection, GeneratedText, Layout, ListStyleType,
        TextContent, Typography,
    };

    use crate::TaffyStoreLayout;

    #[test]
    fn outside_marker_list_items_stay_on_flex1d_fast_path_with_taffy_parity() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let list = tx.create();
        tx.set_children(NodeId::ROOT, &[list]);
        tx.edit::<Accessibility>(list).role(Some(AriaRole::List)).ordered(true);
        tx.edit::<Typography>(list).list_style_type(ListStyleType::Decimal);
        tx.edit::<Layout>(list).padding_left(Length::points(40.0)).width(Length::points(300.0));
        let mut items = Vec::new();
        for (i, dir) in [Direction::Ltr, Direction::Rtl, Direction::Inherit].into_iter().enumerate() {
            let [li, marker, text] = [(); 3].map(|_| tx.create());
            tx.set_children(li, &[marker, text]);
            tx.edit::<Accessibility>(li).role(Some(AriaRole::ListItem));
            tx.edit::<Layout>(li).direction(dir).flex_direction(if i == 1 { FlexDirection::Row } else { FlexDirection::Column });
            tx.edit::<TextContent>(marker).generated(GeneratedText::ListMarker);
            tx.edit::<Accessibility>(marker).hidden(true);
            tx.edit::<TextContent>(text).text(if i == 0 { "A long wrapped line that spans multiple lines inside the item" } else { "Short" });
            items.push(li);
        }
        tx.set_children(list, &items);
        tx.commit_into(&mut changes);

        let vp = Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 };
        let (mut fast, mut reference) = (TaffyStoreLayout::new(), TaffyStoreLayout::new());
        reference.force_taffy_flexbox = true;
        fast.sync_changes(&store, &changes);
        reference.sync_changes(&store, &changes);
        fast.compute_layout(&store, NodeId::ROOT, vp);
        reference.compute_layout(&store, NodeId::ROOT, vp);

        assert!(fast.flex1d_hits >= 5, "expected list + 3 outside-marker items on flex1d, got {}", fast.flex1d_hits);
        assert_eq!(reference.flex1d_hits, 0);
        for idx in 0..store.capacity() {
            if let Some(id) = store.id_at(idx) {
                assert_eq!(fast.layout_of(id), reference.layout_of(id), "rect parity for {id:?}");
            }
        }
    }
}
