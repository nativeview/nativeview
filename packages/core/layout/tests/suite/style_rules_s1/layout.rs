use std::hint::black_box;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::StylePatchExt;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules, TargetStateMatch};
use nativeview_tables::tables::{
    Accessibility, AriaTriState, FlexDirection, Interaction, Layout, Responsive, Visual,
    register_core_tables,
};
use nativeview_test_support::count_allocs;

use super::{bg_of, vp};

#[test]
fn taffy_folds_state_layout_rules_and_skips_relayout_for_paint_only_hover() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (hover_pad_box, hover_pad_child, open_box, peer_chk, peer_target, grp_host, grp_child, paint_only) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(600.0))
            .flex_direction(FlexDirection::Column);

        let hover_pad_box = tx.create();
        tx.edit::<Layout>(hover_pad_box)
            .width(Length::points(120.0))
            .height(Length::points(60.0));
        tx.edit::<Interaction>(hover_pad_box).listen(InteractionEvent::Press);
        tx.edit::<Responsive>(hover_pad_box)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::state(
                InteractionState::HOVER,
                RowPatch::new().padding(16.0),
            )])));
        let hover_pad_child = tx.create();
        tx.edit::<Layout>(hover_pad_child)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.set_children(hover_pad_box, &[hover_pad_child]);

        let open_box = tx.create();
        tx.edit::<Layout>(open_box)
            .width(Length::points(100.0))
            .height(Length::points(30.0));
        tx.edit::<Responsive>(open_box)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::state(
                InteractionState::OPEN,
                RowPatch::new().height_px(120.0),
            )])));

        let peer_chk = tx.create();
        tx.edit::<Layout>(peer_chk)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<Interaction>(peer_chk).is_peer(true);
        let peer_target = tx.create();
        tx.edit::<Layout>(peer_target)
            .width(Length::points(80.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(peer_target)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::default().with_peer(TargetStateMatch::unnamed(InteractionState::CHECKED)),
                RowPatch::new().width_pct(100.0),
            )])));

        let grp_host = tx.create();
        tx.edit::<Layout>(grp_host)
            .width(Length::points(250.0))
            .height(Length::points(40.0));
        tx.edit::<Interaction>(grp_host)
            .is_group(true)
            .listen(InteractionEvent::Press);
        let grp_child = tx.create();
        tx.edit::<Layout>(grp_child)
            .width(Length::points(50.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(grp_child)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::default().with_group(TargetStateMatch::unnamed(InteractionState::HOVER)),
                RowPatch::new().width_px(200.0),
            )])));
        tx.set_children(grp_host, &[grp_child]);

        let paint_only = tx.create();
        tx.edit::<Layout>(paint_only)
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(paint_only).background(Rgba::rgb(10, 10, 10));
        tx.edit::<Interaction>(paint_only).listen(InteractionEvent::Press);
        tx.edit::<Responsive>(paint_only)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::state(
                InteractionState::HOVER,
                RowPatch::new().bg(ColorRgba::rgb(37, 99, 235)),
            )])));

        tx.set_children(
            NodeId::ROOT,
            &[hover_pad_box, open_box, peer_chk, peer_target, grp_host, paint_only],
        );
        tx.commit_into(&mut changes);
        (
            hover_pad_box,
            hover_pad_child,
            open_box,
            peer_chk,
            peer_target,
            grp_host,
            grp_child,
            paint_only,
        )
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp(400.0, 600.0));
    scene.commit_frame(&store, &changes);

    assert_eq!(scene.layout_of(hover_pad_child).unwrap().x, 0.0);
    assert_eq!(scene.layout_of(open_box).unwrap().height, 30.0);
    assert_eq!(scene.layout_of(peer_target).unwrap().width, 80.0);
    assert_eq!(scene.layout_of(grp_child).unwrap().width, 50.0);

    let mut ev = nativeview_abi::EventBatchBuf::new();
    let r_pad = scene.layout_of(hover_pad_box).unwrap();
    let res = scene.resolve_mouse(
        &store,
        InteractionEvent::PointerMove,
        r_pad.x + 5.0,
        r_pad.y + 5.0,
        &mut ev,
    );
    assert!(res.relayout, "hover:p-4 must trigger relayout");
    let child_after = scene.layout_of(hover_pad_child).unwrap();
    assert_eq!((child_after.x, child_after.y), (16.0, 16.0));

    let res_leave = scene.resolve_mouse(&store, InteractionEvent::PointerLeave, 0.0, 0.0, &mut ev);
    assert!(res_leave.relayout);
    assert_eq!(scene.layout_of(hover_pad_child).unwrap().x, 0.0);

    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(open_box).expanded(Some(AriaTriState::True));
        tx.commit_into(&mut changes);
    }
    assert!(scene.commit_frame(&store, &changes).layout_ran);
    assert_eq!(scene.layout_of(open_box).unwrap().height, 120.0);

    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(peer_chk).checked(Some(AriaTriState::True));
        tx.commit_into(&mut changes);
    }
    assert!(scene.commit_frame(&store, &changes).layout_ran);
    assert_eq!(scene.layout_of(peer_target).unwrap().width, 400.0);

    let r_grp = scene.layout_of(grp_host).unwrap();
    let res_grp = scene.resolve_mouse(
        &store,
        InteractionEvent::PointerMove,
        r_grp.x + 5.0,
        r_grp.y + 5.0,
        &mut ev,
    );
    assert!(res_grp.relayout);
    assert_eq!(scene.layout_of(grp_child).unwrap().width, 200.0);
    let _ = scene.resolve_mouse(&store, InteractionEvent::PointerLeave, 0.0, 0.0, &mut ev);
    assert_eq!(scene.layout_of(grp_child).unwrap().width, 50.0);

    let r_paint = scene.layout_of(paint_only).unwrap();
    for _ in 0..2 {
        ev.clear();
        let enter = scene.resolve_mouse(
            &store,
            InteractionEvent::PointerMove,
            r_paint.x + 5.0,
            r_paint.y + 5.0,
            &mut ev,
        );
        assert!(!enter.relayout, "paint-only hover must NOT trigger relayout");
        assert_eq!(bg_of(&scene, &store, paint_only), Rgba::rgb(37, 99, 235));
        ev.clear();
        let leave = scene.resolve_mouse(&store, InteractionEvent::PointerLeave, 0.0, 0.0, &mut ev);
        assert!(!leave.relayout);
    }
    let ((), allocs) = count_allocs(|| {
        for _ in 0..50 {
            ev.clear();
            let enter = scene.resolve_mouse(
                &store,
                InteractionEvent::PointerMove,
                r_paint.x + 5.0,
                r_paint.y + 5.0,
                &mut ev,
            );
            black_box(enter.changed);
            assert!(!enter.relayout);
            ev.clear();
            let leave = scene.resolve_mouse(&store, InteractionEvent::PointerLeave, 0.0, 0.0, &mut ev);
            black_box(leave.changed);
            assert!(!leave.relayout);
        }
    });
    assert_eq!(allocs, 0);
}
