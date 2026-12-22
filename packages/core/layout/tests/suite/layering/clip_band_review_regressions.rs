//! Adversarial-review regression tests for Wave 3.38 (viewport-banded culling, clip-walk skip,
//! and incremental scroll content bounds cache).

use nativeview_abi::{EventBatchBuf, InteractionEvent};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch};
use nativeview_tables::interaction::{FocusModality, InteractionState};
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    AnchorFlags, AnchorPlacement, Direction, Display, FlexDirection, Interaction, Isolation,
    Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, Position, Responsive, Scroll,
    ScrollAxes, TextContent, Visual, core_realization_order,
};
use nativeview_test_support::measure_allocs;

#[test]
fn fixed_descendant_in_child_stacking_context_not_culled_by_scope_band_in_hit_test() {
    let vp = Viewport {
        width: 300.0,
        height: 200.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (sc, fixed_badge, sc_row) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Visual>(sc).isolation(Isolation::Isolate);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);

        let mut rows = Vec::with_capacity(48);
        let mut fixed_badge = NodeId::NULL;
        let mut sc_row = NodeId::NULL;
        for i in 0..48 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(300.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            if i == 1 {
                tx.edit::<Visual>(r).isolation(Isolation::Isolate);
                let badge = tx.create();
                tx.edit::<Layout>(badge)
                    .position(Position::Fixed)
                    .inset_left(Length::points(20.0))
                    .inset_top(Length::points(20.0))
                    .width(Length::points(60.0))
                    .height(Length::points(30.0));
                tx.set_children(r, &[badge]);
                fixed_badge = badge;
                sc_row = r;
            }
            rows.push(r);
        }
        tx.set_children(sc, &rows);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, fixed_badge, sc_row)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp);
    scene.commit_frame(&store, &changes);

    // Scroll far past row 1 (y = 1200): `fixed_badge` stays pinned at viewport (20..80, 20..50)
    // and must remain hittable and `sc_row` must remain included by visible scroll traversal.
    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 1200.0);
    assert_eq!(
        scene.hit_test_painted(&store, 40.0, 35.0),
        Some(fixed_badge),
        "position:fixed descendant in child stacking context must remain hittable after scrolling"
    );
    let mut vis = Vec::new();
    let _ = scene.for_each_visible_scroll_item(&store, sc, 0.0, |id| vis.push(id));
    assert!(
        vis.contains(&sc_row),
        "row owning escaping position:fixed descendant must not be dropped"
    );
}

#[test]
fn scroll_bounds_cache_invalidates_on_state_rules_display_direction_and_in_tree_anchor() {
    let vp = Viewport {
        width: 300.0,
        height: 200.0,
        scale_factor: 1.0,
    };

    // 1. StateRules `:hover` `display: contents <-> none` on a wrapper inside a scroll container.
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (sc, hover_btn, outside) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(120.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);

        let wrap = tx.create();
        tx.edit::<Layout>(wrap).display(Display::Contents);
        let mut hide_patch = RowPatch::new();
        hide_patch.set(Layout::DISPLAY, Display::None);
        tx.set_resource(
            wrap,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                hide_patch,
            )])),
        );
        let hover_btn = tx.create();
        tx.edit::<Layout>(hover_btn)
            .width(Length::points(300.0))
            .height(Length::points(500.0))
            .flex_shrink(0.0);
        tx.edit::<Interaction>(hover_btn)
            .listen(InteractionEvent::Press);
        tx.set_children(wrap, &[hover_btn]);
        tx.set_children(sc, &[wrap]);

        let outside = tx.create();
        tx.edit::<Layout>(outside)
            .width(Length::points(300.0))
            .height(Length::points(80.0))
            .flex_shrink(0.0);
        tx.edit::<Interaction>(outside)
            .listen(InteractionEvent::Press);
        tx.set_children(NodeId::ROOT, &[sc, outside]);
        tx.commit_into(&mut changes);
        (sc, hover_btn, outside)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp);
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.scroll_content_size(&store, sc), Some((300.0, 500.0)));

    // Hovering `hover_btn` bubbles `:hover` to `wrap` (`display: contents -> none`), collapsing
    // scroll content height to the container's 120px height.
    let mut batch = EventBatchBuf::new();
    let _ = scene.resolve_mouse(&store, InteractionEvent::PointerMove, 20.0, 20.0, &mut batch);
    assert_eq!(
        scene.scroll_content_size(&store, sc),
        Some((300.0, 120.0)),
        "scroll bounds cache must invalidate on StateRules display: contents -> none"
    );
    let _ = scene.resolve_mouse(&store, InteractionEvent::PointerMove, 20.0, 160.0, &mut batch);
    assert_eq!(
        scene.scroll_content_size(&store, sc),
        Some((300.0, 500.0)),
        "scroll bounds cache must update when StateRules display: none -> contents restores"
    );
    let _ = (hover_btn, outside);

    // 2. StateRules `:focus` `direction: rtl` updates scroll bounds cache for RTL overflow.
    let mut d_store = NodeStore::new();
    d_store.set_realization_order(core_realization_order());
    let mut d_changes = ChangeSet::default();
    let d_sc = {
        let mut tx = d_store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Horizontal);
        let mut rtl_patch = RowPatch::new();
        rtl_patch.set(Layout::DIRECTION, Direction::Rtl);
        tx.edit::<Interaction>(sc).focusable(true);
        tx.set_resource(
            sc,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::FOCUS),
                rtl_patch,
            )])),
        );
        // Absolute child placed at `left: -150px`: ignored in LTR (rel_x + w = -50 < 200),
        // counted in RTL (`rect.width - min_x = 200 - (-150) = 350`)!
        let neg = tx.create();
        tx.edit::<Layout>(neg)
            .position(Position::Absolute)
            .inset_left(Length::points(-150.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(50.0));
        tx.set_children(sc, &[neg]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut d_changes);
        sc
    };
    let mut d_scene = LaidOutScene::new(TaffyStoreLayout::new());
    d_scene.set_viewport(vp);
    d_scene.commit_frame(&d_store, &d_changes);
    assert_eq!(d_scene.scroll_content_size(&d_store, d_sc), Some((200.0, 100.0)));

    let _ = d_scene.set_focus_in_store(&d_store, Some(d_sc), FocusModality::Keyboard);
    assert_eq!(
        d_scene.scroll_content_size(&d_store, d_sc),
        Some((350.0, 100.0)),
        "scroll bounds cache must invalidate on StateRules direction: rtl"
    );
    let _ = d_scene.set_focus_in_store(&d_store, None, FocusModality::Keyboard);
    assert_eq!(
        d_scene.scroll_content_size(&d_store, d_sc),
        Some((200.0, 100.0)),
        "scroll bounds cache must update when StateRules direction: rtl clears"
    );

    // 3. Post-layout `reconcile_in_tree_anchors_with_transform` invalidates scroll bounds cache.
    let mut a_store = NodeStore::new();
    let mut a_changes = ChangeSet::default();
    let (a_sc, anchor, tip) = {
        let mut tx = a_store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(150.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Responsive>(sc).anchor_flags(AnchorFlags::SCOPE_ALL);

        let anchor = tx.create();
        tx.edit::<Layout>(anchor)
            .width(Length::points(100.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        tx.edit::<Responsive>(anchor).anchor_name("target");

        // In-tree `position: fixed` anchor inside `sc` whose resolved position depends on the
        // transform callback passed to `reconcile_in_tree_anchors_with_transform`.
        let tip = tx.create();
        tx.edit::<Layout>(tip)
            .position(Position::Fixed)
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Responsive>(tip)
            .anchor_target("target")
            .anchor_placement(AnchorPlacement::Bottom);

        tx.set_children(sc, &[anchor, tip]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut a_changes);
        (sc, anchor, tip)
    };
    let mut a_scene = LaidOutScene::new(TaffyStoreLayout::new());
    a_scene.set_viewport(vp);
    a_scene.commit_frame(&a_store, &a_changes);
    assert_eq!(a_scene.scroll_content_size(&a_store, a_sc), Some((300.0, 150.0)));

    // Move `anchor` visually downward via an animated transform so `tip` repositions to y = 240
    // (bottom = 300 > 150), updating `tip`'s rect without running a store commit.
    a_scene.reconcile_in_tree_anchors_with_transform(&a_store, |id, base| {
        if id == anchor {
            Some(nativeview_tables::transform::Transform2D {
                translate_y: 200.0,
                ..Default::default()
            })
        } else {
            base
        }
    });
    let tip_rect = a_scene.layout_of(tip).unwrap();
    assert_eq!(tip_rect.y, 240.0);
    assert_eq!(
        a_scene.scroll_content_size(&a_store, a_sc),
        Some((300.0, 300.0)),
        "reconcile_in_tree_anchors_with_transform must invalidate scroll bounds cache when anchor rect changes"
    );
}

#[test]
fn wide_compact_vertical_and_tall_compact_horizontal_lists_pick_scroll_axis_and_cull() {
    // 1. Wide compact vertical list: 40 rows, width = 1000 > total_height = 640!
    let mut v_store = NodeStore::new();
    let mut v_changes = ChangeSet::default();
    let (v_sc, v_rows) = {
        let mut tx = v_store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(1000.0))
            .height(Length::points(160.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(1000.0))
            .height(Length::points(160.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        let mut rows = Vec::with_capacity(40);
        for _ in 0..40 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(1000.0))
                .height(Length::points(16.0))
                .flex_shrink(0.0);
            rows.push(r);
        }
        tx.set_children(sc, &rows);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut v_changes);
        (sc, rows)
    };
    let mut v_scene = LaidOutScene::new(TaffyStoreLayout::new());
    v_scene.set_viewport(Viewport {
        width: 1000.0,
        height: 160.0,
        scale_factor: 1.0,
    });
    v_scene.commit_frame(&v_store, &v_changes);
    let _ = v_scene.set_scroll_offset_clamped(&v_store, v_sc, 0.0, 160.0);
    let mut vis = Vec::new();
    let n = v_scene.for_each_visible_scroll_item(&v_store, v_sc, 0.0, |id| vis.push(id));
    assert_eq!(n, 10, "wide compact vertical list must pick VerticalAsc and cull to 10 rows");
    assert_eq!(&vis[..], &v_rows[10..20]);

    // 2. Symmetric tall compact horizontal list: 40 cols, height = 1000 > total_width = 640!
    let mut h_store = NodeStore::new();
    let mut h_changes = ChangeSet::default();
    let (h_sc, h_cols) = {
        let mut tx = h_store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(160.0))
            .height(Length::points(1000.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(160.0))
            .height(Length::points(1000.0))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Horizontal);
        let mut cols = Vec::with_capacity(40);
        for _ in 0..40 {
            let c = tx.create();
            tx.edit::<Layout>(c)
                .width(Length::points(16.0))
                .height(Length::points(1000.0))
                .flex_shrink(0.0);
            cols.push(c);
        }
        tx.set_children(sc, &cols);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut h_changes);
        (sc, cols)
    };
    let mut h_scene = LaidOutScene::new(TaffyStoreLayout::new());
    h_scene.set_viewport(Viewport {
        width: 160.0,
        height: 1000.0,
        scale_factor: 1.0,
    });
    h_scene.commit_frame(&h_store, &h_changes);
    let _ = h_scene.set_scroll_offset_clamped(&h_store, h_sc, 160.0, 0.0);
    vis.clear();
    let hn = h_scene.for_each_visible_scroll_item(&h_store, h_sc, 0.0, |id| vis.push(id));
    assert_eq!(hn, 10, "tall compact horizontal list must pick HorizontalAsc and cull to 10 cols");
    assert_eq!(&vis[..], &h_cols[10..20]);
}

#[test]
fn for_each_clipping_descendant_zero_alloc_over_64_siblings_and_skips_hoisted_overlay() {
    let vp = Viewport {
        width: 400.0,
        height: 400.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (real_clip, hoisted_clip_overlay) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        let mut kids = Vec::with_capacity(122);
        for _ in 0..120 {
            let k = tx.create();
            tx.edit::<Layout>(k)
                .width(Length::points(20.0))
                .height(Length::points(2.0))
                .flex_shrink(0.0);
            kids.push(k);
        }
        let real_clip = tx.create();
        tx.edit::<Layout>(real_clip)
            .width(Length::points(40.0))
            .height(Length::points(20.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(real_clip).overflow_y(Overflow::Hidden);
        kids.push(real_clip);

        // Open hoisted `Overlay` that clips overflow: Pass 1 skips `Overlay` children so
        // `for_each_clipping_descendant` must skip it too.
        let hoisted_clip_overlay = tx.create();
        tx.edit::<Layout>(hoisted_clip_overlay)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(hoisted_clip_overlay)
            .overflow_y(Overflow::Hidden);
        tx.edit::<Overlay>(hoisted_clip_overlay)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN);
        kids.push(hoisted_clip_overlay);

        tx.set_children(NodeId::ROOT, &kids);
        tx.commit_into(&mut changes);
        (real_clip, hoisted_clip_overlay)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp);
    scene.commit_frame(&store, &changes);

    // Warm cached stacking plan once.
    assert!(scene.has_clipping_descendant(&store, NodeId::ROOT));

    // Positive control for CountingAlloc.
    assert!(
        measure_allocs(|| std::hint::black_box(vec![1u8; 64])).1.allocs > 0,
        "CountingAlloc positive control must observe heap allocation"
    );

    let mut found = [NodeId::NULL; 4];
    let mut found_len = 0usize;
    let (count, stats) = measure_allocs(|| {
        scene.for_each_clipping_descendant(&store, NodeId::ROOT, |id| {
            found[found_len] = id;
            found_len += 1;
        })
    });
    assert_eq!(
        stats.allocs, 0,
        "120 unclipped direct children + 1 clipper must not overflow inline stack or allocate, got {stats:?}"
    );
    assert_eq!(count, 1, "hoisted Overlay must be skipped");
    assert_eq!(found[0], real_clip);
    assert_ne!(found[0], hoisted_clip_overlay);
}

#[test]
fn for_each_visible_scroll_item_visits_split_block_text_content_once() {
    let vp = Viewport {
        width: 300.0,
        height: 120.0,
        scale_factor: 1.0,
    };

    for row_count in [10usize, 48usize] {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (sc, rows) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .display(Display::Block)
                .width(Length::points(300.0))
                .height(Length::points(120.0));
            let sc = tx.create();
            tx.edit::<Layout>(sc)
                .display(Display::Block)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(300.0))
                .height(Length::points(120.0))
                .flex_shrink(0.0);
            tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
            let mut rows = Vec::with_capacity(row_count);
            for i in 0..row_count {
                let r = tx.create();
                tx.edit::<Layout>(r)
                    .display(Display::Block)
                    .width(Length::points(300.0))
                    .height(Length::points(30.0))
                    .flex_shrink(0.0);
                tx.edit::<TextContent>(r).text(&format!("Line {i}"));
                rows.push(r);
            }
            tx.set_children(sc, &rows);
            tx.set_children(NodeId::ROOT, &[sc]);
            tx.commit_into(&mut changes);
            (sc, rows)
        };

        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(vp);
        scene.commit_frame(&store, &changes);

        let mut vis = Vec::new();
        let n = scene.for_each_visible_scroll_item(&store, sc, 0.0, |id| vis.push(id));
        assert_eq!(
            n, 4,
            "row_count={row_count}: 120px viewport / 30px split TextContent rows must visit 4 unique items, got {vis:?}"
        );
        assert_eq!(&vis[..], &rows[0..4]);
    }
}
