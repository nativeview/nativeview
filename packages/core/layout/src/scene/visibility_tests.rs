use nativeview_abi::{EventBatchBuf, EventSet, LayoutEvent, SurfaceId, TimestampUs, VisibilityOptions};
use nativeview_engine::{write_visibility_options, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    FlexDirection, Layout as NvLayout, Overflow, Scroll, ScrollAxes, Transform, Visibility,
    Visual, register_core_tables,
};

use crate::{LaidOutScene, LayoutRect, ScrollInputKind, TaffyStoreLayout};

#[test]
fn visibility_scroll_enter_exit_threshold_margin_and_once() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut ch = ChangeSet::default();
    let (scroller, card, once_card) = {
        let mut tx = store.tx();
        tx.edit::<NvLayout>(NodeId::ROOT).width(Length::points(300.0)).height(Length::points(200.0)).flex_direction(FlexDirection::Column);
        let sc = tx.create();
        tx.edit::<NvLayout>(sc).width(Length::points(300.0)).height(Length::points(200.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(sc).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);

        let spacer = tx.create();
        tx.edit::<NvLayout>(spacer).width(Length::points(300.0)).height(Length::points(250.0)).flex_shrink(0.0);

        let card = tx.create();
        tx.edit::<NvLayout>(card).width(Length::points(300.0)).height(Length::points(100.0)).flex_shrink(0.0)
            .listeners(EventSet::one(LayoutEvent::Visibility));
        write_visibility_options(&mut tx, card, VisibilityOptions::new().threshold(0.5));

        let once_card = tx.create();
        tx.edit::<NvLayout>(once_card).width(Length::points(300.0)).height(Length::points(100.0)).flex_shrink(0.0)
            .listeners(EventSet::one(LayoutEvent::Visibility));
        write_visibility_options(&mut tx, once_card, VisibilityOptions::new().once(true));

        tx.set_children(sc, &[spacer, card, once_card]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut ch);
        (sc, card, once_card)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &ch);

    let mut out = EventBatchBuf::new();
    scene.push_changed_layout_events(&store, &ch, SurfaceId::ROOT, TimestampUs(1), &mut out);
    assert_eq!(out.len(), 1);
    let ev0 = out.as_validated().get(0).expect("initial event");
    assert_eq!(ev0.node(), card);
    let vc0 = ev0.visibility_change().expect("visibility change");
    assert!(!vc0.visible && vc0.initial);

    scene.apply_scroll_chain(&store, scroller, 0.0, 80.0, ScrollInputKind::Instant);
    out.clear();
    assert_eq!(scene.push_visibility_events(&store, SurfaceId::ROOT, TimestampUs(2), &mut out), 0);

    scene.apply_scroll_chain(&store, scroller, 0.0, 40.0, ScrollInputKind::Instant);
    out.clear();
    scene.push_visibility_events(&store, SurfaceId::ROOT, TimestampUs(3), &mut out);
    assert_eq!(out.len(), 1);
    let vc1 = out.as_validated().get(0).expect("enter").visibility_change().expect("vc");
    assert!(vc1.visible && !vc1.initial && (vc1.ratio - 0.7).abs() < 1e-4);

    scene.apply_scroll_chain(&store, scroller, 0.0, 80.0, ScrollInputKind::Instant);
    out.clear();
    scene.push_visibility_events(&store, SurfaceId::ROOT, TimestampUs(4), &mut out);
    assert_eq!(out.len(), 1);
    let ev_once = out.as_validated().get(0).expect("once enter");
    assert_eq!(ev_once.node(), once_card);
    assert!(ev_once.is_visible() == Some(true));

    scene.apply_scroll_chain(&store, scroller, 0.0, -200.0, ScrollInputKind::Instant);
    out.clear();
    scene.push_visibility_events(&store, SurfaceId::ROOT, TimestampUs(5), &mut out);
    assert_eq!(out.len(), 1);
    let ev_exit = out.as_validated().get(0).expect("card exit");
    assert_eq!(ev_exit.node(), card);
    assert_eq!(ev_exit.is_visible(), Some(false));
}

#[test]
fn visibility_respects_transform_opacity_and_inherited_visibility() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut ch = ChangeSet::default();
    let (parent, child) = {
        let mut tx = store.tx();
        tx.edit::<NvLayout>(NodeId::ROOT).width(Length::points(200.0)).height(Length::points(200.0));
        let p = tx.create();
        tx.edit::<NvLayout>(p).width(Length::points(100.0)).height(Length::points(100.0));
        let c = tx.create();
        tx.edit::<NvLayout>(c).width(Length::points(50.0)).height(Length::points(50.0))
            .listeners(EventSet::one(LayoutEvent::Visibility));
        tx.set_children(p, &[c]);
        tx.set_children(NodeId::ROOT, &[p]);
        tx.commit_into(&mut ch);
        (p, c)
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 200.0, height: 200.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &ch);
    let mut out = EventBatchBuf::new();
    scene.push_changed_layout_events(&store, &ch, SurfaceId::ROOT, TimestampUs(1), &mut out);
    assert_eq!(out.as_validated().get(0).and_then(|e| e.is_visible()), Some(true));

    { let mut tx = store.tx(); tx.edit::<Transform>(parent).translate_x(300.0); tx.commit_into(&mut ch); }
    scene.commit_frame(&store, &ch);
    out.clear();
    scene.push_changed_layout_events(&store, &ch, SurfaceId::ROOT, TimestampUs(2), &mut out);
    assert_eq!(out.as_validated().get(0).and_then(|e| e.is_visible()), Some(false));

    {
        let mut tx = store.tx();
        tx.edit::<Transform>(parent).translate_x(0.0);
        tx.edit::<Visual>(parent).visibility(Visibility::Hidden);
        tx.commit_into(&mut ch);
    }
    scene.commit_frame(&store, &ch);
    out.clear();
    assert_eq!(scene.push_changed_layout_events(&store, &ch, SurfaceId::ROOT, TimestampUs(3), &mut out), 0);

    { let mut tx = store.tx(); tx.edit::<Visual>(child).visibility(Visibility::Visible); tx.commit_into(&mut ch); }
    scene.commit_frame(&store, &ch);
    out.clear();
    scene.push_changed_layout_events(&store, &ch, SurfaceId::ROOT, TimestampUs(4), &mut out);
    assert_eq!(out.as_validated().get(0).and_then(|e| e.is_visible()), Some(true));

    { let mut tx = store.tx(); tx.edit::<Visual>(parent).opacity(0.0); tx.commit_into(&mut ch); }
    scene.commit_frame(&store, &ch);
    out.clear();
    scene.push_changed_layout_events(&store, &ch, SurfaceId::ROOT, TimestampUs(5), &mut out);
    assert_eq!(out.as_validated().get(0).and_then(|e| e.is_visible()), Some(false));
}

#[test]
fn visibility_transforms_local_clip_override_and_prunes_reused_slots() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut ch = ChangeSet::default();
    let card = {
        let mut tx = store.tx();
        tx.edit::<NvLayout>(NodeId::ROOT).width(Length::points(300.0)).height(Length::points(300.0))
            .padding_left(Length::points(100.0)).padding_top(Length::points(100.0));
        let card = tx.create();
        tx.edit::<NvLayout>(card).width(Length::points(100.0)).height(Length::points(100.0))
            .listeners(EventSet::one(LayoutEvent::Visibility));
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut ch);
        card
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 300.0, height: 300.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &ch);

    struct LocalClipOv { target: NodeId, clip: LayoutRect }
    impl super::super::HitOverrides for LocalClipOv {
        fn resolve_clip_rect(&self, id: NodeId) -> Option<(LayoutRect, f32)> {
            (id == self.target).then_some((self.clip, 0.0))
        }
    }
    let ov_half = LocalClipOv { target: card, clip: LayoutRect { x: 0.0, y: 0.0, width: 50.0, height: 100.0 } };
    let mut out = EventBatchBuf::new();
    scene.push_visibility_events_with_overrides(&store, SurfaceId::ROOT, TimestampUs(1), &ov_half, &mut out);
    let vc = out.as_validated().get(0).and_then(|e| e.visibility_change()).expect("vc");
    assert!(vc.visible && (vc.ratio - 0.5).abs() < 1e-4 && (vc.visible_width - 50.0).abs() < 1e-3);

    let ov_zero = LocalClipOv { target: card, clip: LayoutRect { x: 0.0, y: 0.0, width: 0.0, height: 100.0 } };
    out.clear();
    scene.push_visibility_events_with_overrides(&store, SurfaceId::ROOT, TimestampUs(2), &ov_zero, &mut out);
    assert_eq!(out.as_validated().get(0).and_then(|e| e.is_visible()), Some(false));

    // Slot reuse without feeding `changes.removed` must prune dead generation without clobbering live successor.
    let mut ch_rm = ChangeSet::default();
    { let mut tx = store.tx(); tx.remove(card); tx.commit_into(&mut ch_rm); }
    let mut ch_re = ChangeSet::default();
    let reborn = {
        let mut tx = store.tx();
        let b = tx.create();
        tx.edit::<NvLayout>(b).width(Length::points(100.0)).height(Length::points(100.0))
            .listeners(EventSet::one(LayoutEvent::Visibility));
        tx.set_children(NodeId::ROOT, &[b]);
        tx.commit_into(&mut ch_re);
        b
    };
    assert_eq!(reborn.index(), card.index());
    assert_ne!(reborn, card);
    scene.commit_frame(&store, &ch_re);
    out.clear();
    scene.push_changed_layout_events(&store, &ch_re, SurfaceId::ROOT, TimestampUs(3), &mut out);
    assert_eq!(out.len(), 1);
    assert_eq!(out.as_validated().get(0).map(|e| (e.node(), e.is_visible())), Some((reborn, Some(true))));
}
