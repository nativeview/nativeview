//! Oracle parity tests verifying that O(changed) `sync_layout_delta` and incremental `LayoutOrTree`
//! commits produce `DisplayList` output identical to a fresh `sync_full_scene` across `:hover`,
//! `:focus`, structural fallbacks, scroll+sticky+overlay, inline paragraphs, and 1k-card commits.

use nve_abi::SurfaceId;
use nve_engine::{StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nve_tables::interaction::{FocusModality, InteractionState, StateStyleRule};
use nve_tables::tables::{
    ContainerType, DebugId, Display, FlexDirection, Interaction, Layout, Overflow, Overlay,
    OverlayFlags, OverlayLayer, Position, Scroll, StateRules, TextContent, Typography, Visual,
};

use crate::SkiaBackend;

fn assert_matches_full_resync(backend: &mut SkiaBackend, store: &NodeStore, label: &str) {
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

    let rules = StateRules::new(vec![
        StateStyleRule::new(InteractionState::HOVER, hover_patch),
        StateStyleRule::new(InteractionState::FOCUS, focus_patch),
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
                tx.edit::<Interaction>(id)
                    .focusable(true)
                    .state_rules(Some(rules.clone()));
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

    assert!(backend.pointer_move(&store, 10.0, 10.0));
    assert_eq!(backend.scene().stats().layout_incremental_paths, inc_before + 1);
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before);
    assert_eq!(
        backend.scene().stats().chunks_emitted,
        emitted_before + 1,
        "only hovered card0 should re-emit ops; 499 shifted siblings keep local ops"
    );
    assert_matches_full_resync(&mut backend, &store, "hover box patch enter");

    assert!(backend.pointer_move(&store, 390.0, 13_990.0));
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
        let rules = StateRules::new(vec![StateStyleRule::new(InteractionState::HOVER, patch)]);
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
                    tx.edit::<Interaction>(id).state_rules(Some(rules.clone()));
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

        assert!(backend.pointer_move(&store, 10.0, 10.0), "{name}: enter");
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

        assert!(backend.pointer_move(&store, 310.0, 590.0), "{name}: leave");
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
    let rules = StateRules::new(vec![StateStyleRule::new(InteractionState::HOVER, hover_font)]);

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
        tx.edit::<Interaction>(span).state_rules(Some(rules));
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
    assert!(backend.pointer_move(&store, rect.x + 12.0, rect.y + 6.0));
    assert_eq!(backend.scene().stats().layout_incremental_paths, inc_before + 1);
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before);
    assert_matches_full_resync(&mut backend, &store, "inline paragraph hover enter");

    assert!(backend.pointer_move(&store, 310.0, 190.0));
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
