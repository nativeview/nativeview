//! RTL pooled scroll physics, negative offset preservation, RTL paging snap, and modal-open
//! stretched drag spring recovery tests (split out of `gesture_and_chaining.rs`).

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, ScrollInputKind, ScrollTouchPhase, TaffyStoreLayout};
use nativeview_scroll_physics::PlatformScrollPhysics;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Direction, FlexDirection, Layout, Overlay, OverlayFlags, OverlayLayer, Position, Scroll,
    ScrollAxes, register_core_tables,
};

#[test]
fn rtl_pooled_physics_preserves_negative_offsets_paging_and_modal_recovery() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (h_rtl, modal) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        let h_rtl = tx.create();
        tx.edit::<Layout>(h_rtl)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row)
            .direction(Direction::Rtl);
        tx.edit::<Scroll>(h_rtl)
            .axes(ScrollAxes::Horizontal)
            .bounce(true);
        let wide = tx.create();
        tx.edit::<Layout>(wide)
            .width(Length::points(600.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0);
        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .position(Position::Fixed)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::empty());
        tx.set_children(h_rtl, &[wide]);
        tx.set_children(NodeId::ROOT, &[h_rtl, modal]);
        tx.commit_into(&mut changes);
        (h_rtl, modal)
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 200.0, height: 200.0, scale_factor: 1.0 });
    scene.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);

    // 1. Negative RTL drag & wheel stay in [-400, 0] (never snapped to 0!).
    let _ = scene.set_scroll_offset_clamped(&store, h_rtl, -100.0, 0.0);
    let out = scene.apply_scroll_chain(
        &store,
        h_rtl,
        -10.0,
        0.0,
        ScrollInputKind::SmoothPixels { phase: ScrollTouchPhase::Started, timestamp_ms: 10 },
    );
    assert!(out.consumed_x);
    assert!(
        (scene.scroll_offset(h_rtl).0 - (-110.0)).abs() < 0.5,
        "RTL negative drag must not snap to 0, got {:?}",
        scene.scroll_offset(h_rtl)
    );
    let _ = scene.apply_scroll_chain(
        &store,
        h_rtl,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels { phase: ScrollTouchPhase::Ended, timestamp_ms: 20 },
    );
    let _ = scene.apply_scroll_chain(&store, h_rtl, -30.0, 0.0, ScrollInputKind::DiscreteLines);
    for _ in 0..120 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 60.0);
        if !active {
            break;
        }
    }
    assert!(
        (scene.scroll_offset(h_rtl).0 - (-140.0)).abs() < 1.0,
        "RTL smooth wheel must settle at -140, got {:?}",
        scene.scroll_offset(h_rtl)
    );

    // 2. Stretch past boundary, then open a modal mid-drag: the stretched container recovers
    // cleanly via return spring instead of staying stranded in Dragging.
    let _ = scene.set_scroll_offset_clamped(&store, h_rtl, 0.0, 0.0);
    let _ = scene.apply_scroll_chain(
        &store,
        h_rtl,
        80.0,
        0.0,
        ScrollInputKind::SmoothPixels { phase: ScrollTouchPhase::Started, timestamp_ms: 100 },
    );
    assert!(scene.scroll_overscroll(h_rtl).0 > 5.0);
    let mut modal_open = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal).options(OverlayFlags::OPEN);
        tx.commit_into(&mut modal_open);
    }
    scene.commit_frame(&store, &modal_open);
    let _ = scene.apply_scroll_chain(
        &store,
        modal,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels { phase: ScrollTouchPhase::Moved, timestamp_ms: 120 },
    );
    assert!(scene.has_active_scroll_physics(), "released rubber-band must enter return spring");
    for _ in 0..180 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 60.0);
        if !active {
            break;
        }
    }
    assert!(
        scene.scroll_overscroll(h_rtl).0.abs() < 1e-3,
        "stretched scroll behind opened modal must return to rest"
    );

    // 3. RTL paging snaps to negative page boundaries (-200.0 for page 1), never back to 0.0!
    let mut paging_cs = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal).options(OverlayFlags::empty());
        tx.edit::<Scroll>(h_rtl).paging(true);
        tx.commit_into(&mut paging_cs);
    }
    scene.commit_frame(&store, &paging_cs);
    let _ = scene.set_scroll_offset_clamped(&store, h_rtl, 0.0, 0.0);
    let _ = scene.apply_scroll_chain(
        &store,
        h_rtl,
        -160.0,
        0.0,
        ScrollInputKind::SmoothPixels { phase: ScrollTouchPhase::Started, timestamp_ms: 200 },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        h_rtl,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels { phase: ScrollTouchPhase::Ended, timestamp_ms: 216 },
    );
    for _ in 0..180 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 60.0);
        if !active {
            break;
        }
    }
    assert!(
        (scene.scroll_offset(h_rtl).0 - (-200.0)).abs() < 1.5,
        "RTL paging drag to -160 must snap to page -200, got {:?}",
        scene.scroll_offset(h_rtl)
    );
}
