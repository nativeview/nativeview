use std::hint::black_box;

use nativeview_abi::InteractionEvent;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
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
    Accessibility, AriaCurrent, AriaHasPopup, AriaTriState, ContainerType, Display, Interaction,
    Layout, Responsive, Visual, register_core_tables,
};
use nativeview_test_support::count_allocs;

use super::{bg_of, vp};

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
    let _ = outer;

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp(700.0, 400.0));
    scene.commit_frame(&store, &changes);
    assert_eq!(bg_of(&scene, &store, leaf), c_base);
    assert_eq!(bg_of(&scene, &store, multi_leaf), c_base);

    scene.set_viewport(vp(850.0, 400.0));
    scene.commit_frame(&store, &ChangeSet::default());
    assert_eq!(bg_of(&scene, &store, leaf), c_cq);
    assert_eq!(bg_of(&scene, &store, multi_leaf), c_base);

    scene.set_viewport(vp(920.0, 400.0));
    scene.commit_frame(&store, &ChangeSet::default());
    assert_eq!(bg_of(&scene, &store, leaf), c_mcq);
    assert_eq!(bg_of(&scene, &store, multi_leaf), c_multi_cq);

    let r = scene.layout_of(leaf).expect("leaf rect");
    let _ = scene.resolve_mouse(
        &store,
        InteractionEvent::PointerMove,
        r.x + 5.0,
        r.y + 5.0,
        &mut nativeview_abi::EventBatchBuf::new(),
    );
    assert_eq!(bg_of(&scene, &store, leaf), c_mcq_hover);

    scene.set_viewport(vp(850.0, 400.0));
    scene.commit_frame(&store, &ChangeSet::default());
    assert_eq!(bg_of(&scene, &store, leaf), c_cq_hover);

    scene.set_viewport(vp(700.0, 400.0));
    scene.commit_frame(&store, &ChangeSet::default());
    assert_eq!(bg_of(&scene, &store, leaf), c_hover);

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
fn named_group_peer_data_attrs_has_child_not_first_media_ext_aria_and_zero_alloc_cascade() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let hit_color = Rgba::rgb(16, 185, 129);
    let alt_color = Rgba::rgb(239, 68, 68);
    let base_color = Rgba::rgb(30, 41, 59);

    let (
        card_grp,
        named_grp_leaf,
        peer_before,
        named_peer,
        peer_target,
        peer_after,
        data_node,
        has_direct,
        has_desc,
        list_first,
        list_second,
        media_node,
        aria_node,
    ) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(600.0))
            .height(Length::points(400.0));

        let card_grp = tx.create();
        tx.edit::<Layout>(card_grp).width(Length::points(200.0)).height(Length::points(60.0));
        tx.edit::<Responsive>(card_grp)
            .selector_meta(Some(&NodeSelectors::new().with_group_name("card")));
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
        tx.edit::<Responsive>(named_peer)
            .selector_meta(Some(&NodeSelectors::new().with_peer_name("toggle")));
        let peer_target = tx.create();
        tx.edit::<Visual>(peer_target).background(base_color);
        tx.edit::<Responsive>(peer_target).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::default().with_peer(TargetStateMatch::named("toggle", InteractionState::CHECKED)),
                p_hit.clone(),
            ),
        ])));
        let peer_after = tx.create();
        tx.edit::<Responsive>(peer_after)
            .selector_meta(Some(&NodeSelectors::new().with_peer_name("toggle")));
        tx.set_children(peer_row, &[peer_before, named_peer, peer_target, peer_after]);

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
            named_grp_leaf,
            peer_before,
            named_peer,
            peer_target,
            peer_after,
            data_node,
            has_direct,
            has_desc,
            list_first,
            list_second,
            media_node,
            aria_node,
        )
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp(600.0, 400.0));
    scene.commit_frame(&store, &changes);

    assert_eq!(bg_of(&scene, &store, named_grp_leaf), base_color);
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(card_grp).expanded(Some(AriaTriState::True));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(bg_of(&scene, &store, named_grp_leaf), hit_color);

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
    assert_eq!(bg_of(&scene, &store, peer_before), base_color);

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

    assert_eq!(bg_of(&scene, &store, has_direct), base_color);
    assert_eq!(bg_of(&scene, &store, has_desc), hit_color);
    assert_eq!(bg_of(&scene, &store, list_first), base_color);
    assert_eq!(bg_of(&scene, &store, list_second), hit_color);
    assert_eq!(bg_of(&scene, &store, media_node), alt_color);

    scene.set_media_env(MediaEnv {
        width_pt: 600.0,
        height_pt: 400.0,
        is_print: true,
        contrast: MediaContrastPref::More,
        forced_colors: true,
        ..MediaEnv::default()
    });
    scene.commit_frame(&store, &ChangeSet::default());
    assert_eq!(bg_of(&scene, &store, media_node), hit_color);
    assert_eq!(core::mem::size_of::<InteractionState>(), 4);
    assert_eq!(bg_of(&scene, &store, aria_node), hit_color);

    let nodes = [named_grp_leaf, peer_target, data_node, has_desc, list_second, media_node, aria_node];
    let ((), allocs) = count_allocs(|| {
        for _ in 0..100 {
            for &n in &nodes {
                black_box(bg_of(&scene, &store, n));
            }
        }
    });
    assert_eq!(allocs, 0);
}
