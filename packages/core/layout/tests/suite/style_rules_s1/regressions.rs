//! Regression tests pinning S1 adversarial review findings (Findings #1, #5, #6, #8).

use std::hint::black_box;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::StylePatchExt;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{
    AttrMatch, HasChildPredicate, NodeSelectors, RulePredicate, StructuralFlags, StyleRule,
    StyleRules, TargetStateMatch,
};
use nativeview_tables::tables::{
    Accessibility, AriaTriState, Display, FlexDirection, Interaction, Layout, Overlay, Position,
    Responsive, Transform, Visual, register_core_tables,
};
use nativeview_test_support::count_allocs;

use super::{bg_of, vp};

/// Finding #1: `NOT_FIRST_CHILD` targets `id` itself based on effective visibility (`Display::None`,
/// `show_on`, closed `Overlay`), and invalidates following siblings' layout/caches when sibling 0
/// toggles `Display::None`.
#[test]
fn not_first_child_tracks_effective_visibility_and_invalidates_following_siblings_on_display_toggle() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (sib_disp, sib_overlay, sib_show_on, target) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);

        let sib_disp = tx.create();
        tx.edit::<Layout>(sib_disp)
            .display(Display::None)
            .width(Length::points(100.0))
            .height(Length::points(20.0));

        // Closed overlay is effectively hidden even though Layout::display defaults to Flex.
        let sib_overlay = tx.create();
        tx.edit::<Layout>(sib_overlay)
            .width(Length::points(100.0))
            .height(Length::points(20.0));
        tx.edit::<Overlay>(sib_overlay);

        // `show_on` fails at 400px width -> effectively hidden!
        let sib_show_on = tx.create();
        tx.edit::<Layout>(sib_show_on)
            .width(Length::points(100.0))
            .height(Length::points(20.0));
        let (w0, w1) = Responsive::pack_media_query(MediaQuery::min_width(900));
        tx.edit::<Responsive>(sib_show_on)
            .show_on_widths(w0)
            .show_on_env(w1);

        // `target` changes its OWN height (30 -> 90) when it has a preceding visible sibling.
        let target = tx.create();
        tx.edit::<Layout>(target)
            .width(Length::points(100.0))
            .height(Length::points(30.0));
        tx.edit::<Responsive>(target).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::default().with_structural(StructuralFlags::NOT_FIRST_CHILD),
                RowPatch::new().height_px(90.0),
            ),
        ])));

        tx.set_children(NodeId::ROOT, &[sib_disp, sib_overlay, sib_show_on, target]);
        tx.commit_into(&mut changes);
        (sib_disp, sib_overlay, sib_show_on, target)
    };
    let _ = (sib_overlay, sib_show_on);

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp(400.0, 400.0));
    scene.commit_frame(&store, &changes);
    assert_eq!(
        scene.layout_of(target).unwrap().height,
        30.0,
        "all 3 preceding siblings are effectively hidden (display:none, closed overlay, show_on)"
    );

    // Unhide `sib_disp` -> `target` must immediately invalidate its cached layout and grow 30 -> 90!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(sib_disp).display(Display::Flex);
        tx.commit_into(&mut changes);
    }
    let out = scene.commit_frame(&store, &changes);
    assert!(out.layout_ran);
    assert_eq!(scene.layout_of(target).unwrap().height, 90.0);

    // Hide `sib_disp` again -> `target` shrinks back 90 -> 30!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(sib_disp).display(Display::None);
        tx.commit_into(&mut changes);
    }
    let out = scene.commit_frame(&store, &changes);
    assert!(out.layout_ran);
    assert_eq!(scene.layout_of(target).unwrap().height, 30.0);
}

/// Finding #5: `md:w-64 hover:bg-blue-600` on the SAME node must perform 0 relayouts,
/// 0 `StackingPlan` rebuilds, and 0 heap allocs during warm hover toggles.
#[test]
fn responsive_layout_node_with_paint_only_hover_does_zero_relayout_zero_stacking_rebuild_zero_allocs() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(900.0))
            .height(Length::points(300.0));
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(120.0))
            .height(Length::points(48.0));
        tx.edit::<Visual>(n).background(Rgba::rgb(20, 20, 20));
        tx.edit::<Interaction>(n).listen(InteractionEvent::Press);
        tx.edit::<Responsive>(n).style_rules(Some(&StyleRules::new(vec![
            StyleRule::media(MediaQuery::min_width(768), RowPatch::new().width_px(256.0)),
            StyleRule::state(
                InteractionState::HOVER,
                RowPatch::new().bg(ColorRgba::rgb(37, 99, 235)),
            ),
        ])));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp(900.0, 300.0));
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.layout_of(node).unwrap().width, 256.0);

    let r = scene.layout_of(node).unwrap();
    let mut ev = nativeview_abi::EventBatchBuf::new();
    // Warm up hover state and stacking plan.
    for _ in 0..2 {
        ev.clear();
        let enter = scene.resolve_mouse(&store, InteractionEvent::PointerMove, r.x + 10.0, r.y + 10.0, &mut ev);
        assert!(!enter.relayout, "paint-only hover on md:w-64 node must NOT relayout");
        assert_eq!(bg_of(&scene, &store, node), Rgba::rgb(37, 99, 235));
        ev.clear();
        let leave = scene.resolve_mouse(&store, InteractionEvent::PointerLeave, 0.0, 0.0, &mut ev);
        assert!(!leave.relayout);
    }

    let builds_before = scene.stacking_plan_build_count();
    let ((), allocs) = count_allocs(|| {
        for _ in 0..50 {
            ev.clear();
            let enter = scene.resolve_mouse(&store, InteractionEvent::PointerMove, r.x + 10.0, r.y + 10.0, &mut ev);
            black_box(enter.changed);
            assert!(!enter.relayout);
            ev.clear();
            let leave = scene.resolve_mouse(&store, InteractionEvent::PointerLeave, 0.0, 0.0, &mut ev);
            black_box(leave.changed);
            assert!(!leave.relayout);
        }
    });
    assert_eq!(
        scene.stacking_plan_build_count(),
        builds_before,
        "paint-only hover on md:w-64 node must cause 0 StackingPlan rebuilds"
    );
    assert_eq!(allocs, 0, "100x warm hover toggles must allocate 0 bytes");
}

/// Finding #6: `Responsive::selector_meta` mutations invalidate `:has([data-*])` ancestors,
/// `peer/<name>` following siblings, and `group/<name>` descendants; `:has()` visits >64 siblings
/// cleanly at `MAX_HAS_DEPTH = 2` and stops at depth 3; dual unnamed+named group shadowing works;
/// `Responsive` `Transform` updates `was_transformed` containing block for OOF descendants.
#[test]
fn selector_meta_invalidation_has_depth2_no_cap_dual_group_shadowing_and_responsive_transform() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (
        has_anc,
        has_leaf_80,
        depth3_anc,
        dual_outer,
        dual_grandchild,
        peer_node,
        peer_sib,
        tf_host,
        oof_child,
    ) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(500.0))
            .height(Length::points(500.0))
            .flex_direction(FlexDirection::Column);

        // 1. `:has([data-hot])` with 80 direct siblings (exceeds old 64-node stack cap!).
        let has_anc = tx.create();
        tx.edit::<Layout>(has_anc)
            .width(Length::points(100.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(has_anc).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::default()
                    .with_has_child(HasChildPredicate::attr(AttrMatch::exists("hot"), false)),
                RowPatch::new().height_px(60.0),
            ),
        ])));
        let mut kids = Vec::with_capacity(80);
        for _ in 0..79 {
            kids.push(tx.create());
        }
        let mid_wrap = tx.create();
        let has_leaf_80 = tx.create();
        tx.set_children(mid_wrap, &[has_leaf_80]);
        kids.push(mid_wrap);
        tx.set_children(has_anc, &kids);

        // 2. Depth-3 `:has([data-deep])` must NOT match (bounded strictly to MAX_HAS_DEPTH = 2).
        let depth3_anc = tx.create();
        tx.edit::<Visual>(depth3_anc).background(Rgba::rgb(10, 10, 10));
        let mut p_deep = RowPatch::new();
        p_deep.set(Visual::BACKGROUND, Rgba::rgb(255, 0, 0));
        tx.edit::<Responsive>(depth3_anc).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::default()
                    .with_has_child(HasChildPredicate::attr(AttrMatch::exists("deep"), false)),
                p_deep,
            ),
        ])));
        let d1 = tx.create();
        let d2 = tx.create();
        let d3 = tx.create();
        tx.edit::<Responsive>(d3)
            .selector_meta(Some(&NodeSelectors::new().with_data_flag("deep")));
        tx.set_children(d2, &[d3]);
        tx.set_children(d1, &[d2]);
        tx.set_children(depth3_anc, &[d1]);

        // 3. Dual unnamed `.group` + named `group/card` on `dual_outer`; `inner_unnamed` shadows
        //    ONLY unnamed `.group`; `dual_grandchild` has `group-open/card:w-[180px]`!
        let dual_outer = tx.create();
        tx.edit::<Interaction>(dual_outer).is_group(true);
        tx.edit::<Responsive>(dual_outer)
            .selector_meta(Some(&NodeSelectors::new().with_group_name("card")));
        let inner_unnamed = tx.create();
        tx.edit::<Interaction>(inner_unnamed).is_group(true);
        let dual_grandchild = tx.create();
        tx.edit::<Layout>(dual_grandchild)
            .width(Length::points(40.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(dual_grandchild).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::default()
                    .with_group(TargetStateMatch::named("card", InteractionState::OPEN)),
                RowPatch::new().width_px(180.0),
            ),
        ])));
        tx.set_children(inner_unnamed, &[dual_grandchild]);
        tx.set_children(dual_outer, &[inner_unnamed]);

        // 4. `peer/<name>` added dynamically via `Responsive::selector_meta`.
        let peer_wrap = tx.create();
        let peer_node = tx.create();
        tx.edit::<Accessibility>(peer_node).checked(Some(AriaTriState::True));
        let peer_sib = tx.create();
        tx.edit::<Layout>(peer_sib)
            .width(Length::points(40.0))
            .height(Length::points(20.0));
        tx.edit::<Responsive>(peer_sib).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::default()
                    .with_peer(TargetStateMatch::named("sw", InteractionState::CHECKED)),
                RowPatch::new().width_px(150.0),
            ),
        ])));
        tx.set_children(peer_wrap, &[peer_node, peer_sib]);

        // 5. `Responsive` `StyleRules` adding a `Transform` creates a containing block for `position: fixed`.
        let tf_host = tx.create();
        tx.edit::<Layout>(tf_host)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        let oof_child = tx.create();
        tx.edit::<Layout>(oof_child)
            .position(Position::Fixed)
            .width(Length::percent(100.0))
            .height(Length::points(20.0));
        tx.set_children(tf_host, &[oof_child]);

        tx.set_children(NodeId::ROOT, &[has_anc, depth3_anc, dual_outer, peer_wrap, tf_host]);
        tx.commit_into(&mut changes);
        (
            has_anc,
            has_leaf_80,
            depth3_anc,
            dual_outer,
            dual_grandchild,
            peer_node,
            peer_sib,
            tf_host,
            oof_child,
        )
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp(500.0, 500.0));
    scene.commit_frame(&store, &changes);

    assert_eq!(scene.layout_of(has_anc).unwrap().height, 20.0);
    assert_eq!(bg_of(&scene, &store, depth3_anc), Rgba::rgb(10, 10, 10), "depth-3 :has() must not match");
    assert_eq!(scene.layout_of(dual_grandchild).unwrap().width, 40.0);
    assert_eq!(scene.layout_of(peer_sib).unwrap().width, 40.0);
    assert_eq!(scene.layout_of(oof_child).unwrap().width, 500.0, "fixed child initially sized to 500px viewport");

    // Mutate `selector_meta` on 80th-sibling grandchild (`data-hot`) -> `has_anc` grows 20 -> 60!
    let ep_before = scene.interaction_epoch();
    {
        let mut tx = store.tx();
        tx.edit::<Responsive>(has_leaf_80)
            .selector_meta(Some(&NodeSelectors::new().with_data_flag("hot")));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!(scene.interaction_epoch() > ep_before, "selector_meta mutation must bump interaction_epoch");
    assert_eq!(scene.layout_of(has_anc).unwrap().height, 60.0);

    // Open `dual_outer` -> `dual_grandchild` grows 40 -> 180 despite `inner_unnamed` shadowing unnamed `.group`!
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(dual_outer).expanded(Some(AriaTriState::True));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.layout_of(dual_grandchild).unwrap().width, 180.0);

    // Add `peer/sw` via `selector_meta` on `peer_node` -> `peer_sib` grows 40 -> 150!
    {
        let mut tx = store.tx();
        tx.edit::<Responsive>(peer_node)
            .selector_meta(Some(&NodeSelectors::new().with_peer_name("sw")));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.layout_of(peer_sib).unwrap().width, 150.0);

    // Attach a `Responsive::style_rules` transform on `tf_host` -> `oof_child` re-bases to 200px!
    {
        let mut tx = store.tx();
        let mut tf_patch = RowPatch::new();
        tf_patch.set(Transform::TRANSLATE_X, 10.0_f32);
        tx.edit::<Responsive>(tf_host).style_rules(Some(&StyleRules::new(vec![
            StyleRule::media(MediaQuery::min_width(100), tf_patch),
        ])));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(
        scene.layout_of(oof_child).unwrap().width,
        200.0,
        "Responsive::style_rules transform must update was_transformed containing block"
    );
}
