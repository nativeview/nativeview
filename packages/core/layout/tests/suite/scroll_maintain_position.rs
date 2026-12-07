//! Comprehensive unit, edge-case, and zero-alloc tests for `ScrollView`
//! `maintainVisibleContentPosition` (RN #29466, #35049, #55545, #58187, #58912, #60263).

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Direction, Display, FlexDirection, Layout, MaintainVisibleContentPosition, OverflowAnchor,
    Position, Scroll, ScrollAxes, register_core_tables,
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

    // 3. Full `commit_frame` warm path (scrolled) must perform 0 heap allocations.
    let mut full_commit_allocs = 0usize;
    for i in 0..16u32 {
        let h = if i % 2 == 0 { 48.0 } else { 68.0 };
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(rows[2]).height(Length::points(h));
            tx.commit_into(&mut changes);
        }
        let (outcome, a) = count_allocs(|| scene.commit_frame(&store, &changes));
        assert!(outcome.layout_ran);
        full_commit_allocs += a;
    }
    assert_eq!(
        full_commit_allocs, 0,
        "warm maintainVisibleContentPosition full commit_frame must perform 0 allocs, saw {full_commit_allocs}"
    );

    // 4. Unscrolled (`scroll_y == 0.0`) `maintain_nodes` path under `commit_frame` must perform 0 allocs.
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 0.0);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(rows[0]).height(Length::points(52.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let mut unscrolled_allocs = 0usize;
    for i in 0..16u32 {
        let h = if i % 2 == 0 { 40.0 } else { 64.0 };
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(rows[0]).height(Length::points(h));
            tx.commit_into(&mut changes);
        }
        let (_, a) = count_allocs(|| scene.commit_frame(&store, &changes));
        unscrolled_allocs += a;
    }
    assert_eq!(
        unscrolled_allocs, 0,
        "unscrolled maintain_nodes full commit_frame must perform 0 allocs, saw {unscrolled_allocs}"
    );

    // 5. Steady-state prepend (recycling a pre-existing tail node to head) under `commit_frame` == 0 allocs.
    let mut order = rows;
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 400.0);
    // Warm up one recycle commit so Taffy's child-reorder buffers are warm.
    let moved = order.pop().unwrap();
    order.insert(0, moved);
    {
        let mut tx = store.tx();
        tx.set_children(scroller, &order);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let mut prepend_allocs = 0usize;
    for _ in 0..8 {
        let moved = order.pop().unwrap();
        order.insert(0, moved);
        {
            let mut tx = store.tx();
            tx.set_children(scroller, &order);
            tx.commit_into(&mut changes);
        }
        let (outcome, a) = count_allocs(|| scene.commit_frame(&store, &changes));
        assert!(outcome.layout_ran);
        prepend_allocs += a;
    }
    assert_eq!(
        prepend_allocs, 0,
        "steady-state prepend commit_frame must perform 0 allocs, saw {prepend_allocs}"
    );
}

#[test]
fn maintain_rtl_horizontal_prepend_partial_resize_and_threshold() {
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
            .flex_direction(FlexDirection::Row)
            .direction(Direction::Rtl);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Horizontal)
            .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(0)));
        let mut items = Vec::new();
        for _ in 0..10 {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(100.0))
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

    // 1. At scroll_x == 0.0 (RTL leading/right edge), prepending 60px item moves scroll_x to -60.0.
    let first = items[0];
    let before_x = visual_pos(&scene, scroller, first).0;
    {
        let mut tx = store.tx();
        let head = tx.create();
        tx.edit::<Layout>(head)
            .width(Length::points(60.0))
            .height(Length::points(120.0))
            .flex_shrink(0.0);
        items.insert(0, head);
        tx.set_children(scroller, &items);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!(
        (visual_pos(&scene, scroller, first).0 - before_x).abs() < 1e-3,
        "RTL scroll_x==0 prepend must preserve visual x"
    );
    assert!(
        (scene.scroll_offset(scroller).0 - (-60.0)).abs() < 1e-2,
        "RTL scroll_x should advance negatively: got {}",
        scene.scroll_offset(scroller).0
    );

    // 2. RN #58912 RTL partial anchor: scroll to -120.0 so items[1] ([140..240]) is partially past
    // the right (leading) edge of viewport [-120..180] and items[2] ([40..140]) is visible.
    let _ = scene.set_scroll_offset_clamped(&store, scroller, -120.0, 0.0);
    let item2_before = visual_pos(&scene, scroller, items[2]).0;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(items[1]).width(Length::points(150.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!(
        (visual_pos(&scene, scroller, items[2]).0 - item2_before).abs() < 1e-3,
        "RTL partial anchor growth must keep trailing content pinned"
    );
    assert!((scene.scroll_offset(scroller).0 - (-170.0)).abs() < 1e-2);

    // 3. RTL autoscroll_to_top_threshold: within 15px of right leading edge (-10.0) snaps to 0.0.
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroller).set_maintain_visible_content_position(Some(
            MaintainVisibleContentPosition::new(0).autoscroll_to_top_threshold(15.0),
        ));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.set_scroll_offset_clamped(&store, scroller, -10.0, 0.0);
    {
        let mut tx = store.tx();
        let head = tx.create();
        tx.edit::<Layout>(head)
            .width(Length::points(50.0))
            .height(Length::points(120.0))
            .flex_shrink(0.0);
        items.insert(0, head);
        tx.set_children(scroller, &items);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!(
        scene.scroll_offset(scroller).0.abs() < 1e-3,
        "RTL prepend within autoscroll threshold must snap to 0.0, got {}",
        scene.scroll_offset(scroller).0
    );
}

#[test]
fn maintain_topologies_one_item_out_of_flow_nested_wrappers_and_header_list() {
    register_core_tables();

    // Topology 1: 1-item list whose single item has nested child boxes -> prepending a 2nd item
    // must keep the 1st item pinned (not mistake the 1st item for a list wrapper).
    {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (sc, item0) = {
            let mut tx = store.tx();
            let sc = tx.create();
            let item0 = tx.create();
            let sub_a = tx.create();
            let sub_b = tx.create();
            tx.edit::<Layout>(NodeId::ROOT).width(Length::points(300.0)).height(Length::points(300.0));
            tx.edit::<Layout>(sc).width(Length::points(300.0)).height(Length::points(300.0)).flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(sc)
                .axes(ScrollAxes::Vertical)
                .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(0)));
            tx.edit::<Layout>(item0).width(Length::points(300.0)).height(Length::points(300.0)).flex_shrink(0.0);
            tx.edit::<Layout>(sub_a).width(Length::points(40.0)).height(Length::points(40.0));
            tx.edit::<Layout>(sub_b).width(Length::points(100.0)).height(Length::points(40.0));
            tx.set_children(item0, &[sub_a, sub_b]);
            tx.set_children(sc, &[item0]);
            tx.set_children(NodeId::ROOT, &[sc]);
            tx.commit_into(&mut changes);
            (sc, item0)
        };
        let mut scene = make_scene(300.0, 300.0);
        scene.commit_frame(&store, &changes);
        let before_y = visual_pos(&scene, sc, item0).1;
        {
            let mut tx = store.tx();
            let new_item = tx.create();
            tx.edit::<Layout>(new_item).width(Length::points(300.0)).height(Length::points(80.0)).flex_shrink(0.0);
            tx.set_children(sc, &[new_item, item0]);
            tx.commit_into(&mut changes);
        }
        scene.commit_frame(&store, &changes);
        assert!((visual_pos(&scene, sc, item0).1 - before_y).abs() < 1e-3);
        assert!((scene.scroll_offset(sc).1 - 80.0).abs() < 1e-2);
    }

    // Topology 2: Single wrapper + out-of-flow (Position::Absolute) + Display::None siblings,
    // AND nested wrappers (`ScrollView > Outer > Inner > [items]`).
    {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (sc, inner, mut items) = {
            let mut tx = store.tx();
            let sc = tx.create();
            let fab = tx.create();
            let hidden = tx.create();
            let outer = tx.create();
            let inner = tx.create();
            tx.edit::<Layout>(NodeId::ROOT).width(Length::points(300.0)).height(Length::points(300.0));
            tx.edit::<Layout>(sc).width(Length::points(300.0)).height(Length::points(300.0)).flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(sc)
                .axes(ScrollAxes::Vertical)
                .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(1)));
            tx.edit::<Layout>(fab).position(Position::Absolute).width(Length::points(48.0)).height(Length::points(48.0));
            tx.edit::<Layout>(hidden).display(Display::None).width(Length::points(300.0)).height(Length::points(20.0));
            tx.edit::<Layout>(outer).width(Length::points(300.0)).flex_direction(FlexDirection::Column).flex_shrink(0.0);
            tx.edit::<Layout>(inner).width(Length::points(300.0)).flex_direction(FlexDirection::Column).flex_shrink(0.0);
            let mut items = Vec::new();
            for _ in 0..8 {
                let it = tx.create();
                tx.edit::<Layout>(it).width(Length::points(300.0)).height(Length::points(50.0)).flex_shrink(0.0);
                items.push(it);
            }
            tx.set_children(inner, &items);
            tx.set_children(outer, &[inner]);
            tx.set_children(sc, &[fab, hidden, outer]);
            tx.set_children(NodeId::ROOT, &[sc]);
            tx.commit_into(&mut changes);
            (sc, inner, items)
        };
        let mut scene = make_scene(300.0, 300.0);
        scene.commit_frame(&store, &changes);
        // Header (items[0]) grows 50 -> 110; min_index=1 must skip items[0] and pin items[1].
        let anchor = items[1];
        let before_y = visual_pos(&scene, sc, anchor).1;
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(items[0]).height(Length::points(110.0));
            tx.commit_into(&mut changes);
        }
        scene.commit_frame(&store, &changes);
        assert!((visual_pos(&scene, sc, anchor).1 - before_y).abs() < 1e-3);
        assert!((scene.scroll_offset(sc).1 - 60.0).abs() < 1e-2);
        let _ = &mut items;
        let _ = inner;
    }

    // Topology 3: `[Header, ListColumn > [items]]` where ListColumn overflows viewport ->
    // recursive descent must anchor an item inside `ListColumn` rather than `ListColumn` itself.
    {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (sc, list_col, mut items) = {
            let mut tx = store.tx();
            let sc = tx.create();
            let header = tx.create();
            let list_col = tx.create();
            tx.edit::<Layout>(NodeId::ROOT).width(Length::points(300.0)).height(Length::points(200.0));
            tx.edit::<Layout>(sc).width(Length::points(300.0)).height(Length::points(200.0)).flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(sc)
                .axes(ScrollAxes::Vertical)
                .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(0)));
            tx.edit::<Layout>(header).width(Length::points(300.0)).height(Length::points(40.0)).flex_shrink(0.0);
            tx.edit::<Layout>(list_col).width(Length::points(300.0)).flex_direction(FlexDirection::Column).flex_shrink(0.0);
            let mut items = Vec::new();
            for _ in 0..10 {
                let it = tx.create();
                tx.edit::<Layout>(it).width(Length::points(300.0)).height(Length::points(50.0)).flex_shrink(0.0);
                items.push(it);
            }
            tx.set_children(list_col, &items);
            tx.set_children(sc, &[header, list_col]);
            tx.set_children(NodeId::ROOT, &[sc]);
            tx.commit_into(&mut changes);
            (sc, list_col, items)
        };
        let mut scene = make_scene(300.0, 200.0);
        scene.commit_frame(&store, &changes);
        let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 140.0);
        let anchor = items[2];
        let before_y = visual_pos(&scene, sc, anchor).1;
        {
            let mut tx = store.tx();
            let head = tx.create();
            tx.edit::<Layout>(head).width(Length::points(300.0)).height(Length::points(65.0)).flex_shrink(0.0);
            items.insert(0, head);
            tx.set_children(list_col, &items);
            tx.commit_into(&mut changes);
        }
        scene.commit_frame(&store, &changes);
        assert!((visual_pos(&scene, sc, anchor).1 - before_y).abs() < 1e-3);
        assert!((scene.scroll_offset(sc).1 - 205.0).abs() < 1e-2);
    }
}

#[test]
fn maintain_both_axes_zero_area_rejection_reset_survival_and_virtual_spacer() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (sc, mut items) = {
        let mut tx = store.tx();
        let sc = tx.create();
        let zero_w = tx.create();
        let zero_h = tx.create();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(200.0)).height(Length::points(200.0));
        tx.edit::<Layout>(sc).width(Length::points(200.0)).height(Length::points(200.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Both)
            .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(0)));
        tx.edit::<Layout>(zero_w).width(Length::points(0.0)).height(Length::points(50.0)).flex_shrink(0.0);
        tx.edit::<Layout>(zero_h).width(Length::points(300.0)).height(Length::points(0.0)).flex_shrink(0.0);
        let mut items = vec![zero_w, zero_h];
        for _ in 0..8 {
            let it = tx.create();
            tx.edit::<Layout>(it).width(Length::points(300.0)).height(Length::points(50.0)).flex_shrink(0.0);
            items.push(it);
        }
        tx.set_children(sc, &items);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, items)
    };

    let mut scene = make_scene(200.0, 200.0);
    scene.commit_frame(&store, &changes);

    // 1. On `ScrollAxes::Both`, zero-area children (`width == 0` or `height == 0`) must be skipped
    // so `items[2]` is anchored: growing `zero_w` (0x50 -> 0x100) pushes `items[2]` down 50px!
    let anchor = items[2];
    let before_y = visual_pos(&scene, sc, anchor).1;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(items[0]).height(Length::points(100.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((visual_pos(&scene, sc, anchor).1 - before_y).abs() < 1e-3);
    assert!((scene.scroll_offset(sc).1 - 50.0).abs() < 1e-2);

    // 2. `LaidOutScene::reset()` must lazily re-seed `maintain_nodes` from live `Scroll` rows.
    scene.reset();
    let empty = ChangeSet::default();
    scene.commit_frame(&store, &empty);
    assert_eq!(scene.scroll_offset(sc), (0.0, 0.0));
    let before_reset_y = visual_pos(&scene, sc, anchor).1;
    {
        let mut tx = store.tx();
        let head = tx.create();
        tx.edit::<Layout>(head).width(Length::points(300.0)).height(Length::points(75.0)).flex_shrink(0.0);
        items.insert(0, head);
        tx.set_children(sc, &items);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!((visual_pos(&scene, sc, anchor).1 - before_reset_y).abs() < 1e-3);
    assert!((scene.scroll_offset(sc).1 - 75.0).abs() < 1e-2);

    // 3. `virtual_top_spacer` delta must compensate scroll_y so virtualized content stays visually locked.
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(sc)
            .virtual_total_height(Some(3000.0))
            .virtual_top_spacer(Some(1000.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 1050.0);
    let vis_before = scene.visual_scroll_shift(&store, sc).1;
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(sc).virtual_top_spacer(Some(1240.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!(
        (scene.scroll_offset(sc).1 - 1290.0).abs() < 1e-2,
        "virtual_top_spacer +240 must advance scroll_y from 1050 to 1290, got {}",
        scene.scroll_offset(sc).1
    );
    assert!((scene.visual_scroll_shift(&store, sc).1 - vis_before).abs() < 1e-2);
}

#[test]
fn maintain_thousand_item_list_binary_search_and_hint_avoid_linear_scan() {
    use std::cell::Cell;
    use nativeview_engine::LayoutRect;
    use nativeview_layout::store_find_maintain_anchor;

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (sc, items) = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        let mut items = Vec::with_capacity(1000);
        for _ in 0..1000 {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(300.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            items.push(n);
        }
        tx.set_children(sc, &items);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, items)
    };

    // Simulate a 1,000-item list scrolled to item 600 (y = 24,000..24,400).
    let vp = LayoutRect {
        x: 0.0,
        y: 24_000.0,
        width: 300.0,
        height: 400.0,
    };
    let pos_map: std::collections::HashMap<NodeId, usize> =
        items.iter().enumerate().map(|(i, &id)| (id, i)).collect();

    // 1. Cold lookup (no hint): binary search finds items[600] in O(log N) <= 16 rect reads!
    let reads = Cell::new(0usize);
    let found = store_find_maintain_anchor(
        &store,
        sc,
        vp,
        false,
        true,
        false,
        0,
        None,
        |_| true,
        |id| {
            reads.set(reads.get() + 1);
            let idx = *pos_map.get(&id)?;
            Some(LayoutRect {
                x: 0.0,
                y: (idx as f32) * 40.0,
                width: 300.0,
                height: 40.0,
            })
        },
    );
    assert_eq!(found.map(|(id, _)| id), Some(items[600]));
    assert!(
        reads.get() <= 16,
        "binary search over 1,000 items must use <= 16 rect reads, used {}",
        reads.get()
    );

    // 2. Warm lookup with cached hint: finds items[600] in O(1) <= 2 rect reads!
    reads.set(0);
    let found_hint = store_find_maintain_anchor(
        &store,
        sc,
        vp,
        false,
        true,
        false,
        0,
        Some(items[600]),
        |_| true,
        |id| {
            reads.set(reads.get() + 1);
            let idx = *pos_map.get(&id)?;
            Some(LayoutRect {
                x: 0.0,
                y: (idx as f32) * 40.0,
                width: 300.0,
                height: 40.0,
            })
        },
    );
    assert_eq!(found_hint.map(|(id, _)| id), Some(items[600]));
    assert!(
        reads.get() <= 2,
        "cached hint lookup must use <= 2 rect reads, used {}",
        reads.get()
    );
}
