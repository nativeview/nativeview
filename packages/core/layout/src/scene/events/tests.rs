use nativeview_abi::{EventBatchBuf, EventSet, LayoutEvent, SurfaceId, TimestampUs};
use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Display, Layout as NvLayout, register_core_tables};

use crate::{LaidOutScene, TaffyStoreLayout};

fn collect_events(batch: &EventBatchBuf) -> Vec<(NodeId, LayoutEvent, f32, f32)> {
    batch
        .as_validated()
        .iter()
        .filter_map(|e| Some((e.node(), e.layout_event()?, e.width(), e.height())))
        .collect()
}

#[test]
fn resize_slot_reuse_resubscribe_display_none_and_reset_adopt_store() {
    register_core_tables();
    let vp = Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp);

    // 1. Mount node `a` with Resize(200, 50).
    let a = {
        let mut tx = store.tx();
        let a = tx.create();
        tx.edit::<NvLayout>(a)
            .width(Length::points(200.0))
            .height(Length::points(50.0))
            .listeners(EventSet::one(LayoutEvent::Resize));
        tx.set_children(NodeId::ROOT, &[a]);
        tx.commit_into(&mut changes);
        a
    };
    scene.commit_frame(&store, &changes);
    let mut out = EventBatchBuf::new();
    scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
    assert_eq!(collect_events(&out), vec![(a, LayoutEvent::Resize, 200.0, 50.0)]);

    // 2. Unsubscribe -> resubscribe on the same live node WITHOUT changing size or layout.
    {
        let mut tx = store.tx();
        tx.edit::<NvLayout>(a).listeners(EventSet::EMPTY);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    out.clear();
    scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
    assert!(out.is_empty());

    {
        let mut tx = store.tx();
        tx.edit::<NvLayout>(a).listeners(EventSet::one(LayoutEvent::Resize));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    out.clear();
    scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
    assert_eq!(
        collect_events(&out),
        vec![(a, LayoutEvent::Resize, 200.0, 50.0)],
        "resubscribing on same live node must emit initial Resize"
    );

    // 3. Display::None -> Display::Flex with same (200, 50) EVEN WHEN hidden frame is NOT drained.
    {
        let mut tx = store.tx();
        tx.edit::<NvLayout>(a).display(Display::None);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    // Intentionally do NOT call push_changed_layout_events while hidden.
    {
        let mut tx = store.tx();
        tx.edit::<NvLayout>(a).display(Display::Flex);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    out.clear();
    scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
    assert_eq!(
        collect_events(&out),
        vec![(a, LayoutEvent::Resize, 200.0, 50.0)],
        "Display::None -> visible with same (w, h) must emit Resize even if hidden frame was undrained"
    );

    // 4. Node slot reuse: remove `a`, commit WITHOUT feeding `removed` to scene, then create `b`
    //    at recycled `a.index()` with a new generation and identical (200, 50) size.
    {
        let mut tx = store.tx();
        tx.remove(a);
        tx.commit_into(&mut ChangeSet::default());
    }
    let b = {
        let mut tx = store.tx();
        let b = tx.create();
        tx.edit::<NvLayout>(b)
            .width(Length::points(200.0))
            .height(Length::points(50.0))
            .listeners(EventSet::one(LayoutEvent::Resize));
        tx.set_children(NodeId::ROOT, &[b]);
        tx.commit_into(&mut changes);
        b
    };
    assert_eq!(b.index(), a.index(), "store must recycle freed slot index");
    assert_ne!(b, a, "recycled slot must have a new generation");
    scene.commit_frame(&store, &changes);
    out.clear();
    scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
    assert_eq!(
        collect_events(&out),
        vec![(b, LayoutEvent::Resize, 200.0, 50.0)],
        "new node at recycled slot index with same (w, h) must emit initial Resize"
    );

    // 5. scene.reset() followed by commit_frame with ChangeSet::default() must re-seed listeners.
    scene.reset();
    let empty = ChangeSet::default();
    scene.commit_frame(&store, &empty);
    out.clear();
    scene.push_changed_layout_events(&store, &empty, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
    assert_eq!(
        collect_events(&out),
        vec![(b, LayoutEvent::Resize, 200.0, 50.0)],
        "reset() + empty ChangeSet commit must re-seed layout_listeners from store"
    );

    // 6. Adopting a brand-new pre-populated NodeStore (`reset()` + empty `ChangeSet`) must re-seed.
    let mut store2 = NodeStore::new();
    let c = {
        let mut tx = store2.tx();
        let c = tx.create();
        tx.edit::<NvLayout>(c)
            .width(Length::points(120.0))
            .height(Length::points(40.0))
            .listeners(LayoutEvent::Layout | LayoutEvent::Resize);
        tx.set_children(NodeId::ROOT, &[c]);
        tx.commit_into(&mut ChangeSet::default());
        c
    };
    scene.reset();
    scene.commit_frame(&store2, &empty);
    out.clear();
    scene.push_changed_layout_events(&store2, &empty, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
    assert_eq!(
        collect_events(&out),
        vec![
            (c, LayoutEvent::Layout, 120.0, 40.0),
            (c, LayoutEvent::Resize, 120.0, 40.0),
        ],
        "adopting a pre-populated NodeStore with empty ChangeSet must emit Layout and Resize"
    );
}

#[test]
fn layout_events_inside_an_open_overlay_report_its_placed_box() {
    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 });
    let (ov, child) = {
        let mut tx = store.tx();
        let ov = tx.create();
        let child = tx.create();
        tx.edit::<NvLayout>(ov)
            .width(Length::points(100.0))
            .height(Length::points(40.0))
            .padding_left(Length::points(10.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<NvLayout>(child)
            .width(Length::points(20.0))
            .height(Length::points(20.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<Overlay>(ov)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        tx.set_children(ov, &[child]);
        tx.set_children(NodeId::ROOT, &[ov]);
        tx.commit_into(&mut changes);
        (ov, child)
    };
    scene.commit_frame(&store, &changes);
    let ro = scene.resolved_overlay(ov).expect("open overlay resolves");
    assert!(ro.origin_x > 0.0 && ro.origin_y > 0.0, "a modal is centered: {ro:?}");
    let mut out = EventBatchBuf::new();
    scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
    let at = |n: NodeId| {
        out.as_validated().iter().find(|e| e.node() == n).map(|e| (e.x(), e.y())).expect("event")
    };
    assert_eq!(at(ov), (ro.origin_x, ro.origin_y), "the overlay reports its placed origin");
    assert_eq!(at(child), (ro.origin_x + 10.0, ro.origin_y), "descendants move with it");
}
