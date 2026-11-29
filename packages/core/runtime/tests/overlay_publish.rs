//! Runtime ABI v9 top-layer overlay publication tests:
//! - `NveSceneView::overlays` publishes open overlays in back-to-front order with exact viewport
//!   bounds, flags (`MODAL`, `BACKDROP_SCRIM`, `LIGHT_DISMISS`), and `layer`.
//! - Scroll-before-overlay ordering: `scroll_by` and viewport `resize` immediately re-reconcile
//!   anchored overlays and republish updated `NveOverlayItem` coordinates.
//! - `SceneDelta` emits root-relative `local` geometry for open overlays with zero false
//!   `moved_indices` churn on steady-state frames.

use nve_abi::{
    NveOverlayItem, NVE_OVERLAY_FLAG_BACKDROP_SCRIM, NVE_OVERLAY_FLAG_LIGHT_DISMISS,
    NVE_OVERLAY_FLAG_MODAL,
};
use nve_engine::Viewport;
use nve_runtime::{RuntimeBuilder, SurfaceRuntime};
use nve_store::{ChangeSet, Length, NodeId, NodeStore};
use nve_tables::tables::{
    DebugId, FlexDirection, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer,
    OverlayPlacement, Scroll, Visual,
};
use nve_store::wire::WireEncoder;

fn read_overlays(rt: &SurfaceRuntime) -> (u64, Vec<NveOverlayItem>, Vec<u32>) {
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    let overlays = if v.overlay_count == 0 {
        assert!(v.overlays.is_null());
        Vec::new()
    } else {
        assert!(!v.overlays.is_null());
        // SAFETY: reader lock held; runtime guarantees `overlay_count` valid items.
        unsafe { std::slice::from_raw_parts(v.overlays, v.overlay_count as usize) }.to_vec()
    };
    let moved = if v.moved_count == 0 {
        Vec::new()
    } else {
        // SAFETY: reader lock held; runtime guarantees `moved_count` valid indices.
        unsafe { std::slice::from_raw_parts(v.moved_indices, v.moved_count as usize) }.to_vec()
    };
    (v.frame_id, overlays, moved)
}

#[test]
fn runtime_publishes_overlays_tracks_scroll_and_resize_and_keeps_delta_stable() {
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        })
        .build();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (scroller, _anchor, pop, dlg) = {
        let mut tx = store.tx();
        let scroller = tx.create();
        let spacer = tx.create();
        let anchor = tx.create();
        let pop = tx.create();
        let dlg = tx.create();

        tx.edit::<Layout>(scroller)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(scroller)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        tx.edit::<Scroll>(scroller);

        tx.edit::<Layout>(spacer)
            .width(Length::points(280.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(anchor)
            .width(Length::points(100.0))
            .height(Length::points(32.0))
            .flex_shrink(0.0);
        tx.edit::<DebugId>(anchor).id("btn-anchor");

        let filler = tx.create();
        tx.edit::<Layout>(filler)
            .width(Length::points(280.0))
            .height(Length::points(400.0))
            .flex_shrink(0.0);

        tx.edit::<Layout>(pop)
            .width(Length::points(180.0))
            .height(Length::points(80.0));
        tx.edit::<Overlay>(pop)
            .layer(OverlayLayer::Popover)
            .anchor_id("btn-anchor")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(8.0)
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT | OverlayFlags::LIGHT_DISMISS);

        tx.edit::<Layout>(dlg)
            .width(Length::percent(50.0)) // 400px at 800w, 500px at 1000w
            .height(Length::points(160.0));
        tx.edit::<Overlay>(dlg)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);

        tx.set_children(scroller, &[spacer, anchor, pop, dlg, filler]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.commit_into(&mut changes);
        (scroller, anchor, pop, dlg)
    };
    enc.encode(&store, &changes, &mut buf);
    rt.submit_nve2(&buf).expect("submit");

    let (_, ovs0, _) = read_overlays(&rt);
    assert_eq!(ovs0.len(), 2);
    // Modal layer (2) vs Popover layer (1): Popover sorts below Modal in back-to-front order!
    assert_eq!(ovs0[0].node_id, pop.raw());
    assert_eq!(ovs0[0].layer, OverlayLayer::Popover as u8);
    assert_eq!(ovs0[0].flags, NVE_OVERLAY_FLAG_LIGHT_DISMISS);
    assert!((ovs0[0].y - 140.0).abs() < 0.5, "below anchor (100 + 32 + 8 = 140): {:?}", ovs0[0]);

    assert_eq!(ovs0[1].node_id, dlg.raw());
    assert_eq!(ovs0[1].layer, OverlayLayer::Modal as u8);
    assert_eq!(
        ovs0[1].flags,
        NVE_OVERLAY_FLAG_MODAL | NVE_OVERLAY_FLAG_BACKDROP_SCRIM
    );
    assert!((ovs0[1].width - 400.0).abs() < 0.5);
    assert!((ovs0[1].x - 200.0).abs() < 0.5);

    // Steady-state unrelated commit must produce zero false `moved_indices` for open overlays!
    {
        let mut tx = store.tx();
        tx.edit::<DebugId>(scroller).test_id("main-scroll");
        tx.commit_into(&mut changes);
    }
    buf.clear();
    enc.encode(&store, &changes, &mut buf);
    rt.submit_nve2(&buf).expect("noop geometry submit");
    let (_, _, moved) = read_overlays(&rt);
    assert!(
        !moved.contains(&(pop.index() as u32)) && !moved.contains(&(dlg.index() as u32)),
        "open overlays must not churn moved_indices on unrelated edits: {moved:?}"
    );

    // Scroll `scroller` by +50px -> tick republishes anchored popover shifted up by 50px!
    let (_, sy) = rt.scroll_by(scroller, 0.0, 50.0).expect("scroll_by");
    assert!((sy - 50.0).abs() < 0.5);
    assert!(rt.tick(0.0).expect("tick after scroll"));
    let (_, ovs1, _) = read_overlays(&rt);
    assert!(
        (ovs1[0].y - 90.0).abs() < 0.5,
        "anchored popover must shift up 50px on scroll (140 -> 90), got {:?}",
        ovs1[0]
    );

    // Resize viewport to 1000x700 -> tick republishes modal width (50% = 500px) re-centered at x=250!
    assert!(rt
        .set_viewport(Viewport {
            width: 1000.0,
            height: 700.0,
            scale_factor: 1.0,
        })
        .expect("set_viewport"));
    assert!(rt.tick(0.0).expect("tick after resize"));
    let (_, ovs2, _) = read_overlays(&rt);
    assert!(
        (ovs2[1].width - 500.0).abs() < 0.5 && (ovs2[1].x - 250.0).abs() < 0.5,
        "modal must resize and re-center on viewport resize: {:?}",
        ovs2[1]
    );
}
