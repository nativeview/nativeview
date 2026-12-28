//! Integration & edge-case tests for CSS `position: sticky` in `LaidOutScene`:
//! top/bottom/left/right clamping, stacked section headers, direct-child-of-scroller,
//! nested sticky, nested scroll containers, RTL horizontal sticky, `overflow: hidden` blocking
//! vs `overflow: clip` pass-through, transformed ancestors, hit-testing, and 0-alloc hot paths.

use std::hint::black_box;

use nativeview_abi::InteractionEvent;
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Direction, FlexDirection, Interaction, Layout, Overflow, Position, Scroll, ScrollAxes,
    Transform, Visual, register_core_tables,
};
use nativeview_test_support::measure_allocs;

fn make_store() -> NodeStore {
    register_core_tables();
    NodeStore::new()
}

fn make_scene(store: &NodeStore, changes: &ChangeSet, w: f32, h: f32) -> LaidOutScene<TaffyStoreLayout> {
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: w,
        height: h,
        scale_factor: 1.0,
    });
    scene.commit_frame(store, changes);
    scene
}

fn assert_near(actual: f32, expected: f32, label: &str) {
    assert!(
        (actual - expected).abs() <= 0.5,
        "{label}: expected {expected}, got {actual}"
    );
}

#[test]
fn sticky_stacked_section_headers_and_hit_testing() {
    let mut store = make_store();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(300.0))
        .height(Length::points(200.0));

    let scroller = tx.create();
    tx.edit::<Layout>(scroller)
        .width(Length::points(300.0))
        .height(Length::points(200.0))
        .flex_direction(FlexDirection::Column);
    tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
    tx.edit::<Visual>(scroller).overflow_y(Overflow::Scroll);

    let make_section = |tx: &mut nativeview_store::Transaction<'_>, h_body: f32| -> (NodeId, NodeId, NodeId) {
        let sec = tx.create();
        tx.edit::<Layout>(sec)
            .width(Length::points(300.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);

        let header = tx.create();
        tx.edit::<Layout>(header)
            .position(Position::Sticky)
            .inset_top(Length::points(0.0))
            .width(Length::points(300.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        tx.edit::<Interaction>(header).listen(InteractionEvent::Press);

        let body = tx.create();
        tx.edit::<Layout>(body)
            .width(Length::points(300.0))
            .height(Length::points(h_body))
            .flex_shrink(0.0);
        tx.edit::<Interaction>(body).listen(InteractionEvent::Press);

        tx.set_children(sec, &[header, body]);
        (sec, header, body)
    };

    let (sec1, hdr1, body1) = make_section(&mut tx, 260.0); // sec1 y=[0..300]
    let (sec2, hdr2, body2) = make_section(&mut tx, 260.0); // sec2 y=[300..600]
    tx.set_children(scroller, &[sec1, sec2]);
    tx.set_children(NodeId::ROOT, &[scroller]);
    tx.commit_into(&mut changes);

    let mut scene = make_scene(&store, &changes, 300.0, 200.0);

    // At scroll_y = 100: hdr1 stuck at visual y=0..40 (dy=+100), hdr2 still below at y=300 (dy=0).
    scene.set_scroll_offset_clamped(&store, scroller, 0.0, 100.0);
    assert_near(scene.compute_sticky_delta(&store, hdr1).1, 100.0, "hdr1 sy=100");
    assert_near(scene.compute_sticky_delta(&store, hdr2).1, 0.0, "hdr2 sy=100");
    assert_eq!(scene.hit_test(&store, 50.0, 20.0), Some(hdr1));
    assert_eq!(scene.hit_test(&store, 50.0, 60.0), Some(body1));

    // At scroll_y = 280: hdr1 pushed out by sec1 bottom (cb_max_y = 300 - 40 = 260 -> visual y = -20..20).
    scene.set_scroll_offset_clamped(&store, scroller, 0.0, 280.0);
    assert_near(scene.compute_sticky_delta(&store, hdr1).1, 260.0, "hdr1 pushed out sy=280");
    assert_near(scene.compute_sticky_delta(&store, hdr2).1, 0.0, "hdr2 approaching sy=280");
    assert_eq!(scene.hit_test(&store, 50.0, 10.0), Some(hdr1));
    assert_eq!(scene.hit_test(&store, 50.0, 30.0), Some(hdr2));

    // At scroll_y = 350: hdr1 offscreen, hdr2 stuck at top (dy=+50).
    scene.set_scroll_offset_clamped(&store, scroller, 0.0, 350.0);
    assert_near(scene.compute_sticky_delta(&store, hdr2).1, 50.0, "hdr2 stuck sy=350");
    assert_eq!(scene.hit_test(&store, 50.0, 20.0), Some(hdr2));
    assert_eq!(scene.hit_test(&store, 50.0, 60.0), Some(body2));

    // Zero steady-state allocations on compute_sticky_delta.
    let ((), stats) = measure_allocs(|| {
        for _ in 0..64 {
            black_box(scene.compute_sticky_delta(&store, hdr2));
        }
    });
    assert_eq!(stats.allocs, 0, "compute_sticky_delta must allocate 0 bytes");
}

#[test]
fn sticky_direct_child_of_scroller_uses_scrollable_content_extent() {
    let mut store = make_store();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(300.0))
        .height(Length::points(200.0));

    let scroller = tx.create();
    tx.edit::<Layout>(scroller)
        .width(Length::points(300.0))
        .height(Length::points(200.0))
        .flex_direction(FlexDirection::Column);
    tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
    tx.edit::<Visual>(scroller).overflow_y(Overflow::Scroll);

    let header = tx.create();
    tx.edit::<Layout>(header)
        .position(Position::Sticky)
        .inset_top(Length::points(0.0))
        .width(Length::points(300.0))
        .height(Length::points(40.0))
        .flex_shrink(0.0);

    let tall_body = tx.create();
    tx.edit::<Layout>(tall_body)
        .width(Length::points(300.0))
        .height(Length::points(1960.0))
        .flex_shrink(0.0);

    tx.set_children(scroller, &[header, tall_body]);
    tx.set_children(NodeId::ROOT, &[scroller]);
    tx.commit_into(&mut changes);

    let mut scene = make_scene(&store, &changes, 300.0, 200.0);
    // Scroll to 500: direct child of 200px viewport with 2000px content must stick at dy=500 (NOT capped at 160!).
    scene.set_scroll_offset_clamped(&store, scroller, 0.0, 500.0);
    assert_near(
        scene.compute_sticky_delta(&store, header).1,
        500.0,
        "direct child of scroller clamps to scrollable content extent",
    );
    let ((), stats) = measure_allocs(|| {
        for _ in 0..32 {
            black_box(scene.compute_sticky_delta(&store, header));
        }
    });
    assert_eq!(stats.allocs, 0, "direct-child sticky delta must allocate 0 bytes");
}

#[test]
fn sticky_overflow_hidden_blocks_while_overflow_clip_passes_through() {
    let mut store = make_store();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(300.0))
        .height(Length::points(200.0));

    let scroller = tx.create();
    tx.edit::<Layout>(scroller)
        .width(Length::points(300.0))
        .height(Length::points(200.0))
        .flex_direction(FlexDirection::Column);
    tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
    tx.edit::<Visual>(scroller).overflow_y(Overflow::Scroll);

    let hidden_wrap = tx.create();
    tx.edit::<Layout>(hidden_wrap)
        .width(Length::points(300.0))
        .height(Length::points(300.0))
        .flex_direction(FlexDirection::Column)
        .flex_shrink(0.0);
    tx.edit::<Visual>(hidden_wrap).overflow_y(Overflow::Hidden);

    let hidden_sticky = tx.create();
    tx.edit::<Layout>(hidden_sticky)
        .position(Position::Sticky)
        .inset_top(Length::points(0.0))
        .width(Length::points(300.0))
        .height(Length::points(40.0))
        .flex_shrink(0.0);
    tx.set_children(hidden_wrap, &[hidden_sticky]);

    let clip_wrap = tx.create();
    tx.edit::<Layout>(clip_wrap)
        .width(Length::points(300.0))
        .height(Length::points(300.0))
        .flex_direction(FlexDirection::Column)
        .flex_shrink(0.0);
    tx.edit::<Visual>(clip_wrap).overflow_y(Overflow::Clip);

    let clip_sticky = tx.create();
    tx.edit::<Layout>(clip_sticky)
        .position(Position::Sticky)
        .inset_top(Length::points(0.0))
        .width(Length::points(300.0))
        .height(Length::points(40.0))
        .flex_shrink(0.0);
    tx.set_children(clip_wrap, &[clip_sticky]);

    tx.set_children(scroller, &[hidden_wrap, clip_wrap]);
    tx.set_children(NodeId::ROOT, &[scroller]);
    tx.commit_into(&mut changes);

    let mut scene = make_scene(&store, &changes, 300.0, 200.0);
    scene.set_scroll_offset_clamped(&store, scroller, 0.0, 120.0);
    assert_near(
        scene.compute_sticky_delta(&store, hidden_sticky).1,
        0.0,
        "overflow:hidden traps sticky",
    );

    scene.set_scroll_offset_clamped(&store, scroller, 0.0, 380.0);
    assert_near(
        scene.compute_sticky_delta(&store, clip_sticky).1,
        80.0,
        "overflow:clip passes through to outer scroller",
    );
}

#[test]
fn sticky_nested_sticky_and_nested_scroll_and_transformed_ancestor() {
    let mut store = make_store();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(300.0))
        .height(Length::points(200.0));

    let outer_scroll = tx.create();
    tx.edit::<Layout>(outer_scroll)
        .width(Length::points(300.0))
        .height(Length::points(200.0))
        .flex_direction(FlexDirection::Column);
    tx.edit::<Scroll>(outer_scroll).axes(ScrollAxes::Vertical);
    tx.edit::<Visual>(outer_scroll).overflow_y(Overflow::Scroll);

    let tf_wrap = tx.create();
    tx.edit::<Layout>(tf_wrap)
        .width(Length::points(300.0))
        .height(Length::points(500.0))
        .flex_direction(FlexDirection::Column)
        .flex_shrink(0.0);
    tx.edit::<Transform>(tf_wrap).translate_x(4.0);

    let outer_sticky = tx.create();
    tx.edit::<Layout>(outer_sticky)
        .position(Position::Sticky)
        .inset_top(Length::points(0.0))
        .width(Length::points(300.0))
        .height(Length::points(100.0))
        .flex_direction(FlexDirection::Column)
        .flex_shrink(0.0);

    let pad_top = tx.create();
    tx.edit::<Layout>(pad_top)
        .width(Length::points(300.0))
        .height(Length::points(10.0))
        .flex_shrink(0.0);

    let inner_sticky = tx.create();
    tx.edit::<Layout>(inner_sticky)
        .position(Position::Sticky)
        .inset_top(Length::points(20.0))
        .width(Length::points(300.0))
        .height(Length::points(30.0))
        .flex_shrink(0.0);

    tx.set_children(outer_sticky, &[pad_top, inner_sticky]);
    tx.set_children(tf_wrap, &[outer_sticky]);

    let inner_scroll = tx.create();
    tx.edit::<Layout>(inner_scroll)
        .width(Length::points(300.0))
        .height(Length::points(120.0))
        .flex_direction(FlexDirection::Column)
        .flex_shrink(0.0);
    tx.edit::<Scroll>(inner_scroll).axes(ScrollAxes::Vertical);
    tx.edit::<Visual>(inner_scroll).overflow_y(Overflow::Scroll);

    let inner_content = tx.create();
    tx.edit::<Layout>(inner_content)
        .width(Length::points(300.0))
        .height(Length::points(300.0))
        .flex_direction(FlexDirection::Column)
        .flex_shrink(0.0);
    let inner_scroll_sticky = tx.create();
    tx.edit::<Layout>(inner_scroll_sticky)
        .position(Position::Sticky)
        .inset_top(Length::points(5.0))
        .width(Length::points(300.0))
        .height(Length::points(25.0))
        .flex_shrink(0.0);
    tx.set_children(inner_content, &[inner_scroll_sticky]);
    tx.set_children(inner_scroll, &[inner_content]);

    tx.set_children(outer_scroll, &[tf_wrap, inner_scroll]);
    tx.set_children(NodeId::ROOT, &[outer_scroll]);
    tx.commit_into(&mut changes);

    let mut scene = make_scene(&store, &changes, 300.0, 200.0);
    scene.set_scroll_offset_clamped(&store, outer_scroll, 0.0, 200.0);
    assert_near(
        scene.compute_sticky_delta(&store, outer_sticky).1,
        200.0,
        "outer_sticky under transformed ancestor",
    );
    assert_near(
        scene.compute_sticky_delta(&store, inner_sticky).1,
        10.0,
        "inner_sticky relative to already-shifted outer_sticky",
    );
    assert_near(
        scene.compute_sticky_delta(&store, inner_scroll_sticky).1,
        5.0,
        "inner_scroll_sticky clamps to inner_scroll (top:5 at sy=0)",
    );

    scene.set_scroll_offset_clamped(&store, inner_scroll, 0.0, 80.0);
    assert_near(
        scene.compute_sticky_delta(&store, inner_scroll_sticky).1,
        85.0,
        "inner_scroll_sticky tracks inner_scroll sy=80",
    );
    let ((), stats) = measure_allocs(|| {
        for _ in 0..32 {
            black_box(scene.compute_sticky_delta(&store, inner_sticky));
        }
    });
    assert_eq!(stats.allocs, 0, "nested sticky delta must allocate 0 bytes");
}

#[test]
fn sticky_three_level_chain_and_all_auto_intermediate_ancestor() {
    let mut store = make_store();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(300.0))
        .height(Length::points(200.0));

    let scroller = tx.create();
    tx.edit::<Layout>(scroller)
        .width(Length::points(300.0))
        .height(Length::points(200.0))
        .flex_direction(FlexDirection::Column);
    tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
    tx.edit::<Visual>(scroller).overflow_y(Overflow::Scroll);

    let track = tx.create();
    tx.edit::<Layout>(track)
        .width(Length::points(300.0))
        .height(Length::points(600.0))
        .flex_direction(FlexDirection::Column)
        .flex_shrink(0.0);

    // Level A: top=0 (h=180)
    let a = tx.create();
    tx.edit::<Layout>(a)
        .position(Position::Sticky)
        .inset_top(Length::points(0.0))
        .width(Length::points(300.0))
        .height(Length::points(180.0))
        .flex_direction(FlexDirection::Column)
        .flex_shrink(0.0);

    // All-auto intermediate sticky wrapper (must not sever cumulative displacement from A!)
    let auto_mid = tx.create();
    tx.edit::<Layout>(auto_mid)
        .position(Position::Sticky)
        .width(Length::points(300.0))
        .height(Length::points(160.0))
        .flex_direction(FlexDirection::Column)
        .flex_shrink(0.0);

    let pad_a = tx.create();
    tx.edit::<Layout>(pad_a)
        .width(Length::points(300.0))
        .height(Length::points(10.0))
        .flex_shrink(0.0);

    // Level B: top=20 (y=10, h=120) -> shifts +10 relative to A
    let b = tx.create();
    tx.edit::<Layout>(b)
        .position(Position::Sticky)
        .inset_top(Length::points(20.0))
        .width(Length::points(300.0))
        .height(Length::points(120.0))
        .flex_direction(FlexDirection::Column)
        .flex_shrink(0.0);

    let pad_b = tx.create();
    tx.edit::<Layout>(pad_b)
        .width(Length::points(300.0))
        .height(Length::points(10.0))
        .flex_shrink(0.0);

    // Level C: top=45 (y=20, shifted by A(+200)+B(+10)=+210 -> y=230, wants 245 -> +15)
    let c = tx.create();
    tx.edit::<Layout>(c)
        .position(Position::Sticky)
        .inset_top(Length::points(45.0))
        .width(Length::points(300.0))
        .height(Length::points(30.0))
        .flex_shrink(0.0);

    tx.set_children(b, &[pad_b, c]);
    tx.set_children(auto_mid, &[pad_a, b]);
    tx.set_children(a, &[auto_mid]);
    tx.set_children(track, &[a]);
    tx.set_children(scroller, &[track]);
    tx.set_children(NodeId::ROOT, &[scroller]);
    tx.commit_into(&mut changes);

    let mut scene = make_scene(&store, &changes, 300.0, 200.0);
    scene.set_scroll_offset_clamped(&store, scroller, 0.0, 200.0);
    assert_near(scene.compute_sticky_delta(&store, a).1, 200.0, "level A at sy=200");
    assert_near(scene.compute_sticky_delta(&store, auto_mid).1, 0.0, "all-auto intermediate stays 0");
    assert_near(scene.compute_sticky_delta(&store, b).1, 10.0, "level B receives A shift across all-auto");
    assert_near(scene.compute_sticky_delta(&store, c).1, 15.0, "level C receives A+B shift outermost-first");
}

#[test]
fn sticky_virtual_top_spacer_aligns_with_published_visual_shift() {
    let mut store = make_store();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(300.0)).height(Length::points(200.0));
    let scroller = tx.create();
    tx.edit::<Layout>(scroller)
        .width(Length::points(300.0))
        .height(Length::points(200.0))
        .flex_direction(FlexDirection::Column);
    tx.edit::<Scroll>(scroller)
        .axes(ScrollAxes::Vertical)
        .virtual_total_height(Some(2000.0))
        .virtual_top_spacer(Some(400.0));
    tx.edit::<Visual>(scroller).overflow_y(Overflow::Scroll);

    let header = tx.create();
    tx.edit::<Layout>(header)
        .position(Position::Sticky)
        .inset_top(Length::points(0.0))
        .width(Length::points(300.0))
        .height(Length::points(40.0))
        .flex_shrink(0.0);
    let body = tx.create();
    tx.edit::<Layout>(body)
        .width(Length::points(300.0))
        .height(Length::points(1200.0))
        .flex_shrink(0.0);
    tx.set_children(scroller, &[header, body]);
    tx.set_children(NodeId::ROOT, &[scroller]);
    tx.commit_into(&mut changes);

    let mut scene = make_scene(&store, &changes, 300.0, 200.0);
    // Raw scroll_y = 550 with virtual_top_spacer = 400 -> visual shift = 150 -> sticky dy = 150!
    scene.set_scroll_offset_clamped(&store, scroller, 0.0, 550.0);
    assert_near(
        scene.compute_sticky_delta(&store, header).1,
        150.0,
        "sticky aligns with visual_shift (550 - 400 = 150)",
    );

    // Increase virtual_top_spacer from 400 -> 500 while pinned at raw scroll_y = 550:
    // CSS scroll anchoring adjusts raw scroll_y by +100 (550 -> 650) so visual_shift stays 150.
    let mut c2 = ChangeSet::default();
    {
        let mut tx2 = store.tx();
        tx2.edit::<Scroll>(scroller).virtual_top_spacer(Some(500.0));
        tx2.commit_into(&mut c2);
    }
    scene.commit_frame(&store, &c2);
    assert_near(
        scene.scroll_offset(scroller).1,
        650.0,
        "scroll anchoring shifts raw scroll_y by +100 when virtual_top_spacer grows 400 -> 500",
    );
    assert_near(
        scene.compute_sticky_delta(&store, header).1,
        150.0,
        "anchored virtual_top_spacer growth preserves visual_shift (650 - 500 = 150) without sticky jump",
    );

    // At raw scroll_y = 550 with virtual_top_spacer = 500, visual_shift = 50 -> sticky dy = 50.
    scene.set_scroll_offset_clamped(&store, scroller, 0.0, 550.0);
    assert_near(
        scene.compute_sticky_delta(&store, header).1,
        50.0,
        "sticky delta tracks updated virtual_top_spacer at fixed raw offset (550 - 500 = 50)",
    );
}

#[test]
fn sticky_rtl_horizontal_and_2d_bottom_insets() {
    let mut store = make_store();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(200.0))
        .height(Length::points(200.0));

    let scroller = tx.create();
    tx.edit::<Layout>(scroller)
        .width(Length::points(200.0))
        .height(Length::points(200.0))
        .direction(Direction::Rtl)
        .flex_direction(FlexDirection::Row);
    tx.edit::<Scroll>(scroller).axes(ScrollAxes::Both);
    tx.edit::<Visual>(scroller)
        .overflow_x(Overflow::Scroll)
        .overflow_y(Overflow::Scroll);

    let track = tx.create();
    tx.edit::<Layout>(track)
        .width(Length::points(600.0))
        .height(Length::points(500.0))
        .direction(Direction::Rtl)
        .flex_direction(FlexDirection::Row)
        .flex_shrink(0.0);

    let sticky_badge = tx.create();
    tx.edit::<Layout>(sticky_badge)
        .position(Position::Sticky)
        .inset_right(Length::points(10.0))
        .inset_bottom(Length::points(12.0))
        .width(Length::points(60.0))
        .height(Length::points(30.0))
        .flex_shrink(0.0);

    let spacer = tx.create();
    tx.edit::<Layout>(spacer)
        .width(Length::points(540.0))
        .height(Length::points(500.0))
        .flex_shrink(0.0);

    tx.set_children(track, &[sticky_badge, spacer]);
    tx.set_children(scroller, &[track]);
    tx.set_children(NodeId::ROOT, &[scroller]);
    tx.commit_into(&mut changes);

    let mut scene = make_scene(&store, &changes, 200.0, 200.0);
    let badge_rect: LayoutRect = scene.layout_of(sticky_badge).expect("badge rect");
    let track_rect: LayoutRect = scene.layout_of(track).expect("track rect");

    // RTL scroll_x is negative in [-max_x, 0]: scroll left by 150px -> sx = -150, sy = 0.
    // Badge starts at y=0, height=30, bottom:12 -> wants y <= 200-12-30=158 -> stays at dy=0 at sy=0.
    scene.set_scroll_offset_clamped(&store, scroller, -150.0, 0.0);
    let (dx, dy) = scene.compute_sticky_delta(&store, sticky_badge);
    let visual_right = badge_rect.x + dx + badge_rect.width - (-150.0);
    let clamped_min = track_rect.x + badge_rect.width - (-150.0);
    let expected_right = (200.0 - 10.0_f32).max(clamped_min);
    assert_near(visual_right, expected_right, "RTL sticky right edge follows viewport");
    assert_near(dy, 0.0, "bottom:12 does not pull down when already above threshold");

    // With sticky footer at y=470 in 500px track: scroll_y=0 pulls footer UP to visual y=200-12-30=158 (dy=-312).
    let mut store2 = make_store();
    let mut changes2 = ChangeSet::default();
    let mut tx2 = store2.tx();
    tx2.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(200.0))
        .height(Length::points(200.0));
    let sc2 = tx2.create();
    tx2.edit::<Layout>(sc2)
        .width(Length::points(200.0))
        .height(Length::points(200.0))
        .flex_direction(FlexDirection::Column);
    tx2.edit::<Scroll>(sc2).axes(ScrollAxes::Vertical);
    tx2.edit::<Visual>(sc2).overflow_y(Overflow::Scroll);
    let top_sp = tx2.create();
    tx2.edit::<Layout>(top_sp)
        .width(Length::points(200.0))
        .height(Length::points(470.0))
        .flex_shrink(0.0);
    let footer = tx2.create();
    tx2.edit::<Layout>(footer)
        .position(Position::Sticky)
        .inset_bottom(Length::points(12.0))
        .width(Length::points(200.0))
        .height(Length::points(30.0))
        .flex_shrink(0.0);
    let wrap2 = tx2.create();
    tx2.edit::<Layout>(wrap2)
        .width(Length::points(200.0))
        .height(Length::points(500.0))
        .flex_direction(FlexDirection::Column)
        .flex_shrink(0.0);
    tx2.set_children(wrap2, &[top_sp, footer]);
    tx2.set_children(sc2, &[wrap2]);
    tx2.set_children(NodeId::ROOT, &[sc2]);
    tx2.commit_into(&mut changes2);

    let scene2 = make_scene(&store2, &changes2, 200.0, 200.0);
    assert_near(
        scene2.compute_sticky_delta(&store2, footer).1,
        -312.0,
        "bottom:12 pulls footer up at sy=0",
    );
}
