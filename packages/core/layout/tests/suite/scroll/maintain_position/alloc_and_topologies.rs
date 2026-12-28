use super::*;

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
    use nativeview_engine::LayoutRect;
    use nativeview_layout::{MaintainAnchorParams, ScrollAnchorBox, store_find_maintain_anchor};
    use nativeview_tables::tables::{Display, Position};
    use std::cell::Cell;

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (sc, items, nested) = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        let mut items = Vec::with_capacity(1000);
        let nested = tx.create();
        for i in 0..1000 {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(300.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            let child = if i == 599 { nested } else { tx.create() };
            tx.set_children(n, &[child]);
            items.push(n);
        }
        tx.set_children(sc, &items);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, items, nested)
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

    let wrapper_is_contents = Cell::new(false);
    let is_contents = |id| wrapper_is_contents.get() && id == items[599];
    let style_reads = Cell::new(0usize);
    let style_of = |id| {
        style_reads.set(style_reads.get() + 1);
        ScrollAnchorBox {
            display: if is_contents(id) { Display::Contents } else { Display::Flex },
            position: Position::Static,
            clips_overflow: false,
        }
    };

    let rect_reads = Cell::new(0usize);
    let params = MaintainAnchorParams {
        viewport: vp,
        allow_x: false,
        allow_y: true,
        is_rtl: false,
        min_index: nativeview_tables::tables::ScrollChildIndex(0),
        hint: None,
        monotonic_1d: true,
    };
    let rect_of = |id| {
        rect_reads.set(rect_reads.get() + 1);
        let y = if id == nested { 23_995.0 } else { *pos_map.get(&id)? as f32 * 40.0 };
        Some(LayoutRect { x: 0.0, y, width: 300.0, height: 40.0 })
    };
    let find = |params| {
        store_find_maintain_anchor(&store, sc, params, &style_of, is_contents, |_| true, rect_of)
            .map(|(id, _)| id)
    };

    assert_eq!(find(params), Some(items[600]));
    assert!(rect_reads.get() <= 16, "cold lookup used {} rect reads", rect_reads.get());
    assert!(style_reads.get() <= 16, "cold lookup used {} style reads", style_reads.get());

    rect_reads.set(0);
    style_reads.set(0);
    let params = MaintainAnchorParams { hint: Some(items[600]), ..params };
    assert_eq!(find(params), Some(items[600]));
    assert!(rect_reads.get() <= 2, "hint lookup used {} rect reads", rect_reads.get());
    assert!(style_reads.get() <= 2, "hint lookup used {} style reads", style_reads.get());

    // A computed contents wrapper ahead of the hint can contribute a visible earlier anchor.
    wrapper_is_contents.set(true);
    assert_eq!(find(params), Some(nested));
    assert_eq!(find(MaintainAnchorParams { min_index: nativeview_tables::tables::ScrollChildIndex(600), ..params }), Some(items[600]));
}
