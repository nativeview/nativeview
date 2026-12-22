//! Comprehensive Style IR v2 Slice S1 tests for unified `StyleRules` + `NodeSelectors`:
//! - Compound predicate parity (`Media ∧ State`, `Container ∧ State`, `Media ∧ Container`,
//!   multi-container `Container(A) ∧ Container(B)`), and deterministic Option-5 layer ordering.
//! - `TaffyStoreLayout` state-rule layout folding (`hover:p-4`, `open:h-[120px]`,
//!   `peer-checked:w-full`, `group-hover:w-[200px]` change computed `LayoutRect`; paint-only
//!   `hover:bg-*` causes 0 relayout & 0 heap allocs).
//! - Anonymous & named `group/<name>`, anonymous & named `peer/<name>`, custom `data-*`
//!   (`NodeSelectors`), bounded `:has()`, `NOT_FIRST_CHILD`, extended `MediaQuery`/`MediaEnv`
//!   (`print`, `not print`, `orientation`, `prefers-contrast`, `forced-colors`), and new ARIA
//!   states (`pressed`, `busy`, `required`, `current`, `has_popup`).
//! - `CountingAlloc` zero-alloc guards for warm unified `StyleCascade` & state toggles.

use std::hint::black_box;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::{
    MediaContrast, MediaContrastPref, MediaEnv, MediaOrientation, MediaQuery,
};
use nativeview_tables::rules::{
    AttrMatch, ContainerAtom, HasChildPredicate, NodeSelectors, RulePredicate, StructuralFlags,
    StyleRule, StyleRules, TargetStateMatch,
};
use nativeview_tables::tables::{
    Accessibility, AriaCurrent, AriaHasPopup, AriaTriState, ContainerType, Display, FlexDirection,
    Interaction, Layout, Responsive, Visual, register_core_tables,
};
use nativeview_test_support::count_allocs;

fn vp(w: f32, h: f32) -> Viewport {
    Viewport {
        width: w,
        height: h,
        scale_factor: 1.0,
    }
}

fn bg_of(scene: &LaidOutScene<TaffyStoreLayout>, store: &NodeStore, id: NodeId) -> Rgba {
    scene
        .style_cascade()
        .patched(store, id, Visual::BACKGROUND)
        .unwrap_or_else(|| store.row::<Visual>(id).background())
}

#[test]
fn compound_predicates_multi_container_and_layer_order_parity() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let c_base = Rgba::rgb(10, 10, 10);
    let c_media = Rgba::rgb(20, 20, 20);
    let c_cq = Rgba::rgb(30, 30, 30);
    let c_mcq = Rgba::rgb(40, 40, 40);
    let c_multi_cq = Rgba::rgb(50, 50, 50);
    let c_hover = Rgba::rgb(60, 60, 60);
    let c_md_hover = Rgba::rgb(70, 70, 70);
    let c_cq_hover = Rgba::rgb(80, 80, 80);
    let c_mcq_hover = Rgba::rgb(90, 90, 90);

    let (outer, inner, leaf, multi_leaf) = {
        let mut tx = store.tx();
        let outer = tx.create();
        let inner = tx.create();
        let leaf = tx.create();
        let multi_leaf = tx.create();

        tx.edit::<Layout>(outer)
            .container_type(ContainerType::InlineSize)
            .width(Length::percent(100.0))
            .height(Length::points(200.0));
        tx.edit::<Responsive>(outer).container_name("outer");

        tx.edit::<Layout>(inner)
            .container_type(ContainerType::InlineSize)
            .width(Length::percent(50.0))
            .height(Length::points(120.0));
        tx.edit::<Responsive>(inner).container_name("inner");

        tx.edit::<Layout>(leaf)
            .width(Length::points(80.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(leaf).background(c_base);
        tx.edit::<Interaction>(leaf).listen(InteractionEvent::Press);
        // Deliberately insert rules in REVERSE specificity order to prove deterministic layer_rank!
        let mut p_mcq_hover = RowPatch::new();
        p_mcq_hover.set(Visual::BACKGROUND, c_mcq_hover);
        let mut p_cq_hover = RowPatch::new();
        p_cq_hover.set(Visual::BACKGROUND, c_cq_hover);
        let mut p_md_hover = RowPatch::new();
        p_md_hover.set(Visual::BACKGROUND, c_md_hover);
        let mut p_hover = RowPatch::new();
        p_hover.set(Visual::BACKGROUND, c_hover);
        let mut p_mcq = RowPatch::new();
        p_mcq.set(Visual::BACKGROUND, c_mcq);
        let mut p_cq = RowPatch::new();
        p_cq.set(Visual::BACKGROUND, c_cq);
        let mut p_media = RowPatch::new();
        p_media.set(Visual::BACKGROUND, c_media);

        tx.edit::<Responsive>(leaf).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(900))
                    .with_container(ContainerAtom::named("inner", ContainerQuery::min_width(400)))
                    .with_self_state(InteractionState::HOVER),
                p_mcq_hover,
            ),
            StyleRule::new(
                RulePredicate::named_container("inner", ContainerQuery::min_width(400))
                    .with_self_state(InteractionState::HOVER),
                p_cq_hover,
            ),
            StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(900))
                    .with_self_state(InteractionState::HOVER),
                p_md_hover,
            ),
            StyleRule::state(InteractionState::HOVER, p_hover),
            StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(900))
                    .with_container(ContainerAtom::named("inner", ContainerQuery::min_width(400))),
                p_mcq,
            ),
            StyleRule::named_container("inner", ContainerQuery::min_width(400), p_cq),
            StyleRule::media(MediaQuery::min_width(900), p_media),
        ])));

        // Multi-container conjunction: requires BOTH `outer >= 900` AND `inner >= 450`.
        tx.edit::<Layout>(multi_leaf)
            .width(Length::points(40.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(multi_leaf).background(c_base);
        let mut p_multi = RowPatch::new();
        p_multi.set(Visual::BACKGROUND, c_multi_cq);
        tx.edit::<Responsive>(multi_leaf)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::named_container("outer", ContainerQuery::min_width(900))
                    .with_container(ContainerAtom::named("inner", ContainerQuery::min_width(450))),
                p_multi,
            )])));

        tx.set_children(inner, &[leaf, multi_leaf]);
        tx.set_children(outer, &[inner]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
        (outer, inner, leaf, multi_leaf)
    };
    let _ = (outer, inner);

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    // 1. Viewport 700px (outer=700, inner=350): nothing matches -> base.
    scene.set_viewport(vp(700.0, 400.0));
    scene.commit_frame(&store, &changes);
    assert_eq!(bg_of(&scene, &store, leaf), c_base);
    assert_eq!(bg_of(&scene, &store, multi_leaf), c_base);

    // 2. Viewport 850px (outer=850, inner=425): only `@container inner >= 400` matches (not media >= 900).
    scene.set_viewport(vp(850.0, 400.0));
    scene.commit_frame(&store, &ChangeSet::default());
    assert_eq!(bg_of(&scene, &store, leaf), c_cq);
    assert_eq!(bg_of(&scene, &store, multi_leaf), c_base, "outer=850 < 900 must fail conjunction");

    // 3. Viewport 920px (outer=920, inner=460): Media ∧ Container (`nv-mcq`) beats both `nv-m` and `nv-cq`,
    //    and multi-container conjunction (`outer >= 900 ∧ inner >= 450`) matches!
    scene.set_viewport(vp(920.0, 400.0));
    scene.commit_frame(&store, &ChangeSet::default());
    assert_eq!(bg_of(&scene, &store, leaf), c_mcq);
    assert_eq!(bg_of(&scene, &store, multi_leaf), c_multi_cq);

    // 4. Hover `leaf` at 920px: `nv-st3-mcq` beats `nv-st3-cq`, `nv-st3-m`, `nv-st3`, `nv-mcq`.
    let r = scene.layout_of(leaf).expect("leaf rect");
    let _ = scene.resolve_mouse(
        &store,
        InteractionEvent::PointerMove,
        r.x + 5.0,
        r.y + 5.0,
        &mut nativeview_abi::EventBatchBuf::new(),
    );
    assert_eq!(bg_of(&scene, &store, leaf), c_mcq_hover);

    // 5. Shrink viewport to 850px while still hovered: `nv-st3-cq` wins over `nv-st3`.
    scene.set_viewport(vp(850.0, 400.0));
    scene.commit_frame(&store, &ChangeSet::default());
    assert_eq!(bg_of(&scene, &store, leaf), c_cq_hover);

    // 6. Shrink viewport to 700px while still hovered: plain `:hover` (`nv-st3`) wins.
    scene.set_viewport(vp(700.0, 400.0));
    scene.commit_frame(&store, &ChangeSet::default());
    assert_eq!(bg_of(&scene, &store, leaf), c_hover);

    // 7. Shrink `inner` to 30% at 920px (outer=920, inner=276 < 400): `md:hover` (`nv-st3-m`) wins,
    //    and multi-container conjunction fails because `inner < 450` even though `outer >= 900`!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(inner).width(Length::percent(30.0));
        tx.commit_into(&mut changes);
    }
    scene.set_viewport(vp(920.0, 400.0));
    scene.commit_frame(&store, &changes);
    assert_eq!(bg_of(&scene, &store, leaf), c_md_hover);
    assert_eq!(bg_of(&scene, &store, multi_leaf), c_base);
}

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

        // 1. `hover:p-4` (padding=16px) shifts inner child x/y by +16px in Taffy!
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

        // 2. `open:h-[120px]` grows height from 30px -> 120px when `aria-expanded="true"`!
        let open_box = tx.create();
        tx.edit::<Layout>(open_box)
            .width(Length::points(100.0))
            .height(Length::points(30.0));
        tx.edit::<Responsive>(open_box)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::state(
                InteractionState::OPEN,
                RowPatch::new().height_px(120.0),
            )])));

        // 3. `peer-checked:w-full` grows sibling width from 80px -> 400px!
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

        // 4. `group-hover:w-[200px]` grows child width from 50px -> 200px!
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

        // 5. Paint-only `hover:bg-*`: MUST NOT trigger layout relayout or heap allocs!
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

    // Baseline rects.
    let child_before = scene.layout_of(hover_pad_child).unwrap();
    assert_eq!((child_before.x, child_before.y), (0.0, 0.0));
    assert_eq!(scene.layout_of(open_box).unwrap().height, 30.0);
    assert_eq!(scene.layout_of(peer_target).unwrap().width, 80.0);
    assert_eq!(scene.layout_of(grp_child).unwrap().width, 50.0);

    // 1. Hover `hover_pad_box` -> `hover:p-4` shifts `hover_pad_child` to (16, 16)!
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

    // Leave hover -> returns to (0, 0).
    let res_leave = scene.resolve_mouse(
        &store,
        InteractionEvent::PointerLeave,
        0.0,
        0.0,
        &mut ev,
    );
    assert!(res_leave.relayout);
    assert_eq!(scene.layout_of(hover_pad_child).unwrap().x, 0.0);

    // 2. Toggle `aria-expanded="true"` on `open_box` -> height grows 30 -> 120!
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(open_box).expanded(Some(AriaTriState::True));
        tx.commit_into(&mut changes);
    }
    let out = scene.commit_frame(&store, &changes);
    assert!(out.layout_ran);
    assert_eq!(scene.layout_of(open_box).unwrap().height, 120.0);

    // 3. Toggle `aria-checked="true"` on `peer_chk` -> `peer_target` width grows 80 -> 400!
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(peer_chk).checked(Some(AriaTriState::True));
        tx.commit_into(&mut changes);
    }
    let out = scene.commit_frame(&store, &changes);
    assert!(out.layout_ran);
    assert_eq!(scene.layout_of(peer_target).unwrap().width, 400.0);

    // 4. Hover `grp_host` -> `grp_child` width grows 50 -> 200!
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

    // 5. Paint-only `hover:bg-*`: warm toggle does 0 relayout AND 0 heap allocs!
    let r_paint = scene.layout_of(paint_only).unwrap();
    // Warm up hover scratch buffers.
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
        let leave = scene.resolve_mouse(
            &store,
            InteractionEvent::PointerLeave,
            0.0,
            0.0,
            &mut ev,
        );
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
            let leave = scene.resolve_mouse(
                &store,
                InteractionEvent::PointerLeave,
                0.0,
                0.0,
                &mut ev,
            );
            black_box(leave.changed);
            assert!(!leave.relayout);
        }
    });
    assert_eq!(
        allocs, 0,
        "100x warm paint-only StyleRules hover toggles must perform 0 heap allocs, got {allocs}"
    );
}

#[test]
fn named_group_peer_data_attrs_has_child_not_first_media_ext_aria_and_zero_alloc_cascade() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let hit_color = Rgba::rgb(16, 185, 129);
    let alt_color = Rgba::rgb(239, 68, 68);
    let base_color = Rgba::rgb(30, 41, 59);

    let (
        card_grp,
        inner_grp,
        named_grp_leaf,
        peer_before,
        named_peer,
        peer_target,
        peer_after,
        data_node,
        has_direct,
        has_desc,
        has_grandchild,
        list_hidden,
        list_first,
        list_second,
        media_node,
        aria_node,
    ) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(600.0))
            .height(Length::points(400.0));

        // 1. Named `group/card` outside unnamed `.group` -> `group-hover/card:` skips inner `.group`!
        let card_grp = tx.create();
        tx.edit::<Layout>(card_grp).width(Length::points(200.0)).height(Length::points(60.0));
        tx.edit::<Responsive>(card_grp).selector_meta(Some(&NodeSelectors::new().with_group_name("card")));
        let inner_grp = tx.create();
        tx.edit::<Layout>(inner_grp).width(Length::points(120.0)).height(Length::points(40.0));
        tx.edit::<Interaction>(inner_grp).is_group(true);
        let named_grp_leaf = tx.create();
        tx.edit::<Layout>(named_grp_leaf).width(Length::points(80.0)).height(Length::points(20.0));
        tx.edit::<Visual>(named_grp_leaf).background(base_color);
        let mut p_hit = RowPatch::new();
        p_hit.set(Visual::BACKGROUND, hit_color);
        tx.edit::<Responsive>(named_grp_leaf).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::default().with_group(TargetStateMatch::named("card", InteractionState::OPEN)),
                p_hit.clone(),
            ),
        ])));
        tx.set_children(inner_grp, &[named_grp_leaf]);
        tx.set_children(card_grp, &[inner_grp]);

        // 2. Named `peer/toggle` precedes `peer_target`, while `peer_after` follows it (must NOT match).
        let peer_row = tx.create();
        let peer_before = tx.create();
        tx.edit::<Visual>(peer_before).background(base_color);
        tx.edit::<Responsive>(peer_before).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::default().with_peer(TargetStateMatch::named("toggle", InteractionState::CHECKED)),
                p_hit.clone(),
            ),
        ])));
        let named_peer = tx.create();
        tx.edit::<Responsive>(named_peer).selector_meta(Some(&NodeSelectors::new().with_peer_name("toggle")));
        let peer_target = tx.create();
        tx.edit::<Visual>(peer_target).background(base_color);
        tx.edit::<Responsive>(peer_target).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::default().with_peer(TargetStateMatch::named("toggle", InteractionState::CHECKED)),
                p_hit.clone(),
            ),
        ])));
        let peer_after = tx.create();
        tx.edit::<Responsive>(peer_after).selector_meta(Some(&NodeSelectors::new().with_peer_name("toggle")));
        tx.set_children(peer_row, &[peer_before, named_peer, peer_target, peer_after]);

        // 3. Custom `data-*` existence + exact value matching via `NodeSelectors`.
        let data_node = tx.create();
        tx.edit::<Visual>(data_node).background(base_color);
        tx.edit::<Responsive>(data_node)
            .selector_meta(Some(
                &NodeSelectors::new()
                    .with_data_flag("ready")
                    .with_data_attr("state", "open"),
            ))
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::default()
                    .with_attr(AttrMatch::exists("ready"))
                    .with_attr(AttrMatch::equals("state", "open")),
                p_hit.clone(),
            )])));

        // 4. Bounded `:has(> :checked)` (direct-only) vs `:has([data-flagged])` (descendant).
        let has_direct = tx.create();
        tx.edit::<Visual>(has_direct).background(base_color);
        tx.edit::<Responsive>(has_direct).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::default().with_has_child(HasChildPredicate::state(InteractionState::CHECKED, true)),
                p_hit.clone(),
            ),
        ])));
        let has_desc = tx.create();
        tx.edit::<Visual>(has_desc).background(base_color);
        tx.edit::<Responsive>(has_desc).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::default().with_has_child(HasChildPredicate::attr(AttrMatch::exists("flagged"), false)),
                p_hit.clone(),
            ),
        ])));
        let has_grandchild = tx.create();
        tx.edit::<Accessibility>(has_grandchild).checked(Some(AriaTriState::True));
        tx.edit::<Responsive>(has_grandchild)
            .selector_meta(Some(&NodeSelectors::new().with_data_flag("flagged")));
        tx.set_children(has_desc, &[has_grandchild]);
        tx.set_children(has_direct, &[has_desc]);

        // 5. `NOT_FIRST_CHILD`: `list_hidden` (`display:none`) does NOT count; `list_first` stays base; `list_second` matches!
        let list_wrap = tx.create();
        let list_hidden = tx.create();
        tx.edit::<Layout>(list_hidden).display(Display::None);
        let list_first = tx.create();
        tx.edit::<Visual>(list_first).background(base_color);
        let list_second = tx.create();
        tx.edit::<Visual>(list_second).background(base_color);
        let nfc_rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::default().with_structural(StructuralFlags::NOT_FIRST_CHILD),
            p_hit.clone(),
        )]);
        tx.edit::<Responsive>(list_first).style_rules(Some(&nfc_rules));
        tx.edit::<Responsive>(list_second).style_rules(Some(&nfc_rules));
        tx.set_children(list_wrap, &[list_hidden, list_first, list_second]);

        // 6. Extended `MediaQuery`: `@media print`, `@media not print`, orientation, contrast, forced-colors.
        let media_node = tx.create();
        tx.edit::<Visual>(media_node).background(base_color);
        let mut p_alt = RowPatch::new();
        p_alt.set(Visual::BACKGROUND, alt_color);
        tx.edit::<Responsive>(media_node).style_rules(Some(&StyleRules::new(vec![
            StyleRule::media(MediaQuery::not_print().and_orientation(MediaOrientation::Landscape), p_alt),
            StyleRule::media(
                MediaQuery::print()
                    .and_contrast(MediaContrast::More)
                    .and_forced_colors(true),
                p_hit.clone(),
            ),
        ])));

        // 7. All 5 newly wired ARIA states in 4-byte `InteractionState`.
        let aria_node = tx.create();
        tx.edit::<Visual>(aria_node).background(base_color);
        tx.edit::<Accessibility>(aria_node)
            .pressed(Some(AriaTriState::True))
            .busy(true)
            .required(true)
            .current(Some(AriaCurrent::Page))
            .has_popup(Some(AriaHasPopup::Menu));
        tx.edit::<Responsive>(aria_node).style_rules(Some(&StyleRules::new(vec![
            StyleRule::state(
                InteractionState::PRESSED
                    | InteractionState::BUSY
                    | InteractionState::REQUIRED
                    | InteractionState::CURRENT
                    | InteractionState::HAS_POPUP,
                p_hit,
            ),
        ])));

        tx.set_children(
            NodeId::ROOT,
            &[card_grp, peer_row, data_node, has_direct, list_wrap, media_node, aria_node],
        );
        tx.commit_into(&mut changes);
        (
            card_grp,
            inner_grp,
            named_grp_leaf,
            peer_before,
            named_peer,
            peer_target,
            peer_after,
            data_node,
            has_direct,
            has_desc,
            has_grandchild,
            list_hidden,
            list_first,
            list_second,
            media_node,
            aria_node,
        )
    };
    let _ = (inner_grp, has_grandchild, list_hidden);

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp(600.0, 400.0));
    scene.commit_frame(&store, &changes);

    // Named group: opening `card_grp` matches `named_grp_leaf` across `inner_grp`.
    assert_eq!(bg_of(&scene, &store, named_grp_leaf), base_color);
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(card_grp).expanded(Some(AriaTriState::True));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(bg_of(&scene, &store, named_grp_leaf), hit_color);

    // Named peer: checking `peer_after` (following) does NOT match `peer_target`; checking `named_peer` (preceding) DOES!
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(peer_after).checked(Some(AriaTriState::True));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(bg_of(&scene, &store, peer_target), base_color);
    assert_eq!(bg_of(&scene, &store, peer_before), base_color);
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(named_peer).checked(Some(AriaTriState::True));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(bg_of(&scene, &store, peer_target), hit_color);
    assert_eq!(bg_of(&scene, &store, peer_before), base_color, "peer must only match preceding siblings");

    // `data-*` exact match + presence.
    assert_eq!(bg_of(&scene, &store, data_node), hit_color);
    {
        let mut tx = store.tx();
        tx.edit::<Responsive>(data_node).selector_meta(Some(
            &NodeSelectors::new()
                .with_data_flag("ready")
                .with_data_attr("state", "closed"),
        ));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(bg_of(&scene, &store, data_node), base_color);

    // Bounded `:has()`: `has_direct` (`:has(> :checked)`) must NOT match grandchild; `has_desc` DOES match!
    assert_eq!(bg_of(&scene, &store, has_direct), base_color);
    assert_eq!(bg_of(&scene, &store, has_desc), hit_color);

    // `NOT_FIRST_CHILD`: `list_first` skips `display:none` predecessor, `list_second` matches.
    assert_eq!(bg_of(&scene, &store, list_first), base_color);
    assert_eq!(bg_of(&scene, &store, list_second), hit_color);

    // Extended `MediaQuery` / `MediaEnv`.
    assert_eq!(bg_of(&scene, &store, media_node), alt_color, "landscape + not print");
    scene.set_media_env(MediaEnv {
        width_pt: 600.0,
        height_pt: 400.0,
        is_print: true,
        contrast: MediaContrastPref::More,
        forced_colors: true,
        ..MediaEnv::default()
    });
    scene.commit_frame(&store, &ChangeSet::default());
    assert_eq!(bg_of(&scene, &store, media_node), hit_color, "print + contrast:more + forced-colors:active");

    // All 5 new ARIA states match simultaneously in 4-byte `InteractionState`.
    assert_eq!(core::mem::size_of::<InteractionState>(), 4);
    assert_eq!(bg_of(&scene, &store, aria_node), hit_color);

    // Zero-alloc guard for warm unified `StyleCascade` evaluation across ALL predicate families!
    let nodes = [named_grp_leaf, peer_target, data_node, has_desc, list_second, media_node, aria_node];
    let ((), allocs) = count_allocs(|| {
        for _ in 0..100 {
            for &n in &nodes {
                black_box(bg_of(&scene, &store, n));
            }
        }
    });
    assert_eq!(
        allocs, 0,
        "700x warm unified StyleCascade evaluations across all S1 predicate types must allocate 0 bytes, got {allocs}"
    );
}
