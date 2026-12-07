//! Regression tests for the 8 fresh-eyes adversarial review fixes on Wave 3.11:
//! 1. Partial `Transform` patches merging word-by-word across `base -> @media -> @container -> state`.
//! 2. Mutating/detaching `Interaction::STATE_RULES` on an active node updating `was_transformed` & Taffy.
//! 3. Ancestor `@container { direction: rtl }` propagating to descendant paragraphs & dry-run `@media` RTL.
//! 7. Step 7 `point_in_text_foreground` honoring `TextAlign::End` and RTL `TextAlign::Start`.

use nativeview_abi::{EventBatchBuf, InteractionEvent, NV_BASE_DIR_RTL};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, SizeConstraints, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::container::{ContainerQuery, ContainerRule, ContainerRules};
use nativeview_tables::interaction::{InteractionState, StateStyleRule};
use nativeview_tables::media::{MediaEnv, MediaQuery, ResponsiveRule};
use nativeview_tables::tables::{
    ContainerType, Direction, Interaction, Layout, Overflow, Position, Responsive,
    ResponsiveRules, StateRules, TextAlign, TextContent, Transform, Typography, Visual,
    core_realization_order,
};

fn vp(width: f32, height: f32) -> Viewport {
    Viewport { width, height, scale_factor: 1.0 }
}

fn patch_prop<T: nativeview_store::NvTable, V: nativeview_store::ScalarField>(
    prop: nativeview_store::Prop<T, V>,
    value: V,
) -> RowPatch {
    let mut p = RowPatch::new();
    p.set(prop, value);
    p
}

fn scene_with<R>(
    width: f32,
    height: f32,
    build: impl FnOnce(&mut Transaction<'_>) -> R,
) -> (NodeStore, LaidOutScene<TaffyStoreLayout>, R) {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let r = {
        let mut tx = store.tx();
        let r = build(&mut tx);
        tx.commit_into(&mut changes);
        r
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp(width, height));
    scene.commit_frame(&store, &changes);
    (store, scene, r)
}

#[test]
fn partial_state_transform_merges_word_by_word_without_clobbering_base_or_media() {
    // Base `{ scale_x: 2.0 }`, `@media { rotate_deg: 15.0 }`, `:hover { translate_x: 0.0, origin_x: 0.25 }`:
    // partial `:hover` patch MUST preserve `scale_x: 2.0` and `rotate_deg: 15.0` across
    // `effective_transform`, `StackingPlan`, and Taffy `is_containing_block`!
    let (store, mut scene, (parent, oof)) = scene_with(800.0, 600.0, |tx| {
        let parent = tx.create();
        tx.edit::<Layout>(parent)
            .position(Position::Absolute)
            .inset_left(Length::points(100.0))
            .inset_top(Length::points(100.0))
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Transform>(parent).scale_x(2.0);
        tx.edit::<Responsive>(parent).rules(Some(&ResponsiveRules::new(vec![ResponsiveRule {
            query: MediaQuery::min_width(500),
            patch: patch_prop(Transform::ROTATE_DEG, 15.0),
        }])));
        tx.edit::<Interaction>(parent).listen(InteractionEvent::Press);
        let mut partial_hover = RowPatch::new();
        partial_hover.set(Transform::TRANSLATE_X, 0.0);
        partial_hover.set(Transform::ORIGIN_X, 0.25);
        tx.set_resource(
            parent,
            Interaction::STATE_RULES,
            Some(&StateRules::new(vec![StateStyleRule::new(
                InteractionState::HOVER,
                partial_hover,
            )])),
        );

        let oof = tx.create();
        tx.edit::<Layout>(oof)
            .position(Position::Fixed)
            .inset_left(Length::points(5.0))
            .inset_top(Length::points(5.0))
            .width(Length::points(20.0))
            .height(Length::points(20.0));

        tx.set_children(parent, &[oof]);
        tx.set_children(NodeId::ROOT, &[parent]);
        (parent, oof)
    });

    // Unhovered: parent has merged `scale_x: 2.0` + `rotate_deg: 15.0` -> CB for `oof`.
    let tf0 = scene.effective_transform(&store, parent).expect("base+media transform");
    assert_eq!(tf0.scale_x, 2.0);
    assert_eq!(tf0.rotate_deg, 15.0);
    assert_eq!(tf0.origin_x, 0.5);
    assert_eq!((scene.layout_of(oof).unwrap().x, scene.layout_of(oof).unwrap().y), (105.0, 105.0));

    // Hover parent: partial `:hover` patch sets `translate_x: 0.0, origin_x: 0.25` WITHOUT
    // clobbering `scale_x: 2.0` or `rotate_deg: 15.0`!
    let _ = scene.resolve_mouse(
        &store,
        InteractionEvent::PointerMove,
        200.0,
        200.0,
        &mut EventBatchBuf::new(),
    );
    let tf1 = scene.effective_transform(&store, parent).expect("merged transform on hover");
    assert_eq!(tf1.scale_x, 2.0, "base scale_x must not be clobbered by partial :hover transform");
    assert_eq!(tf1.rotate_deg, 15.0, "@media rotate_deg must not be clobbered by partial :hover transform");
    assert_eq!(tf1.origin_x, 0.25, ":hover origin_x must apply");
    assert_eq!(
        (scene.layout_of(oof).unwrap().x, scene.layout_of(oof).unwrap().y),
        (105.0, 105.0),
        "parent must remain OOF containing block under partial :hover transform"
    );
}

#[test]
fn mutating_and_detaching_state_rules_on_active_node_updates_transform_cb_and_taffy() {
    let (mut store, mut scene, (parent, oof)) = scene_with(800.0, 600.0, |tx| {
        let parent = tx.create();
        tx.edit::<Layout>(parent)
            .position(Position::Absolute)
            .inset_left(Length::points(100.0))
            .inset_top(Length::points(100.0))
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Visual>(parent)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        tx.edit::<Interaction>(parent).listen(InteractionEvent::Press);

        let oof = tx.create();
        tx.edit::<Layout>(oof)
            .position(Position::Fixed)
            .inset_left(Length::points(5.0))
            .inset_top(Length::points(5.0))
            .width(Length::points(30.0))
            .height(Length::points(30.0));

        tx.set_children(parent, &[oof]);
        tx.set_children(NodeId::ROOT, &[parent]);
        (parent, oof)
    });

    // Hover `parent` FIRST while it has NO StateRules.
    let _ = scene.resolve_mouse(
        &store,
        InteractionEvent::PointerMove,
        200.0,
        200.0,
        &mut EventBatchBuf::new(),
    );
    assert_eq!((scene.layout_of(oof).unwrap().x, scene.layout_of(oof).unwrap().y), (5.0, 5.0));

    // Attach `:hover { translate_x: 12.0 }` on the ALREADY-hovered `parent`!
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.set_resource(
            parent,
            Interaction::STATE_RULES,
            Some(&StateRules::new(vec![StateStyleRule::new(
                InteractionState::HOVER,
                patch_prop(Transform::TRANSLATE_X, 12.0),
            )])),
        );
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(
        (scene.layout_of(oof).unwrap().x, scene.layout_of(oof).unwrap().y),
        (105.0, 105.0),
        "attaching :hover transform on an already-hovered node must update Taffy CB"
    );

    // Detach `Interaction` row completely while `parent` was hovered -> must reset `was_transformed`
    // and move `oof` back to viewport CB `(5, 5)`!
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.detach::<Interaction>(parent);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(
        (scene.layout_of(oof).unwrap().x, scene.layout_of(oof).unwrap().y),
        (5.0, 5.0),
        "detaching Interaction::STATE_RULES must clear was_transformed and relayout OOF child"
    );
}

#[test]
fn ancestor_container_rtl_propagates_to_descendant_paragraph_and_dry_run_media_rtl() {
    let (mut store, mut scene, (cont, para)) = scene_with(800.0, 600.0, |tx| {
        let cont = tx.create();
        tx.edit::<Layout>(cont)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .container_type(ContainerType::InlineSize);

        // Ancestor (NOT `para` itself!) sets `direction: rtl` via `@container`.
        let anc = tx.create();
        tx.edit::<Responsive>(anc).container_rules(Some(&ContainerRules::new(vec![
            ContainerRule::new(
                ContainerQuery::max_width(400),
                patch_prop(Layout::DIRECTION, Direction::Rtl),
            ),
        ])));

        let para = tx.create();
        tx.edit::<TextContent>(para).text("Inherited RTL");

        tx.set_children(anc, &[para]);
        tx.set_children(cont, &[anc]);
        tx.set_children(NodeId::ROOT, &[cont]);
        (cont, para)
    });

    assert_eq!(
        scene.paragraphs().unwrap().paragraph_view(&store, para).unwrap().base_direction,
        NV_BASE_DIR_RTL,
        "ancestor @container direction: rtl must propagate to descendant paragraph"
    );

    // Resize container past 400px -> ancestor @container stops matching -> paragraph leaves RTL.
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(cont).width(Length::points(500.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_ne!(
        scene.paragraphs().unwrap().paragraph_view(&store, para).unwrap().base_direction,
        NV_BASE_DIR_RTL,
        "widening container must clear ancestor @container RTL on descendant paragraph"
    );

    // Dry-run `@media { direction: rtl }`: fresh `TaffyStoreLayout` (no committed pass) runs
    // `DryRunScratch::populate_inheritance`, which must propagate `@media { direction: rtl }`
    // from `anc` to descendant paragraph `leaf` (verified via a direction-sensitive `TextMeasurer`).
    struct DirProbeMeasurer;
    impl nativeview_layout::TextMeasurer for DirProbeMeasurer {
        fn measure(&self, _: &str, _: &nativeview_layout::TextStyle<&str>, _: Option<f32>) -> (f32, f32) {
            (22.0, 20.0)
        }
        fn measure_paragraph(
            &self,
            paragraph: &nativeview_abi::NvTextParagraphView,
            _: Option<f32>,
        ) -> (f32, f32) {
            if paragraph.base_direction == NV_BASE_DIR_RTL { (111.0, 20.0) } else { (22.0, 20.0) }
        }
    }

    let mut dry_store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let anc = {
        let mut tx = dry_store.tx();
        let anc = tx.create();
        tx.edit::<Responsive>(anc).rules(Some(&ResponsiveRules::new(vec![ResponsiveRule {
            query: MediaQuery::min_width(500),
            patch: patch_prop(Layout::DIRECTION, Direction::Rtl),
        }])));
        let leaf = tx.create();
        tx.edit::<TextContent>(leaf).text("Probe");
        tx.set_children(anc, &[leaf]);
        tx.set_children(NodeId::ROOT, &[anc]);
        tx.commit_into(&mut changes);
        anc
    };
    let mut engine = TaffyStoreLayout::new();
    engine.set_text_measurer(std::sync::Arc::new(DirProbeMeasurer));
    engine.sync_changes(&dry_store, &changes);
    let constraints = SizeConstraints { min_w: 0.0, min_h: 0.0, max_w: 800.0, max_h: 600.0 };

    engine.set_media_env(MediaEnv { width_pt: 800.0, height_pt: 600.0, ..MediaEnv::default() });
    let m_rtl = engine.measure_root(&dry_store, anc, constraints, false);
    assert_eq!(m_rtl.width, 111.0, "dry-run must propagate ancestor @media direction: rtl");

    engine.set_media_env(MediaEnv { width_pt: 400.0, height_pt: 600.0, ..MediaEnv::default() });
    let m_ltr = engine.measure_root(&dry_store, anc, constraints, false);
    assert_eq!(m_ltr.width, 22.0, "dry-run below @media breakpoint must clear RTL");
}

#[derive(nativeview_store::NvTable)]
#[nv_table(name = "test.step7_rtl_host", storage = "sparse", flags = "publish | no_inline_context")]
#[allow(dead_code)]
struct Step7RtlHost {
    #[effect(paint)]
    pub tag: u32,
}

#[test]
fn step7_foreground_text_hit_test_honors_end_and_rtl_start() {
    let build_case = |dir: Direction, align: TextAlign| {
        scene_with(800.0, 600.0, |tx| {
            let sc = tx.create();
            tx.edit::<Step7RtlHost>(sc).tag(1);
            tx.edit::<Layout>(sc)
                .position(Position::Relative)
                .direction(dir)
                .width(Length::points(300.0))
                .height(Length::points(100.0));
            tx.edit::<Visual>(sc).z_index(Some(0));
            tx.edit::<TextContent>(sc).text("Hi");
            tx.edit::<Typography>(sc).text_align(align).font_size(16.0);
            tx.edit::<Interaction>(sc).listen(InteractionEvent::Press);

            let neg = tx.create();
            tx.edit::<Layout>(neg)
                .position(Position::Absolute)
                .inset_left(Length::points(0.0))
                .inset_top(Length::points(0.0))
                .width(Length::points(300.0))
                .height(Length::points(100.0));
            tx.edit::<Visual>(neg).z_index(Some(-1));
            tx.edit::<Interaction>(neg).listen(InteractionEvent::Press);

            tx.set_children(sc, &[neg]);
            tx.set_children(NodeId::ROOT, &[sc]);
            (sc, neg)
        })
    };

    // 1. LTR + TextAlign::End -> right-aligned (misses x=5 -> hits neg; hits x=295 -> hits sc).
    let (store, scene, (sc, neg)) = build_case(Direction::Ltr, TextAlign::End);
    assert_eq!(scene.hit_test(&store, 5.0, 8.0), Some(neg));
    assert_eq!(scene.hit_test(&store, 295.0, 8.0), Some(sc));

    // 2. RTL + TextAlign::Start -> right-aligned (misses x=5 -> hits neg; hits x=295 -> hits sc).
    let (store, scene, (sc, neg)) = build_case(Direction::Rtl, TextAlign::Start);
    assert_eq!(scene.hit_test(&store, 5.0, 8.0), Some(neg));
    assert_eq!(scene.hit_test(&store, 295.0, 8.0), Some(sc));

    // 3. RTL + TextAlign::End -> left-aligned (hits x=5 -> hits sc; misses x=295 -> hits neg).
    let (store, scene, (sc, neg)) = build_case(Direction::Rtl, TextAlign::End);
    assert_eq!(scene.hit_test(&store, 5.0, 8.0), Some(sc));
    assert_eq!(scene.hit_test(&store, 295.0, 8.0), Some(neg));
}
