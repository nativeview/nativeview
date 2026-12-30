//! Oracle parity tests verifying that O(changed) `sync_layout_delta` and incremental `LayoutOrTree`
//! commits produce `DisplayList` output identical to a fresh `sync_full_scene` across `:hover`,
//! `:focus`, structural fallbacks, scroll+sticky+overlay, inline paragraphs, and 1k-card commits.

use nativeview_abi::SurfaceId;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::interaction::{FocusModality, InteractionState};
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    ContainerType, DebugId, Display, FlexDirection, Interaction, Layout, Overflow, Overlay,
    OverlayFlags, OverlayLayer, Position, Responsive, Scroll, TextContent, Typography, Visual,
};

use crate::SkiaBackend;

pub(super) fn assert_matches_full_resync(backend: &mut SkiaBackend, store: &NodeStore, label: &str) {
    let inc_ops = backend.materialize_display_list().ops.clone();
    let saved = backend.scene.clone();
    backend.sync_full_scene(store);
    let oracle_ops = backend.materialize_display_list().ops.clone();
    backend.scene = saved;
    assert_eq!(
        inc_ops, oracle_ops,
        "DisplayList mismatch vs fresh sync_full_scene at {label}"
    );
}

#[test]
fn hover_and_focus_box_patches_use_incremental_fast_path_on_500_cards() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut hover_patch = RowPatch::new();
    hover_patch.set(Typography::FONT_SIZE, 26.0f32);
    hover_patch.set(Visual::BORDER_WIDTH, 2.0f32);
    hover_patch.set(Visual::BORDER_COLOR, Rgba::rgb(255, 200, 0));

    let mut focus_patch = RowPatch::new();
    focus_patch.set(Layout::CONTAINER_TYPE, ContainerType::InlineSize);
    focus_patch.set(Visual::BACKGROUND, Rgba::rgb(59, 130, 246));

    let rules = StyleRules::new(vec![
        StyleRule::state(InteractionState::HOVER, hover_patch),
        StyleRule::state(InteractionState::FOCUS, focus_patch),
    ]);

    let card0 = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(14_000.0))
            .flex_direction(FlexDirection::Column);
        let mut nodes = Vec::with_capacity(500);
        for i in 0..500 {
            let id = tx.create();
            tx.edit::<Layout>(id).width(Length::points(120.0)).flex_shrink(0.0);
            if i == 0 {
                tx.edit::<TextContent>(id).text("Card 0");
                tx.edit::<Typography>(id).font_size(14.0).color(Rgba::WHITE);
                tx.edit::<Interaction>(id).focusable(true);
                tx.edit::<Responsive>(id).style_rules(Some(&rules));
            } else {
                tx.edit::<Layout>(id).height(Length::points(24.0));
            }
            tx.edit::<Visual>(id).background(Rgba::rgb((i & 255) as u8, 41, 59));
            nodes.push(id);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut changes);
        nodes[0]
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 400.0, height: 14_000.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("initial commit");

    let inc_before = backend.scene().stats().layout_incremental_paths;
    let full_before = backend.scene().stats().layout_tree_syncs;
    let emitted_before = backend.scene().stats().chunks_emitted;

    assert!(backend.resolve_mouse(&store, nativeview_abi::InteractionEvent::PointerMove, 10.0, 10.0, &mut nativeview_abi::EventBatchBuf::new()).changed);
    assert_eq!(backend.scene().stats().layout_incremental_paths, inc_before + 1);
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before);
    assert_eq!(
        backend.scene().stats().chunks_emitted,
        emitted_before + 1,
        "only hovered card0 should re-emit ops; 499 shifted siblings keep local ops"
    );
    assert_matches_full_resync(&mut backend, &store, "hover box patch enter");

    assert!(backend.resolve_mouse(&store, nativeview_abi::InteractionEvent::PointerMove, 390.0, 13_990.0, &mut nativeview_abi::EventBatchBuf::new()).changed);
    assert_eq!(backend.scene().stats().layout_incremental_paths, inc_before + 2);
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before);
    assert_matches_full_resync(&mut backend, &store, "hover box patch leave");

    backend.set_focused_node_with_modality(&store, Some(card0), FocusModality::Keyboard);
    assert_eq!(backend.scene().stats().layout_incremental_paths, inc_before + 3);
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before);
    assert_matches_full_resync(&mut backend, &store, "focus box patch enter");

    backend.set_focused_node_with_modality(&store, None, FocusModality::Keyboard);
    assert_eq!(backend.scene().stats().layout_incremental_paths, inc_before + 4);
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before);
    assert_matches_full_resync(&mut backend, &store, "focus box patch leave");
}

#[test]
fn hover_structural_transitions_fallback_without_arena_clear_and_match_oracle() {
    let cases: [(&str, RowPatch); 5] = [
        ("display:none", {
            let mut p = RowPatch::new();
            p.set(Layout::DISPLAY, Display::None);
            p
        }),
        ("display:contents", {
            let mut p = RowPatch::new();
            p.set(Layout::DISPLAY, Display::Contents);
            p
        }),
        ("z_index+relayout", {
            let mut p = RowPatch::new();
            p.set(Layout::CONTAINER_TYPE, ContainerType::InlineSize);
            p.set(Visual::Z_INDEX, Some(5i32));
            p
        }),
        ("position:absolute", {
            let mut p = RowPatch::new();
            p.set(Layout::POSITION, Position::Absolute);
            p
        }),
        ("opacity<1+relayout", {
            let mut p = RowPatch::new();
            p.set(Layout::CONTAINER_TYPE, ContainerType::InlineSize);
            p.set(Visual::OPACITY, 0.5f32);
            p
        }),
    ];

    for (name, patch) in cases {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let rules = StyleRules::new(vec![StyleRule::state(InteractionState::HOVER, patch)]);
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(14_000.0))
            .flex_direction(FlexDirection::Column);
            let mut nodes = Vec::new();
            for i in 0..20 {
                let id = tx.create();
                tx.edit::<Layout>(id)
                    .width(Length::points(120.0))
                    .height(Length::points(24.0))
                    .flex_shrink(0.0);
                tx.edit::<Visual>(id).background(Rgba::rgb(30 + i as u8 * 8, 60, 120));
                if i == 0 {
                    tx.edit::<Responsive>(id).style_rules(Some(&rules));
                    let child = tx.create();
                    tx.edit::<Layout>(child)
                        .width(Length::points(40.0))
                        .height(Length::points(12.0));
                    tx.edit::<Visual>(child).background(Rgba::rgb(200, 100, 50));
                    tx.set_children(id, &[child]);
                }
                nodes.push(id);
            }
            tx.set_children(NodeId::ROOT, &nodes);
            tx.commit_into(&mut changes);
        }
        let mut backend = SkiaBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport { width: 320.0, height: 600.0, scale_factor: 1.0 },
        );
        backend.commit(&store, &changes).expect("init");
        let emitted_before = backend.scene().stats().chunks_emitted;
        let full_before = backend.scene().stats().layout_tree_syncs;

        assert!(backend.resolve_mouse(&store, nativeview_abi::InteractionEvent::PointerMove, 10.0, 10.0, &mut nativeview_abi::EventBatchBuf::new()).changed, "{name}: enter");
        assert_eq!(
            backend.scene().stats().layout_tree_syncs,
            full_before + 1,
            "{name}: structural transition must fall back to sync_full_tree"
        );
        assert!(
            backend.scene().stats().chunks_emitted - emitted_before <= 4,
            "{name}: fallback must preserve unchanged sibling chunks (emitted={})",
            backend.scene().stats().chunks_emitted - emitted_before
        );
        assert_matches_full_resync(&mut backend, &store, &format!("{name} enter"));

        assert!(backend.resolve_mouse(&store, nativeview_abi::InteractionEvent::PointerMove, 310.0, 590.0, &mut nativeview_abi::EventBatchBuf::new()).changed, "{name}: leave");
        assert_matches_full_resync(&mut backend, &store, &format!("{name} leave"));
    }
}

#[test]
fn scroll_sticky_and_anchored_overlay_match_oracle_on_incremental_resize() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroll, grow_box) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(240.0));
        let scroll = tx.create();
        tx.edit::<Layout>(scroll)
            .width(Length::points(320.0))
            .height(Length::points(240.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(scroll);
        tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);

        let sticky = tx.create();
        tx.edit::<Layout>(sticky)
            .position(Position::Sticky)
            .inset_top(Length::points(0.0))
            .width(Length::points(300.0))
            .height(Length::points(24.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(sticky)
            .background(Rgba::rgb(30, 58, 138))
            .z_index(Some(10));

        let grow_box = tx.create();
        tx.edit::<Layout>(grow_box)
            .width(Length::points(200.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(grow_box).background(Rgba::rgb(20, 184, 166));

        let anchor_btn = tx.create();
        tx.edit::<Layout>(anchor_btn)
            .width(Length::points(120.0))
            .height(Length::points(30.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(anchor_btn).background(Rgba::rgb(99, 102, 241));
        tx.edit::<DebugId>(anchor_btn).id("anchor-btn");

        let popover = tx.create();
        tx.edit::<Layout>(popover)
            .width(Length::points(100.0))
            .height(Length::points(32.0));
        tx.edit::<Visual>(popover).background(Rgba::rgb(244, 63, 94));
        tx.edit::<Overlay>(popover)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN)
            .anchor_id("anchor-btn");

        let mut children = vec![sticky, grow_box, anchor_btn, popover];
        for i in 0..20 {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(300.0))
                .height(Length::points(30.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(item).background(Rgba::rgb(40 + i * 5, 50, 70));
            children.push(item);
        }
        tx.set_children(scroll, &children);
        tx.set_children(NodeId::ROOT, &[scroll]);
        tx.commit_into(&mut changes);
        (scroll, grow_box)
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("init");
    backend.set_scroll_offset(&store, scroll, 0.0, 50.0);
    assert_matches_full_resync(&mut backend, &store, "after scroll");

    let inc_before = backend.scene().stats().layout_incremental_paths;
    let full_before = backend.scene().stats().layout_tree_syncs;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(grow_box).height(Length::points(120.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("resize grow_box");
    assert_eq!(backend.scene().stats().layout_incremental_paths, inc_before + 1);
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before);
    assert_matches_full_resync(&mut backend, &store, "after grow_box resize");
}

#[test]
fn inline_paragraph_hover_font_size_uses_incremental_fast_path_and_matches_oracle() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut hover_font = RowPatch::new();
    hover_font.set(Typography::FONT_SIZE, 28.0f32);
    let rules = StyleRules::new(vec![StyleRule::state(InteractionState::HOVER, hover_font)]);

    let para = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        let para = tx.create();
        tx.edit::<Layout>(para).width(Length::points(240.0));
        tx.edit::<TextContent>(para).text("");
        tx.edit::<Typography>(para).font_size(14.0).color(Rgba::WHITE);

        let span = tx.create();
        tx.edit::<Layout>(span).display(Display::Inline);
        tx.edit::<TextContent>(span).text("Hover me for bigger text");
        tx.edit::<Responsive>(span).style_rules(Some(&rules));
        tx.set_children(para, &[span]);

        let below = tx.create();
        tx.edit::<Layout>(below)
            .width(Length::points(120.0))
            .height(Length::points(24.0));
        tx.edit::<Visual>(below).background(Rgba::rgb(16, 185, 129));

        tx.set_children(NodeId::ROOT, &[para, below]);
        tx.commit_into(&mut changes);
        para
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 200.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("init para");
    let rect = backend.layout_of(para).expect("para rect");

    let inc_before = backend.scene().stats().layout_incremental_paths;
    let full_before = backend.scene().stats().layout_tree_syncs;
    assert!(backend.resolve_mouse(&store, nativeview_abi::InteractionEvent::PointerMove, rect.x + 12.0, rect.y + 6.0, &mut nativeview_abi::EventBatchBuf::new()).changed);
    assert_eq!(backend.scene().stats().layout_incremental_paths, inc_before + 1);
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before);
    assert_matches_full_resync(&mut backend, &store, "inline paragraph hover enter");

    assert!(backend.resolve_mouse(&store, nativeview_abi::InteractionEvent::PointerMove, 310.0, 190.0, &mut nativeview_abi::EventBatchBuf::new()).changed);
    assert_eq!(backend.scene().stats().layout_incremental_paths, inc_before + 2);
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before);
    assert_matches_full_resync(&mut backend, &store, "inline paragraph hover leave");
}

#[test]
fn commit_single_card_width_on_1000_nodes_uses_incremental_fast_path_and_matches_oracle() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let target = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(240.0));
        let scroll = tx.create();
        tx.edit::<Layout>(scroll)
            .width(Length::points(320.0))
            .height(Length::points(240.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(scroll);
        tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);

        let mut cards = Vec::with_capacity(1000);
        for i in 0..1000usize {
            let c = tx.create();
            tx.edit::<Layout>(c)
                .width(Length::points(300.0))
                .height(Length::points(20.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(c)
                .background(Rgba::rgb((i & 255) as u8, 90, 150))
                .border_radius(4.0);
            cards.push(c);
        }
        tx.set_children(scroll, &cards);
        tx.set_children(NodeId::ROOT, &[scroll]);
        tx.commit_into(&mut changes);
        cards[0]
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("init 1k");

    let inc_before = backend.scene().stats().layout_incremental_paths;
    let full_before = backend.scene().stats().layout_tree_syncs;
    let emitted_before = backend.scene().stats().chunks_emitted;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(target).width(Length::points(260.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("width edit 1k");
    assert_eq!(backend.scene().stats().layout_incremental_paths, inc_before + 1);
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before);
    assert_eq!(backend.scene().stats().chunks_emitted, emitted_before + 1);
    assert_matches_full_resync(&mut backend, &store, "1k single card width edit");
}

#[test]
fn focus_recovery_double_layout_and_noop_relayout_commits_match_oracle() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut focus_grow = RowPatch::new();
    focus_grow.set(Typography::FONT_SIZE, 28.0f32);
    let focus_rules = StyleRules::new(vec![StyleRule::state(InteractionState::FOCUS, focus_grow)]);

    let (spacer, btn_a, btn_b, btn_c) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        let spacer = tx.create();
        tx.edit::<Layout>(spacer)
            .width(Length::points(200.0))
            .height(Length::points(20.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(spacer).background(Rgba::rgb(30, 41, 59));

        let btn_a = tx.create();
        tx.edit::<Layout>(btn_a)
            .width(Length::points(120.0))
            .height(Length::points(24.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(btn_a).background(Rgba::rgb(59, 130, 246));
        tx.edit::<Interaction>(btn_a).focusable(true).tab_index(Some(0));

        let btn_b = tx.create();
        tx.edit::<Layout>(btn_b)
            .width(Length::points(120.0))
            .flex_shrink(0.0);
        tx.edit::<TextContent>(btn_b).text("Recovered");
        tx.edit::<Typography>(btn_b).font_size(14.0).color(Rgba::WHITE);
        tx.edit::<Visual>(btn_b).background(Rgba::rgb(16, 185, 129));
        tx.edit::<Interaction>(btn_b)
            .focusable(true)
            .tab_index(Some(0));
        tx.edit::<Responsive>(btn_b).style_rules(Some(&focus_rules));

        let btn_c = tx.create();
        tx.edit::<Layout>(btn_c)
            .width(Length::points(120.0))
            .height(Length::points(24.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(btn_c).background(Rgba::rgb(245, 158, 11));
        tx.edit::<Interaction>(btn_c).focusable(true).tab_index(Some(0));

        let tail = tx.create();
        tx.edit::<Layout>(tail)
            .width(Length::points(160.0))
            .height(Length::points(24.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(tail).background(Rgba::rgb(239, 68, 68));

        tx.set_children(NodeId::ROOT, &[spacer, btn_a, btn_b, btn_c, tail]);
        tx.commit_into(&mut changes);
        (spacer, btn_a, btn_b, btn_c)
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 400.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("init");
    backend.set_focused_node_with_modality(&store, Some(btn_a), FocusModality::Keyboard);
    assert_eq!(backend.focused_node(), Some(btn_a));

    // Double-layout commit: Pass 1 resizes `spacer` (moving btn_a..tail) AND disables `btn_a`,
    // recovering focus to `btn_b` whose `:focus` rule triggers Pass 2 (growing btn_b & moving btn_c..tail).
    let inc_before = backend.scene().stats().layout_incremental_paths;
    let full_before = backend.scene().stats().layout_tree_syncs;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(spacer).height(Length::points(60.0));
        tx.edit::<Interaction>(btn_a).disabled(true);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("double-layout focus recovery");
    assert_eq!(backend.focused_node(), Some(btn_b));
    assert_eq!(backend.scene().stats().layout_incremental_paths, inc_before + 1);
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before);
    assert_matches_full_resync(&mut backend, &store, "double-layout focus recovery");

    // Focus recovery WITHOUT Pass 2 relayout: disabling `btn_b` moves focus to `btn_c` (which has
    // no layout-affecting `:focus` rule) in the same commit as resizing `spacer`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(spacer).height(Length::points(90.0));
        tx.edit::<Interaction>(btn_b).disabled(true);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("focus recovery after spacer resize");
    assert_eq!(backend.focused_node(), Some(btn_c));
    assert_matches_full_resync(&mut backend, &store, "focus recovery preserving pass1");
}

#[test]
fn text_content_attach_detach_rebuilds_stacking_plan_and_matches_oracle() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let box_node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .display(Display::Block);
        let box_node = tx.create();
        tx.edit::<Layout>(box_node)
            .display(Display::Block)
            .width(Length::points(180.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(box_node).background(Rgba::rgb(30, 64, 175));
        tx.edit::<Typography>(box_node).font_size(14.0).color(Rgba::WHITE);

        let overlap = tx.create();
        tx.edit::<Layout>(overlap)
            .display(Display::Block)
            .width(Length::points(140.0))
            .height(Length::points(40.0))
            .margin_top(Length::points(-24.0));
        tx.edit::<Visual>(overlap).background(Rgba::rgb(220, 38, 38));

        tx.set_children(NodeId::ROOT, &[box_node, overlap]);
        tx.commit_into(&mut changes);
        box_node
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("init");
    assert!(!backend.scene().chunk_for_node(box_node).unwrap().has_text_split());

    // Attach TextContent -> splits into BgOnly + FgOnly in StackingPlan (must reject fast path).
    let full_before = backend.scene().stats().layout_tree_syncs;
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(box_node).text("Split foreground");
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("attach TextContent");
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before + 1);
    assert!(backend.scene().chunk_for_node(box_node).unwrap().has_text_split());
    assert_matches_full_resync(&mut backend, &store, "attach TextContent");

    // Detach TextContent -> collapses back to single Full item.
    let full_before = backend.scene().stats().layout_tree_syncs;
    {
        let mut tx = store.tx();
        tx.detach::<TextContent>(box_node);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("detach TextContent");
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before + 1);
    assert!(!backend.scene().chunk_for_node(box_node).unwrap().has_text_split());
    assert_matches_full_resync(&mut backend, &store, "detach TextContent");

}

#[test]
fn inherited_typography_with_layout_delta_updates_untouched_moved_text_child() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (parent, child) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(240.0))
            .flex_direction(FlexDirection::Column);
        let parent = tx.create();
        tx.edit::<Layout>(parent)
            .width(Length::points(240.0))
            .height(Length::points(80.0))
            .padding_top(Length::points(4.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Typography>(parent).color(Rgba::rgb(255, 255, 255)).font_size(14.0);
        tx.edit::<Visual>(parent).background(Rgba::rgb(15, 23, 42));

        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(200.0))
            .height(Length::points(24.0));
        tx.edit::<TextContent>(child).text("Inherited color");
        tx.set_children(parent, &[child]);
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.commit_into(&mut changes);
        (parent, child)
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("init");

    // Mutate BOTH `padding_top` (moving untouched `child` into `changed_rects`) AND inherited
    // `Typography::color` on `parent` in the same commit.
    let inc_before = backend.scene().stats().layout_incremental_paths;
    let full_before = backend.scene().stats().layout_tree_syncs;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(parent).padding_top(Length::points(20.0));
        tx.edit::<Typography>(parent).color(Rgba::rgb(34, 197, 94));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("parent padding + inherited color");
    assert_eq!(backend.scene().stats().layout_incremental_paths, inc_before + 1);
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before);
    assert_eq!(
        backend.scene().chunk_for_node(child).unwrap().resolved_text.text_color,
        nativeview_abi::ColorRgba::rgba(34, 197, 94, 255)
    );
    assert_matches_full_resync(&mut backend, &store, "inherited typography + layout delta");
}

#[test]
fn commit_structural_transitions_and_scrollable_auto_size_overlay_match_oracle() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (spacer, card, popover) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        let spacer = tx.create();
        tx.edit::<Layout>(spacer)
            .width(Length::points(200.0))
            .height(Length::points(20.0))
            .flex_shrink(0.0);

        let anchor = tx.create();
        tx.edit::<Layout>(anchor)
            .width(Length::points(100.0))
            .height(Length::points(24.0))
            .flex_shrink(0.0);
        tx.edit::<DebugId>(anchor).id("auto-anchor");
        tx.edit::<Visual>(anchor).background(Rgba::rgb(99, 102, 241));

        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(100.0))
            .height(Length::points(24.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(card).background(Rgba::rgb(20, 184, 166));

        let popover = tx.create();
        tx.edit::<Layout>(popover)
            .width(Length::points(120.0))
            .height(Length::points(150.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(popover)
            .background(Rgba::rgb(244, 63, 94))
            .overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(popover);
        tx.edit::<Overlay>(popover)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN | OverlayFlags::AUTO_SIZE)
            .anchor_id("auto-anchor");
        let mut pop_items = Vec::new();
        for _ in 0..8 {
            let it = tx.create();
            tx.edit::<Layout>(it)
                .width(Length::points(100.0))
                .height(Length::points(30.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(it).background(Rgba::rgb(251, 146, 60));
            pop_items.push(it);
        }
        tx.set_children(popover, &pop_items);
        tx.set_children(NodeId::ROOT, &[spacer, anchor, card, popover]);
        tx.commit_into(&mut changes);
        (spacer, card, popover)
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 200.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("init");
    let before_bounds = backend.scene().cached_scroll_bounds(popover).expect("scroll bounds");

    // Growing spacer pushes anchor down, shrinking AUTO_SIZE popover viewport height.
    let inc_before = backend.scene().stats().layout_incremental_paths;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(spacer).height(Length::points(90.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("auto-size overlay shrink");
    assert_eq!(backend.scene().stats().layout_incremental_paths, inc_before + 1);
    let after_bounds = backend.scene().cached_scroll_bounds(popover).expect("scroll bounds after");
    assert_ne!(before_bounds.1.to_bits(), after_bounds.1.to_bits(), "AUTO_SIZE popover height must shrink");
    assert_matches_full_resync(&mut backend, &store, "scrollable AUTO_SIZE overlay shrink");

    // Commit-path structural fallback: Position::Absolute and opacity < 1 + width.
    let full_before = backend.scene().stats().layout_tree_syncs;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(card).position(Position::Absolute);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit position:absolute");
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before + 1);
    assert_matches_full_resync(&mut backend, &store, "commit position:absolute");

    let full_before = backend.scene().stats().layout_tree_syncs;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(card).width(Length::points(130.0));
        tx.edit::<Visual>(card).opacity(0.5);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit opacity+width");
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before + 1);
    assert_matches_full_resync(&mut backend, &store, "commit opacity+width");
}

#[test]
fn detached_live_display_contents_and_paint_edits_skip_stacking_rebuilds() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (card, det_wrap, det_child) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);

        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(card).background(Rgba::rgb(30, 64, 175));

        let det_wrap = tx.create();
        tx.edit::<Layout>(det_wrap).display(Display::Contents);
        let det_child = tx.create();
        tx.edit::<Layout>(det_child)
            .width(Length::points(80.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(det_child).background(Rgba::rgb(220, 38, 38));
        tx.set_children(det_wrap, &[det_child]);

        tx.set_children(NodeId::ROOT, &[card, det_wrap]);
        tx.commit_into(&mut changes);
        (card, det_wrap, det_child)
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("init");

    // Detach `det_wrap` while keeping `det_wrap` (display: contents) and `det_child` alive.
    {
        let mut tx = store.tx();
        tx.detach_child(det_wrap);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("detach");
    assert!(store.is_live(det_wrap) && !store.is_connected(det_wrap));
    assert!(store.is_live(det_child) && !store.is_connected(det_child));

    let stats_before = backend.scene().stats();

    // Paint-only edits on detached `display: contents` + its child must NOT rebuild stacking or emit chunks.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(det_wrap).background(Rgba::rgb(16, 185, 129));
        tx.edit::<Typography>(det_wrap).color(Rgba::rgb(250, 204, 21));
        tx.edit::<Visual>(det_child).background(Rgba::rgb(245, 158, 11));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("detached paint commit");
    let stats_after = backend.scene().stats();
    assert_eq!(
        stats_after.stacking_rebuilds, stats_before.stacking_rebuilds,
        "detached live display:contents paint edit must not trigger stacking rebuild"
    );
    assert_eq!(
        stats_after.layout_tree_syncs, stats_before.layout_tree_syncs,
        "detached live paint edit must not trigger full layout/tree sync"
    );
    assert_eq!(
        stats_after.chunks_emitted, stats_before.chunks_emitted,
        "detached live paint edit must emit 0 chunks"
    );
    assert_matches_full_resync(&mut backend, &store, "detached display:contents paint edit");

    // Mixed commit (connected card paint + detached display:contents paint): only connected card emits, 0 stacking rebuilds.
    let stats_before = backend.scene().stats();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(card).background(Rgba::rgb(59, 130, 246));
        tx.edit::<Visual>(det_wrap).background(Rgba::rgb(99, 102, 241));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("mixed paint commit");
    let stats_after = backend.scene().stats();
    assert_eq!(stats_after.stacking_rebuilds, stats_before.stacking_rebuilds);
    assert_eq!(stats_after.layout_tree_syncs, stats_before.layout_tree_syncs);
    assert_eq!(stats_after.chunks_emitted, stats_before.chunks_emitted + 1);
    assert_matches_full_resync(&mut backend, &store, "mixed connected + detached paint edit");
}
