//! Zero-allocation outside `ListMarker` out-of-flow layout for `SIMPLE_FLEX_1D`, plus fallback
//! `OofCandidate` construction when a list item also contains non-marker OOF descendants.

use taffy::geometry::{Line, Point, Rect, Size};
use taffy::style::{
    AlignContentKeyword, AlignItemsKeyword, AlignmentSafety, AvailableSpace, BoxGenerationMode,
    BoxSizing, CoreStyle, FlexboxItemStyle, Position,
};
use taffy::tree::{
    AxisStaticAlign, AxisStaticEdge, AxisStaticPosition, Layout, LayoutContainingBlock,
    LayoutFlexboxContainer, LayoutInput, LayoutOutput, LayoutPartialTree, NodeId, OofCandidate,
    OofCandidates, RequestedAxis, RunMode, SizingMode, TraversePartialTree,
};
use taffy::util::{MaybeMath, MaybeResolve, ResolveOrZero};

use super::super::view::LayoutView;
use super::Algo1D;
use super::helpers::{
    FlexRectExt, FlexSizeExt, OverflowContainer,
    compute_scrollable_overflow_contribution, finalize_scrollable_overflow,
    resolve_normal_alignment,
};

/// Returns `true` when `child_style` is an outside `ListMarker` that can be laid out directly
/// against its `LIST_ITEM` parent without allocating `OofCandidates` or entering Taffy OOF.
#[inline]
pub(super) fn is_simple_direct_outside_marker(child_style: &super::super::style::StyleView<'_>) -> bool {
    let sz = child_style.size();
    let m = child_style.margin();
    child_style.raw_aspect_ratio().is_none()
        && child_style.scrollbar_width() == 0.0
        && !sz.width.is_sizing_keyword()
        && !sz.height.is_sizing_keyword()
        && !child_style.has_min_max_sizing_keyword()
        && !m.left.is_auto()
        && !m.right.is_auto()
        && !m.top.is_auto()
        && !m.bottom.is_auto()
}

/// Lays out every direct simple outside `ListMarker` child of `LIST_ITEM` `node` in place with
/// zero heap allocations, matching Taffy 0.17.0 `compute_oof_layout` bit-for-bit.
pub(in crate::taffy_store) fn layout_direct_outside_markers(
    tree: &mut LayoutView<'_>,
    node: NodeId,
    out: &mut LayoutOutput,
) {
    let Some(area) = out.oof_positioning_area else {
        return;
    };
    let (container_overflow, container_padding, container_rtl) = {
        let st = tree.style(node);
        let calc = |val, basis| tree.resolve_calc_value(val, basis);
        (
            st.overflow(),
            st.padding().resolve_or_zero(Some(area.size.width), calc),
            st.direction().is_rtl(),
        )
    };
    let is_scroll =
        container_overflow.x.is_scroll_container() || container_overflow.y.is_scroll_container();
    let overflow_container = OverflowContainer {
        parent_is_scroll_container: is_scroll,
        parent_size: area.size,
        reversed: Point { x: container_rtl, y: false },
        padding: container_padding,
    };

    let mut oof_overflow_rect = Rect::ZERO;
    let child_count = tree.child_count(node);
    for order in 0..child_count {
        let child = tree.get_child_id(node, order);
        let (margin, padding, border, known_dimensions, min_size, max_size, marker_rtl, child_overflow, child_contain) = {
            let cs = tree.get_flexbox_child_style(child);
            if cs.box_generation_mode() == BoxGenerationMode::None
                || !cs.is_list_marker()
                || cs.position() != Position::Absolute
            {
                continue;
            }
            let calc = |val, basis| tree.resolve_calc_value(val, basis);
            let margin = cs.margin().resolve_or_zero(Some(area.size.width), calc);
            let padding = cs.padding().resolve_or_zero(Some(area.size.width), calc);
            let border = cs.border().resolve_or_zero(Some(area.size.width), calc);
            let pb_sum = (padding + border).sum_axes();
            let bsa = if cs.box_sizing() == BoxSizing::ContentBox { pb_sum } else { Size::ZERO };
            let style_size = cs.size().maybe_resolve(area.size, calc).maybe_add(bsa);
            let min_size = cs
                .min_size()
                .maybe_resolve(area.size, calc)
                .maybe_add(bsa)
                .or(pb_sum.map(Some))
                .maybe_max(pb_sum);
            let max_size = cs.max_size().maybe_resolve(area.size, calc).maybe_add(bsa);
            let known = style_size.maybe_clamp(min_size, max_size);
            (margin, padding, border, known, min_size, max_size, cs.rtl(), cs.overflow(), cs.contain())
        };

        let avail_w = 0.0f32.maybe_clamp(min_size.width, max_size.width);
        let avail_h = (area.size.height - margin.vertical_axis_sum())
            .max(0.0)
            .maybe_clamp(min_size.height, max_size.height);
        let mut child_out = tree.compute_child_layout(
            child,
            LayoutInput {
                run_mode: RunMode::PerformLayout,
                sizing_mode: SizingMode::InherentSize,
                axis: RequestedAxis::Both,
                known_dimensions,
                known_dimensions_are_definite: Size {
                    width: known_dimensions.width.is_some(),
                    height: known_dimensions.height.is_some(),
                },
                parent_size: area.size.map(Some),
                available_space: Size {
                    width: AvailableSpace::Definite(avail_w),
                    height: AvailableSpace::Definite(avail_h),
                },
                vertical_margins_are_collapsible: Line::FALSE,
            },
        );
        if let Some(mb) = child_out.baselines.first {
            tree.flex_scratch.last_marker_baseline = Some((tree.id_of(child), mb));
        }
        let final_size = known_dimensions
            .unwrap_or(child_out.size)
            .maybe_clamp(min_size, max_size);
        let location = Point {
            x: if marker_rtl {
                area.offset.x + area.size.width + margin.left
            } else {
                area.offset.x - final_size.width - margin.right
            },
            y: area.offset.y + margin.top,
        };
        tree.set_unrounded_layout(
            child,
            &Layout {
                order: order as u32,
                size: final_size,
                scrollable_overflow_rect: child_out.scrollable_overflow_rect,
                scrollbar_size: Size::ZERO,
                location,
                padding,
                border,
                margin,
            },
        );
        tree.add_hoisted_children(node, &[child]);
        if !child_out.oof_candidates.is_empty() {
            child_out.oof_candidates.translate(location);
            out.oof_candidates.append(&mut child_out.oof_candidates);
        }

        let contribution = compute_scrollable_overflow_contribution(
            Point { x: location.x - area.offset.x, y: location.y - area.offset.y },
            final_size,
            child_out.scrollable_overflow_rect.rect(),
            border,
            child_overflow,
            child_contain,
            &overflow_container,
            margin,
        );
        oof_overflow_rect = oof_overflow_rect.union(contribution);
    }

    let reversed = out.scrollable_overflow_rect.is_reversed();
    let finalized_oof = finalize_scrollable_overflow(oof_overflow_rect, area.size, reversed, is_scroll).rect();
    out.scrollable_overflow_rect = finalize_scrollable_overflow(
        out.scrollable_overflow_rect.rect().union(finalized_oof),
        area.size,
        reversed,
        is_scroll,
    );
}

/// Pushes a direct out-of-flow list-marker child into `candidates` with the exact static position
/// Taffy 0.17.0's `collect_oof_candidates` computes for a non-reversed `NoWrap` 1D flex container.
pub(super) fn push_flex1d_oof_marker(
    tree: &LayoutView<'_>,
    child: NodeId,
    order: u32,
    c: &Algo1D,
    candidates: &mut OofCandidates,
) {
    let style = tree.get_flexbox_child_style(child);
    let align_self = resolve_normal_alignment(style.align_self().unwrap_or(c.align_items))
        .resolve_self_relative(style.direction(), c.layout_direction, c.is_column);
    drop(style);
    let dir = c.dir;
    let main_is_rtl = c.is_row && c.layout_direction.is_rtl();
    let cross_is_rtl = !c.is_row && c.layout_direction.is_rtl();
    let main_area = Line {
        start: c.content_box_inset.main_start_val(dir),
        end: c.container_size.main_val(dir) - c.content_box_inset.main_end_val(dir),
    };
    let cross_area = Line {
        start: c.content_box_inset.cross_start_val(dir),
        end: c.container_size.cross_val(dir) - c.content_box_inset.cross_end_val(dir),
    };
    let main_edge = match (c.justify_content.keyword(), main_is_rtl) {
        (AlignContentKeyword::SpaceBetween | AlignContentKeyword::Normal | AlignContentKeyword::Stretch | AlignContentKeyword::FlexStart, false)
        | (AlignContentKeyword::FlexEnd, true)
        | (AlignContentKeyword::Start, false)
        | (AlignContentKeyword::End, true) => AxisStaticEdge::Start,
        (AlignContentKeyword::SpaceEvenly | AlignContentKeyword::SpaceAround | AlignContentKeyword::Center, _) => {
            AxisStaticEdge::Center
        }
        _ => AxisStaticEdge::End,
    };
    let cross_edge_for = |kw: AlignItemsKeyword| match (kw, cross_is_rtl) {
        (AlignItemsKeyword::Start | AlignItemsKeyword::Baseline | AlignItemsKeyword::Stretch | AlignItemsKeyword::FlexStart, false)
        | (AlignItemsKeyword::End | AlignItemsKeyword::FlexEnd, true) => AxisStaticEdge::Start,
        (AlignItemsKeyword::Center, _) => AxisStaticEdge::Center,
        _ => AxisStaticEdge::End,
    };
    let main = AxisStaticPosition {
        area: main_area,
        align: AxisStaticAlign { keyword: main_edge, fallback: AxisStaticEdge::Start, safety: AlignmentSafety::Unsafe },
    };
    let cross = AxisStaticPosition {
        area: cross_area,
        align: AxisStaticAlign {
            keyword: cross_edge_for(align_self.keyword),
            fallback: match align_self.safety {
                AlignmentSafety::Safe => AxisStaticEdge::Start,
                AlignmentSafety::Default | AlignmentSafety::Unsafe => cross_edge_for(align_self.keyword),
            },
            safety: align_self.safety,
        },
    };
    candidates.push(OofCandidate {
        node: child,
        order,
        position: Position::Absolute,
        static_position: if c.is_row { Point { x: main, y: cross } } else { Point { x: cross, y: main } },
    });
}

#[cfg(test)]
mod marker_parity_tests {
    use nativeview_engine::Viewport;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        Accessibility, AriaRole, Direction, FlexDirection, GeneratedText, Layout, ListStylePosition,
        ListStyleType, TextContent, Typography, Visual,
    };

    use crate::TaffyStoreLayout;

    fn assert_full_parity(store: &NodeStore, changes: &ChangeSet, vp: Viewport, label: &str) -> u64 {
        let (mut fast, mut reference) = (TaffyStoreLayout::new(), TaffyStoreLayout::new());
        reference.force_taffy_flexbox = true;
        fast.sync_changes(store, changes);
        reference.sync_changes(store, changes);
        fast.compute_layout(store, NodeId::ROOT, vp);
        reference.compute_layout(store, NodeId::ROOT, vp);
        assert_eq!(reference.flex1d_hits, 0);
        for idx in 0..store.capacity() {
            if let Some(id) = store.id_at(idx) {
                assert_eq!(
                    fast.layout_of(id),
                    reference.layout_of(id),
                    "{label}: rect parity mismatch for {id:?}"
                );
            }
        }
        fast.flex1d_hits
    }

    #[test]
    fn outside_marker_flex1d_matches_taffy_across_nested_padding_border_gap_zero_width_empty_and_toggles() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (outer_list, outer_li, inner_list) = {
            let mut tx = store.tx();
            let outer_list = tx.create();
            tx.set_children(NodeId::ROOT, &[outer_list]);
            tx.edit::<Accessibility>(outer_list).role(Some(AriaRole::List)).ordered(true);
            tx.edit::<Typography>(outer_list).list_style_type(ListStyleType::Decimal);
            tx.edit::<Layout>(outer_list)
                .width(Length::points(320.0))
                .padding_left(Length::points(40.0))
                .padding_top(Length::points(8.0))
                .row_gap(Length::points(12.0));
            tx.edit::<Visual>(outer_list).border_width(2.0);

            // 1. Item with padding + border + gap + nested list.
            let [outer_li, m1, t1, inner_list, inner_li, m_in, t_in] = [(); 7].map(|_| tx.create());
            tx.edit::<Accessibility>(outer_li).role(Some(AriaRole::ListItem));
            tx.edit::<Layout>(outer_li)
                .flex_direction(FlexDirection::Column)
                .padding_left(Length::points(6.0))
                .padding_top(Length::points(4.0))
                .row_gap(Length::points(6.0));
            tx.edit::<Visual>(outer_li).border_width(1.0);
            tx.edit::<TextContent>(m1).generated(GeneratedText::ListMarker);
            tx.edit::<Accessibility>(m1).hidden(true);
            tx.edit::<TextContent>(t1).text("Outer item");

            tx.edit::<Accessibility>(inner_list).role(Some(AriaRole::List));
            tx.edit::<Typography>(inner_list).list_style_type(ListStyleType::Disc);
            tx.edit::<Layout>(inner_list).padding_left(Length::points(24.0));
            tx.edit::<Accessibility>(inner_li).role(Some(AriaRole::ListItem));
            tx.edit::<Layout>(inner_li).direction(Direction::Rtl);
            tx.edit::<TextContent>(m_in).generated(GeneratedText::ListMarker);
            tx.edit::<Accessibility>(m_in).hidden(true);
            tx.edit::<TextContent>(t_in).text("Nested RTL item");
            tx.set_children(inner_li, &[m_in, t_in]);
            tx.set_children(inner_list, &[inner_li]);
            tx.set_children(outer_li, &[m1, t1, inner_list]);

            // 2. Empty list item (only outside marker, zero text children).
            let [empty_li, m_empty] = [(); 2].map(|_| tx.create());
            tx.edit::<Accessibility>(empty_li).role(Some(AriaRole::ListItem));
            tx.edit::<Layout>(empty_li).height(Length::points(24.0));
            tx.edit::<TextContent>(m_empty).generated(GeneratedText::ListMarker);
            tx.edit::<Accessibility>(m_empty).hidden(true);
            tx.set_children(empty_li, &[m_empty]);

            // 3. Non-text first child (fixed box + trailing text).
            let [box_li, m_box, icon, label] = [(); 4].map(|_| tx.create());
            tx.edit::<Accessibility>(box_li).role(Some(AriaRole::ListItem));
            tx.edit::<Layout>(box_li).flex_direction(FlexDirection::Row).column_gap(Length::points(8.0));
            tx.edit::<TextContent>(m_box).generated(GeneratedText::ListMarker);
            tx.edit::<Accessibility>(m_box).hidden(true);
            tx.edit::<Layout>(icon).width(Length::points(20.0)).height(Length::points(20.0));
            tx.edit::<TextContent>(label).text("After icon");
            tx.set_children(box_li, &[m_box, icon, label]);

            tx.set_children(outer_list, &[outer_li, empty_li, box_li]);
            tx.commit_into(&mut changes);
            (outer_list, outer_li, inner_list)
        };

        let vp = Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 };
        let hits = assert_full_parity(&store, &changes, vp, "nested+empty+nontext");
        assert!(hits >= 5, "expected outside-marker lists on flex1d, got {hits}");

        // Zero-width container parity.
        let zero_vp = Viewport { width: 0.0, height: 600.0, scale_factor: 1.0 };
        let mut tx = store.tx();
        tx.edit::<Layout>(outer_list).width(Length::points(0.0));
        tx.commit_into(&mut changes);
        let _ = assert_full_parity(&store, &changes, zero_vp, "zero-width container");

        // Dynamic Outside -> Inside -> None -> Outside toggle parity on persistent engines.
        let (mut fast, mut reference) = (TaffyStoreLayout::new(), TaffyStoreLayout::new());
        reference.force_taffy_flexbox = true;
        let _ = (outer_li, inner_list);
        for (pos, ty, tag) in [
            (ListStylePosition::Outside, ListStyleType::Decimal, "outside"),
            (ListStylePosition::Inside, ListStyleType::Decimal, "inside"),
            (ListStylePosition::Outside, ListStyleType::None, "none"),
            (ListStylePosition::Outside, ListStyleType::Decimal, "back-to-outside"),
        ] {
            let mut tx = store.tx();
            tx.edit::<Layout>(outer_list).width(Length::points(320.0));
            tx.edit::<Typography>(outer_list).list_style_position(pos).list_style_type(ty);
            tx.commit_into(&mut changes);
            fast.sync_changes(&store, &changes);
            reference.sync_changes(&store, &changes);
            fast.compute_layout(&store, NodeId::ROOT, vp);
            reference.compute_layout(&store, NodeId::ROOT, vp);
            for idx in 0..store.capacity() {
                if let Some(id) = store.id_at(idx) {
                    assert_eq!(fast.layout_of(id), reference.layout_of(id), "toggle {tag} parity for {id:?}");
                }
            }
        }
    }
}
