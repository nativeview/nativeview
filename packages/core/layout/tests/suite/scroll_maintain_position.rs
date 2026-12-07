//! Comprehensive unit, edge-case, and zero-alloc tests for `ScrollView`
//! `maintainVisibleContentPosition` (RN #29466, #35049, #55545, #58187, #58912, #60263).

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Display, FlexDirection, Layout, MaintainVisibleContentPosition, OverflowAnchor, Position,
    Scroll, ScrollAxes, register_core_tables,
};
use nativeview_test_support::count_allocs;

fn make_scene(width: f32, height: f32) -> LaidOutScene<TaffyStoreLayout> {
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width,
        height,
        scale_factor: 1.0,
    });
    scene
}

fn visual_pos(scene: &LaidOutScene<TaffyStoreLayout>, scroller: NodeId, item: NodeId) -> (f32, f32) {
    let sr = scene.layout_of(scroller).expect("scroller layout");
    let ir = scene.layout_of(item).expect("item layout");
    let (sx, sy) = scene.scroll_offset(scroller);
    ((ir.x - sr.x) - sx, (ir.y - sr.y) - sy)
}

#[test]
fn maintain_vertical_prepend_1_5_50_items_keeps_exact_visual_y() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, mut items) = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(0)));
        let mut items = Vec::new();
        for _ in 0..20 {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(300.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            items.push(item);
        }
        tx.set_children(sc, &items);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, items)
    };

    let mut scene = make_scene(300.0, 300.0);
    scene.commit_frame(&store, &changes);

    // 1. Even starting at scroll_y == 0.0 (no autoscroll threshold), prepending 1 item keeps items[0] at visual y = 0!
    let first_item = items[0];
    assert_eq!(scene.scroll_offset(scroller), (0.0, 0.0));
    assert!((visual_pos(&scene, scroller, first_item).1 - 0.0).abs() < 1e-3);

    for (count, h) in [(1usize, 45.0f32), (5, 32.0), (50, 24.0)] {
        let anchor = items[0];
        let before_y = visual_pos(&scene, scroller, anchor).1;
        let prev_sy = scene.scroll_offset(scroller).1;
        {
            let mut tx = store.tx();
            let mut prepended = Vec::with_capacity(count + items.len());
            for _ in 0..count {
                let n = tx.create();
                tx.edit::<Layout>(n)
                    .width(Length::points(300.0))
                    .height(Length::points(h))
                    .flex_shrink(0.0);
                prepended.push(n);
            }
            prepended.extend_from_slice(&items);
            items = prepended;
            tx.set_children(scroller, &items);
            tx.commit_into(&mut changes);
        }
        scene.commit_frame(&store, &changes);
        let after_y = visual_pos(&scene, scroller, anchor).1;
        let expected_sy = prev_sy + (count as f32) * h;
        assert!(
            (after_y - before_y).abs() < 1e-3,
            "prepend {count} items must preserve exact visual y (before={before_y}, after={after_y})"
        );
        assert!(
            (scene.scroll_offset(scroller).1 - expected_sy).abs() < 1e-2,
            "scroll_y should advance by prepended height: expected {expected_sy}, got {}",
            scene.scroll_offset(scroller).1
        );
    }
}

#[test]
fn maintain_horizontal_prepend_keeps_exact_visual_x() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, mut items) = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(120.0))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(120.0))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Horizontal)
            .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(0)));
        let mut items = Vec::new();
        for _ in 0..12 {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(80.0))
                .height(Length::points(120.0))
                .flex_shrink(0.0);
            items.push(item);
        }
        tx.set_children(sc, &items);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, items)
    };

    let mut scene = make_scene(300.0, 120.0);
    scene.commit_frame(&store, &changes);
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 160.0, 0.0);
    let anchor = items[2];
    let before_x = visual_pos(&scene, scroller, anchor).0;

    {
        let mut tx = store.tx();
        let mut prepended = Vec::new();
        for _ in 0..5 {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(60.0))
                .height(Length::points(120.0))
                .flex_shrink(0.0);
            prepended.push(n);
        }
        prepended.extend_from_slice(&items);
        items = prepended;
        tx.set_children(scroller, &items);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let after_x = visual_pos(&scene, scroller, anchor).0;
    assert!((after_x - before_x).abs() < 1e-3);
    assert!((scene.scroll_offset(scroller).0 - 460.0).abs() < 1e-2);
}

#[test]
fn maintain_resizing_above_and_partially_above_anchor_rn58912() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, items) = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(0)));
        let mut items = Vec::new();
        for _ in 0..10 {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(300.0))
                .height(Length::points(100.0))
                .flex_shrink(0.0);
            items.push(item);
        }
        tx.set_children(sc, &items);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, items)
    };

    let mut scene = make_scene(300.0, 300.0);
    scene.commit_frame(&store, &changes);

    // Scroll to y=120: items[0] is [0..100] (above), items[1] is [100..200] (partially above,
    // bottom visible at visual y=80), items[2] is [200..300] (visual y=80..180).
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 120.0);
    let item2_before = visual_pos(&scene, scroller, items[2]).1;
    assert!((item2_before - 80.0).abs() < 1e-3);

    // 1. Resize item above viewport (items[0]: 100 -> 175) -> items[2] stays at visual y=80!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(items[0]).height(Length::points(175.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((visual_pos(&scene, scroller, items[2]).1 - item2_before).abs() < 1e-3);
    assert!((scene.scroll_offset(scroller).1 - 195.0).abs() < 1e-2);

    // 2. RN #58912: Grow partially-above anchor (items[1]: 100 -> 160) -> items[2] stays at visual y=80!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(items[1]).height(Length::points(160.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((visual_pos(&scene, scroller, items[2]).1 - item2_before).abs() < 1e-3);
    assert!((scene.scroll_offset(scroller).1 - 255.0).abs() < 1e-2);

    // 3. Shrink partially-above anchor (items[1]: 160 -> 110) -> items[2] stays at visual y=80!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(items[1]).height(Length::points(110.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((visual_pos(&scene, scroller, items[2]).1 - item2_before).abs() < 1e-3);
    assert!((scene.scroll_offset(scroller).1 - 205.0).abs() < 1e-2);

    // 4. When anchor's TOP edge IS visible inside the viewport (scroll_y=175, items[1].y=175),
    // expanding items[1] grows downward without jumping scroll_y!
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 175.0);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(items[1]).height(Length::points(150.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((scene.scroll_offset(scroller).1 - 175.0).abs() < 1e-2);
    assert!((visual_pos(&scene, scroller, items[1]).1 - 0.0).abs() < 1e-3);
}

#[test]
fn maintain_min_index_skips_header_and_clipped_or_zero_size_items_rn55545_rn58187() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, wrapper, header, zero_row, hidden_row, mut rows) = {
        let mut tx = store.tx();
        let sc = tx.create();
        let wrap = tx.create();
        let header = tx.create();
        let zero_row = tx.create();
        let hidden_row = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        // Single wrapper child inside ScrollView + min_index_for_visible = 1 skips header at index 0.
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(1)));
        tx.edit::<Layout>(wrap)
            .width(Length::points(300.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Layout>(header)
            .width(Length::points(300.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(zero_row)
            .width(Length::points(300.0))
            .height(Length::points(0.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(hidden_row)
            .width(Length::points(300.0))
            .height(Length::points(50.0))
            .display(Display::None)
            .flex_shrink(0.0);
        let mut rows = Vec::new();
        for _ in 0..8 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(300.0))
                .height(Length::points(50.0))
                .flex_shrink(0.0);
            rows.push(r);
        }
        let mut all = vec![header, zero_row, hidden_row];
        all.extend_from_slice(&rows);
        tx.set_children(wrap, &all);
        tx.set_children(sc, &[wrap]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, wrap, header, zero_row, hidden_row, rows)
    };

    let mut scene = make_scene(300.0, 300.0);
    scene.commit_frame(&store, &changes);

    // Header (index 0) grows from 40 -> 90; zero_row (height 0) and hidden_row (Display::None)
    // must be skipped so rows[0] is the anchor and stays pinned at visual y = 40!
    let anchor = rows[0];
    let before_y = visual_pos(&scene, scroller, anchor).1;
    assert!((before_y - 40.0).abs() < 1e-3);

    {
        let mut tx = store.tx();
        tx.edit::<Layout>(header).height(Length::points(90.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((visual_pos(&scene, scroller, anchor).1 - before_y).abs() < 1e-3);
    assert!((scene.scroll_offset(scroller).1 - 50.0).abs() < 1e-2);

    // Also prepend an item after header -> rows[0] still stays pinned at visual y = 40!
    {
        let mut tx = store.tx();
        let inserted = tx.create();
        tx.edit::<Layout>(inserted)
            .width(Length::points(300.0))
            .height(Length::points(60.0))
            .flex_shrink(0.0);
        rows.insert(0, inserted);
        let mut all = vec![header, zero_row, hidden_row];
        all.extend_from_slice(&rows);
        tx.set_children(wrapper, &all);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((visual_pos(&scene, scroller, anchor).1 - before_y).abs() < 1e-3);
    assert!((scene.scroll_offset(scroller).1 - 110.0).abs() < 1e-2);

    // Prepending a brand-new item BEFORE index 0 must not shift `min_index` onto `header`:
    // `header` is still previous-frame index 0 (skipped), so `rows[0]` (now at index 1) anchors!
    let prev_anchor = rows[0];
    let prev_anchor_y = visual_pos(&scene, scroller, prev_anchor).1;
    let prev_sy = scene.scroll_offset(scroller).1;
    {
        let mut tx = store.tx();
        let before_header = tx.create();
        tx.edit::<Layout>(before_header)
            .width(Length::points(300.0))
            .height(Length::points(45.0))
            .flex_shrink(0.0);
        let mut all = vec![before_header, header, zero_row, hidden_row];
        all.extend_from_slice(&rows);
        tx.set_children(wrapper, &all);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((visual_pos(&scene, scroller, prev_anchor).1 - prev_anchor_y).abs() < 1e-3);
    assert!((scene.scroll_offset(scroller).1 - (prev_sy + 45.0)).abs() < 1e-2);
}

#[test]
fn maintain_autoscroll_to_top_threshold_and_explicit_seek_precedence() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, mut items) = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .set_maintain_visible_content_position(Some(
                MaintainVisibleContentPosition::new(0).autoscroll_to_top_threshold(15.0),
            ));
        let mut items = Vec::new();
        for _ in 0..10 {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(300.0))
                .height(Length::points(50.0))
                .flex_shrink(0.0);
            items.push(item);
        }
        tx.set_children(sc, &items);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, items)
    };

    let mut scene = make_scene(300.0, 200.0);
    scene.commit_frame(&store, &changes);

    // 1. At scroll_y = 10.0 <= 15.0, appending below viewport (delta == 0) must NOT jump to 0!
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 10.0);
    {
        let mut tx = store.tx();
        let tail = tx.create();
        tx.edit::<Layout>(tail)
            .width(Length::points(300.0))
            .height(Length::points(50.0))
            .flex_shrink(0.0);
        items.push(tail);
        tx.set_children(scroller, &items);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((scene.scroll_offset(scroller).1 - 10.0).abs() < 1e-2);

    // 2. At scroll_y = 10.0 <= 15.0, prepending above viewport snaps to 0.0 (revealing new item)!
    {
        let mut tx = store.tx();
        let head = tx.create();
        tx.edit::<Layout>(head)
            .width(Length::points(300.0))
            .height(Length::points(60.0))
            .flex_shrink(0.0);
        items.insert(0, head);
        tx.set_children(scroller, &items);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((scene.scroll_offset(scroller).1 - 0.0).abs() < 1e-3);

    // 3. At scroll_y = 0.0 <= 15.0, prepending again stays pinned at 0.0!
    {
        let mut tx = store.tx();
        let head = tx.create();
        tx.edit::<Layout>(head)
            .width(Length::points(300.0))
            .height(Length::points(60.0))
            .flex_shrink(0.0);
        items.insert(0, head);
        tx.set_children(scroller, &items);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((scene.scroll_offset(scroller).1 - 0.0).abs() < 1e-3);

    // 4. Beyond threshold (scroll_y = 100.0 > 15.0), prepending anchors normally (100 -> 170)!
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 100.0);
    {
        let mut tx = store.tx();
        let head = tx.create();
        tx.edit::<Layout>(head)
            .width(Length::points(300.0))
            .height(Length::points(70.0))
            .flex_shrink(0.0);
        items.insert(0, head);
        tx.set_children(scroller, &items);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((scene.scroll_offset(scroller).1 - 170.0).abs() < 1e-2);

    // 5. Explicit `requested_scroll_seq` seek takes precedence over anchor delta.
    {
        let mut tx = store.tx();
        let head = tx.create();
        tx.edit::<Layout>(head)
            .width(Length::points(300.0))
            .height(Length::points(80.0))
            .flex_shrink(0.0);
        items.insert(0, head);
        tx.set_children(scroller, &items);
        tx.edit::<Scroll>(scroller)
            .requested_scroll_y(Some(20.0))
            .requested_scroll_seq(1);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((scene.scroll_offset(scroller).1 - 20.0).abs() < 1e-2);
}

#[test]
fn maintain_anchor_removal_hiding_unmount_and_edge_guards_rn60263() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, mut items) = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .maintain_visible_content_position(true)
            .autoscroll_to_top_threshold(Some(f32::NAN)); // NaN threshold must be ignored safely
        let mut items = Vec::new();
        for _ in 0..8 {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(300.0))
                .height(Length::points(50.0))
                .flex_shrink(0.0);
            items.push(item);
        }
        tx.set_children(sc, &items);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, items)
    };

    let mut scene = make_scene(300.0, 200.0);
    scene.commit_frame(&store, &changes);
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 100.0);

    // 1a. Removing `items[2]` before `commit_frame`: surviving visible neighbor (`items[3]`) is
    // anchored and stays pinned at its exact visual y = 50 (scroll_y 100 -> 50, zero jump).
    let next_visible = items[3];
    let next_before_y = visual_pos(&scene, scroller, next_visible).1;
    assert!((next_before_y - 50.0).abs() < 1e-3);
    let removed_anchor = items.remove(2);
    {
        let mut tx = store.tx();
        tx.set_children(scroller, &items);
        tx.remove(removed_anchor);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((visual_pos(&scene, scroller, next_visible).1 - next_before_y).abs() < 1e-3);
    assert!((scene.scroll_offset(scroller).1 - 50.0).abs() < 1e-2);

    // 1b. Captured anchor removed before `reconcile_scroll_offsets`: falls back to 0 delta cleanly.
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 100.0);
    scene.capture_scroll_anchors(&store);
    let captured_dead = items.remove(2);
    {
        let mut tx = store.tx();
        tx.set_children(scroller, &items);
        tx.remove(captured_dead);
        tx.commit_into(&mut changes);
    }
    let _ = scene.reconcile_scroll_offsets(&store);
    assert!((scene.scroll_offset(scroller).1 - 100.0).abs() < 1e-2);

    // 2. Captured anchor hidden via Display::None before `reconcile_scroll_offsets`: 0 delta.
    scene.commit_frame(&store, &changes);
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 100.0);
    scene.capture_scroll_anchors(&store);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(items[2]).display(Display::None);
        tx.commit_into(&mut changes);
    }
    let _ = scene.reconcile_scroll_offsets(&store);
    assert!((scene.scroll_offset(scroller).1 - 100.0).abs() < 1e-2);

    // 3. Zero-sized viewport guard: never produces NaN/Inf or panics.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(scroller).height(Length::points(0.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let (sx, sy) = scene.scroll_offset(scroller);
    assert!(sx.is_finite() && sy.is_finite());

    // 4. Unmounting the scroll container cleans up all scroll & maintain state (RN #60263).
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(scroller);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!(!scene.scroll_offsets().contains(scroller));
    assert_eq!(scene.scroll_offset(scroller), (0.0, 0.0));

    // Subsequent capture on clean scene does 0 work and 0 allocs.
    let (_, allocs) = count_allocs(|| scene.capture_scroll_anchors(&store));
    assert_eq!(allocs, 0);
}

#[test]
fn maintain_warm_frames_are_strictly_zero_alloc_both_disabled_and_active() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, rows) = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(sc)
            .width(Length::points(320.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .overflow_anchor(OverflowAnchor::None);
        let mut kids = Vec::with_capacity(64);
        for _ in 0..64 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(320.0))
                .height(Length::points(40.0))
                .position(Position::Relative)
                .flex_shrink(0.0);
            kids.push(r);
        }
        tx.set_children(sc, &kids);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, kids)
    };

    let mut scene = make_scene(320.0, 400.0);
    scene.commit_frame(&store, &changes);

    // 1. Disabled fast-path (no scroll offset, no maintain_visible_content_position): 0 allocs!
    let (_, disabled_allocs) = count_allocs(|| {
        for _ in 0..32 {
            scene.capture_scroll_anchors(&store);
        }
    });
    assert_eq!(
        disabled_allocs, 0,
        "disabled fast path must perform 0 allocations, saw {disabled_allocs}"
    );

    // 2. Enable maintainVisibleContentPosition, scroll mid-list, warm up 1 commit, then assert 0 allocs!
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroller).set_maintain_visible_content_position(Some(
            MaintainVisibleContentPosition::new(1).autoscroll_to_top_threshold(10.0),
        ));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 400.0);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(rows[2]).height(Length::points(60.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);

    let mut warm_allocs = 0usize;
    for i in 0..32u32 {
        let h = if i % 2 == 0 { 44.0 } else { 76.0 };
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(rows[2]).height(Length::points(h));
            tx.commit_into(&mut changes);
        }
        scene.layout_engine_mut().sync_changes(&store, &changes);
        let (_, cap_a) = count_allocs(|| scene.capture_scroll_anchors(&store));
        let vp = scene.viewport();
        let ran = scene
            .layout_engine_mut()
            .compute_layout_with_interaction(&store, NodeId::ROOT, vp, None);
        assert!(ran);
        let (changed_len, rec_a) = count_allocs(|| scene.reconcile_scroll_offsets(&store).len());
        assert_eq!(changed_len, 1);
        warm_allocs += cap_a + rec_a;
    }
    assert_eq!(
        warm_allocs, 0,
        "warm maintainVisibleContentPosition capture + reconcile must perform 0 heap allocs, saw {warm_allocs}"
    );
}
