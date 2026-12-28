//! Aligned `scroll_into_view` (nearest/start/center/end, cascaded `scroll_padding`,
//! overflow-only nested scroll ancestors, RTL horizontal reveal/thumbs/drag/fading-edge),
//! and zero-allocation resize-event dispatch tests.

use nativeview_abi::reveal::RevealAlign;
use nativeview_abi::{EventBatchBuf, LayoutEvent, ScrollEvent, SurfaceId, TimestampUs};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{
    LaidOutScene, ScrollInputKind, TaffyStoreLayout, scrollbar_thumb_drag_offset_rtl,
    scrollbar_thumbs_rtl,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    Direction, FlexDirection, Layout, Overflow, Responsive, Scroll, ScrollAxes, Visual,
    compute_fading_edge_extents_rtl, register_core_tables,
};
use nativeview_tables::{MediaQuery, RowPatch};
use nativeview_test_support::count_allocs;

fn make_scene(w: f32, h: f32) -> LaidOutScene<TaffyStoreLayout> {
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: w, height: h, scale_factor: 1.0 });
    scene
}

#[test]
fn scroll_into_view_aligned_respects_cascaded_scroll_padding_overflow_only_and_rtl() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (v_scroll, rows, h_rtl, h_items, overflow_only, ov_rows) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(600.0))
            .flex_direction(FlexDirection::Column);

        // 1. Vertical scroll container with responsive cascaded `scroll_padding_top/bottom`.
        let v_scroll = tx.create();
        tx.edit::<Layout>(v_scroll)
            .width(Length::points(200.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(v_scroll)
            .axes(ScrollAxes::Vertical)
            .scroll_padding_top(8)
            .scroll_padding_bottom(8);
        let mut pad_patch = RowPatch::new();
        pad_patch.set(Scroll::SCROLL_PADDING_TOP, 20u16);
        pad_patch.set(Scroll::SCROLL_PADDING_BOTTOM, 24u16);
        let rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::max_width(500)),
            pad_patch,
        )]);
        tx.edit::<Responsive>(v_scroll).style_rules(Some(&rules));
        let mut rows = Vec::new();
        for _ in 0..10 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(200.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            rows.push(r);
        }
        tx.set_children(v_scroll, &rows);

        // 2. RTL horizontal scroll container.
        let h_rtl = tx.create();
        tx.edit::<Layout>(h_rtl)
            .width(Length::points(200.0))
            .height(Length::points(60.0))
            .flex_direction(FlexDirection::Row)
            .direction(Direction::Rtl)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(h_rtl)
            .axes(ScrollAxes::Horizontal)
            .scroll_padding_left(12)
            .scroll_padding_right(16);
        let mut h_items = Vec::new();
        for _ in 0..6 {
            let it = tx.create();
            tx.edit::<Layout>(it)
                .width(Length::points(80.0))
                .height(Length::points(60.0))
                .flex_shrink(0.0);
            h_items.push(it);
        }
        tx.set_children(h_rtl, &h_items);

        // 3. Overflow-only scroll container (Visual::overflow_y = Auto, zero Scroll row).
        let overflow_only = tx.create();
        tx.edit::<Layout>(overflow_only)
            .width(Length::points(200.0))
            .height(Length::points(120.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Visual>(overflow_only).overflow_y(Overflow::Auto);
        let mut ov_rows = Vec::new();
        for _ in 0..8 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(200.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            ov_rows.push(r);
        }
        tx.set_children(overflow_only, &ov_rows);

        tx.set_children(NodeId::ROOT, &[v_scroll, h_rtl, overflow_only]);
        tx.commit_into(&mut changes);
        (v_scroll, rows, h_rtl, h_items, overflow_only, ov_rows)
    };
    let mut scene = make_scene(400.0, 600.0);
    scene.commit_frame(&store, &changes);

    // Row 5 spans y=[200..240]; cascaded bottom scroll_padding=24 -> view_y1=176 -> scroll_y=64.
    let r5 = scene.layout_of(rows[5]).unwrap();
    let moved = scene.scroll_into_view_box_aligned(
        &store,
        rows[5],
        r5,
        r5,
        RevealAlign::Nearest,
        RevealAlign::Nearest,
        |_, base| base,
        |_, base| base,
        |sc, id, x, y| {
            let (cx, cy, _) = sc.set_scroll_offset_clamped(&store, id, x, y);
            (cx, cy)
        },
        None,
    );
    assert!(moved);
    assert!((scene.scroll_offset(v_scroll).1 - 64.0).abs() < 0.5, "got {:?}", scene.scroll_offset(v_scroll));

    // Align Row 5 to Start: cascaded top padding=20 -> y0=200 aligns to 20 -> scroll_y=180.
    let _ = scene.scroll_into_view_box_aligned(
        &store,
        rows[5],
        r5,
        r5,
        RevealAlign::Nearest,
        RevealAlign::Start,
        |_, base| base,
        |_, base| base,
        |sc, id, x, y| {
            let (cx, cy, _) = sc.set_scroll_offset_clamped(&store, id, x, y);
            (cx, cy)
        },
        None,
    );
    assert!((scene.scroll_offset(v_scroll).1 - 180.0).abs() < 0.5, "got {:?}", scene.scroll_offset(v_scroll));

    // RTL horizontal container: scrolling to far-end item 5 produces negative scroll_x.
    let last_rtl = scene.layout_of(h_items[5]).unwrap();
    let moved_rtl = scene.scroll_into_view_box_aligned(
        &store,
        h_items[5],
        last_rtl,
        last_rtl,
        RevealAlign::Nearest,
        RevealAlign::Nearest,
        |_, base| base,
        |_, base| base,
        |sc, id, x, y| {
            let (cx, cy, _) = sc.set_scroll_offset_clamped(&store, id, x, y);
            (cx, cy)
        },
        None,
    );
    assert!(moved_rtl);
    assert!(
        scene.scroll_offset(h_rtl).0 < -100.0,
        "RTL horizontal reveal must scroll negative, got {:?}",
        scene.scroll_offset(h_rtl)
    );

    // Overflow-only container (no Scroll row) also reveals its offscreen child cleanly.
    let ov6 = scene.layout_of(ov_rows[6]).unwrap();
    let moved_ov = scene.scroll_into_view_box_aligned(
        &store,
        ov_rows[6],
        ov6,
        ov6,
        RevealAlign::Nearest,
        RevealAlign::Nearest,
        |_, base| base,
        |_, base| base,
        |sc, id, x, y| {
            let (cx, cy, _) = sc.set_scroll_offset_clamped(&store, id, x, y);
            (cx, cy)
        },
        None,
    );
    assert!(moved_ov && scene.scroll_offset(overflow_only).1 > 100.0);

    // InstantScrollPhysics respects RTL negative range [-max, 0].
    let _ = scene.set_scroll_offset_clamped(&store, h_rtl, -100.0, 0.0);
    let out = scene.apply_scroll_chain(&store, h_rtl, -10.0, 0.0, ScrollInputKind::Instant);
    assert!(out.consumed_x);
    assert!((scene.scroll_offset(h_rtl).0 - (-110.0)).abs() < 0.5);
}

#[test]
fn rtl_overlay_thumbs_drag_and_fading_edges_map_negative_offsets_accurately() {
    let vp = LayoutRect { x: 0.0, y: 0.0, width: 200.0, height: 100.0 };
    // At RTL start (sx = 0), horizontal thumb sits at right end; at sx = -400, sits at left end.
    let (v_rtl, h_start) = scrollbar_thumbs_rtl(vp, (0.0, 0.0), (600.0, 300.0), (0.0, 0.0), true);
    let (_, h_end) = scrollbar_thumbs_rtl(vp, (-400.0, 0.0), (600.0, 300.0), (0.0, 0.0), true);
    let vr = v_rtl.unwrap();
    let he = h_end.unwrap();
    assert!(vr.x < 10.0, "RTL vertical thumb sits on left edge");
    assert!(h_start.unwrap().x > he.x + 80.0, "RTL horizontal thumb moves right->left");
    assert!(
        he.x >= vr.x + vr.width,
        "RTL horizontal thumb ({}) must clear left-edge vertical thumb ({})",
        he.x,
        vr.x + vr.width
    );

    // Dragging left from start (sx = 0) yields a negative offset in [-400, 0].
    let dragged = scrollbar_thumb_drag_offset_rtl(vp, (600.0, 100.0), false, 0.0, -30.0, true);
    assert!(dragged < 0.0 && dragged >= -400.0, "RTL drag offset={dragged}");

    // Fading edges under RTL: at sx=0 (right start), right fade is 0 and left fade is active.
    assert_eq!(compute_fading_edge_extents_rtl(0.0, 600.0, 200.0, 24.0, true), (24.0, 0.0));
    assert_eq!(compute_fading_edge_extents_rtl(-400.0, 600.0, 200.0, 24.0, true), (0.0, 24.0));
    assert_eq!(compute_fading_edge_extents_rtl(-100.0, 600.0, 200.0, 24.0, true), (24.0, 24.0));
}

#[test]
fn resized_scroller_layout_event_dispatch_allocates_zero_bytes_in_steady_state() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let sc = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(300.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(200.0))
            .height(Length::points(150.0))
            .listen(LayoutEvent::Resize);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .listen(ScrollEvent::Scroll);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };
    let mut scene = make_scene(300.0, 300.0);
    scene.commit_frame(&store, &changes);
    let mut out = EventBatchBuf::with_capacity(16, 64);

    // Warm up scratch capacity across two resizes.
    for w in [220.0, 240.0] {
        let mut ch = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(sc).width(Length::points(w));
            tx.commit_into(&mut ch);
        }
        scene.commit_frame(&store, &ch);
        out.clear();
        let _ = scene.push_changed_layout_events(&store, &ch, SurfaceId::ROOT, TimestampUs(1), &mut out);
    }

    let mut ch = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(sc).width(Length::points(260.0));
        tx.commit_into(&mut ch);
    }
    scene.commit_frame(&store, &ch);
    out.clear();
    let (emitted, allocs) = count_allocs(|| {
        scene.push_changed_layout_events(&store, &ch, SurfaceId::ROOT, TimestampUs(2), &mut out)
    });
    assert!(emitted >= 1);
    assert_eq!(allocs, 0, "warm resize event dispatch for scroll listeners must be zero-alloc");
}

#[test]
fn scroll_into_view_and_keyboard_reveal_allocate_zero_bytes() {
    use nativeview_abi::keyboard::{KeyboardInsetFlags, KeyboardInsets};
    use nativeview_tables::tables::Position;

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (sc, field) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(800.0))
            .flex_direction(FlexDirection::Column);
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(400.0))
            .height(Length::points(800.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        let content = tx.create();
        tx.edit::<Layout>(content)
            .width(Length::points(400.0))
            .height(Length::points(1600.0))
            .flex_shrink(0.0);
        let field = tx.create();
        tx.edit::<Layout>(field)
            .position(Position::Absolute)
            .inset_left(Length::points(16.0))
            .inset_top(Length::points(620.0))
            .width(Length::points(280.0))
            .height(Length::points(44.0));
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.set_children(sc, &[content]);
        tx.set_children(content, &[field]);
        tx.commit_into(&mut changes);
        (sc, field)
    };
    let mut scene = make_scene(400.0, 800.0);
    scene.commit_frame(&store, &changes);
    let field_rect = scene.layout_of(field).expect("field layout");
    let kb = KeyboardInsets::new(300.0, 200, KeyboardInsetFlags::VISIBLE);

    // Positive control: prove CountingAlloc intercepts heap allocations.
    let (_probe, probe_allocs) = count_allocs(|| std::hint::black_box(Box::new(0xBEEFu64)));
    assert!(probe_allocs >= 1, "CountingAlloc positive control must observe allocation");

    // Warm pass.
    let _ = scene.scroll_into_view_box_aligned(
        &store,
        field,
        field_rect,
        field_rect,
        RevealAlign::Nearest,
        RevealAlign::Nearest,
        |_, tf| tf,
        |_, r| r,
        |s, id, x, y| {
            let (cx, cy, _) = s.set_scroll_offset_clamped(&store, id, x, y);
            (cx, cy)
        },
        None,
    );
    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 0.0);

    let (_moved, scroll_allocs) = count_allocs(|| {
        scene.scroll_into_view_box_aligned(
            &store,
            field,
            field_rect,
            field_rect,
            RevealAlign::Nearest,
            RevealAlign::Nearest,
            |_, tf| tf,
            |_, r| r,
            |s, id, x, y| {
                let (cx, cy, _) = s.set_scroll_offset_clamped(&store, id, x, y);
                (cx, cy)
            },
            None,
        )
    });
    assert_eq!(scroll_allocs, 0, "scroll_into_view_box_aligned must allocate 0 bytes");

    let (kb_moved, kb_allocs) = count_allocs(|| {
        scene.reveal_focused_above_keyboard(
            &store,
            field,
            800.0,
            kb,
            |_, tf| tf,
            |_, r| r,
            |s, id, x, y| {
                let (cx, cy, _) = s.set_scroll_offset_clamped(&store, id, x, y);
                (cx, cy)
            },
            None,
        )
    });
    assert!(kb_moved);
    assert_eq!(kb_allocs, 0, "reveal_focused_above_keyboard must allocate 0 bytes");
}
