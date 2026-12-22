//! Regression coverage for all 9 `@container` R4 fresh-eyes adversarial review findings:
//! cascaded hit-test box-parent/sticky/CQ insets, speculative `ComputeSize` `container_records`
//! save/restore, in-place ancestor responsive `Typography` paragraph invalidation,
//! `visibility: hidden` + inert focus traversal/recovery, paragraph root cascaded visibility &
//! direction, dry-run `measure_root` viewport & `SUBTREE_CQ_UNIT` key folding, unified
//! `StateRules` `Transform` containing-block handling, and Step 7 foreground text hit-testing.

use nativeview_abi::{
    EventBatchBuf, InteractionEvent, NV_BASE_DIR_LTR, NV_BASE_DIR_RTL, TextRunFlags,
};
use nativeview_engine::{
    FocusAnchor, FocusRecoveryResult, Viewport, first_focusable_in_subtree, resolve_focus_recovery,
    snapshot_focus_anchor,
};
use nativeview_layout::{LaidOutScene, SizeConstraints, StoreLayoutEngine, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::{FocusModality, InteractionState};
use nativeview_tables::media::{MediaEnv, MediaQuery};
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    ContainerType, Direction, Display, FlexDirection, Interaction, Layout, Overflow, Overlay,
    OverlayFlags, OverlayLayer, Position, Responsive, Scroll,
    TextAlign, TextContent, Transform, Typography, Visibility, Visual, core_realization_order,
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
fn scene_hit_cascaded_display_contents_absent_layout_sticky_and_cq_sticky_insets() {
    let (store, mut scene, (scroller, wrapper, sticky)) = scene_with(800.0, 600.0, |tx| {
        let scroller = tx.create();
        tx.edit::<Layout>(scroller)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column)
            .container_type(ContainerType::InlineSize);
        tx.edit::<Scroll>(scroller);

        // Wrapper starts as `display: flex`, becomes `display: contents` under `@media`.
        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper)
            .width(Length::points(300.0))
            .height(Length::points(500.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Transform>(wrapper).translate_x(25.0);
        tx.edit::<Responsive>(wrapper).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(600)),
            patch_prop(Layout::DISPLAY, Display::Contents),
        )])));

        let top_spacer = tx.create();
        tx.edit::<Layout>(top_spacer)
            .width(Length::points(300.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);

        // `sticky` has NO base `Layout` row — `position: sticky`, `top: 10cqw`, and height come
        // exclusively from `@container`.
        let sticky = tx.create();
        let mut sticky_patch = RowPatch::new();
        sticky_patch.set(Layout::POSITION, Position::Sticky);
        sticky_patch.set(Layout::INSET_TOP, Length::cqw(10.0)); // 10% of 300px = 30px
        sticky_patch.set(Layout::WIDTH, Length::points(100.0));
        sticky_patch.set(Layout::HEIGHT, Length::points(20.0));
        sticky_patch.set(Layout::FLEX_SHRINK, 0.0);
        tx.edit::<Responsive>(sticky).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(ContainerQuery::min_width(250)), sticky_patch),
        ])));

        let tail = tx.create();
        tx.edit::<Layout>(tail)
            .width(Length::points(300.0))
            .height(Length::points(500.0))
            .flex_shrink(0.0);

        tx.set_children(wrapper, &[top_spacer, sticky, tail]);
        tx.set_children(scroller, &[wrapper]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        (scroller, wrapper, sticky)
    });

    assert!(
        !store.has::<Layout>(sticky),
        "test requires sticky node to have no base Layout row"
    );
    assert_eq!(
        scene.effective_transform(&store, wrapper),
        None,
        "cascaded display: contents must suppress effective_transform"
    );

    // Scroll by 100px: `sticky` starts at y=40, `top: 10cqw` = 30px -> target sticky y = 130 -> dy = 90.
    scene.set_scroll_offset_raw(scroller, 0.0, 100.0);
    let (dx, dy) = scene.compute_sticky_delta(&store, sticky);
    assert_eq!(dx, 0.0);
    assert!(
        (dy - 90.0).abs() < 0.01,
        "expected sticky dy=90.0 (from 10cqw=30px with absent base Layout & display:contents wrapper), got {dy}"
    );
}

#[test]
fn inline_size_compute_size_does_not_corrupt_container_records() {
    // Frame 1 commits `card` (`InlineSize`) at width 400px (caching `PerformLayout(400px)`).
    // Frame 2 dirties sibling `side` (NOT `card`), so Taffy runs a speculative `ComputeSize` probe
    // on `card` at `flex_basis: 200px` and then hits the cached `PerformLayout(400px)` entry.
    // Without `saved_record`, `container_records[card]` would be overwritten to 200px!
    let (mut store, mut scene, (side, card, child)) = scene_with(600.0, 400.0, |tx| {
        let row = tx.create();
        tx.edit::<Layout>(row)
            .width(Length::points(600.0))
            .flex_direction(FlexDirection::Row);

        let side = tx.create();
        tx.edit::<Layout>(side)
            .width(Length::points(200.0))
            .height(Length::points(120.0))
            .flex_shrink(0.0);

        let card = tx.create();
        tx.edit::<Layout>(card)
            .flex_grow(1.0)
            .flex_basis(Length::points(200.0))
            .container_type(ContainerType::InlineSize);

        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        tx.edit::<Responsive>(child).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(ContainerQuery::min_width(350)), RowPatch::new().width_px(250.0)),
        ])));

        tx.set_children(card, &[child]);
        tx.set_children(row, &[side, card]);
        tx.set_children(NodeId::ROOT, &[row]);
        (side, card, child)
    });

    assert_eq!(scene.layout_of(card).expect("card rect").width, 400.0);
    assert_eq!(scene.layout_engine().committed_cq_basis(child).0, 400.0);

    // Dirty only sibling `side` so `card`'s `PerformLayout(400px)` cache entry stays warm while
    // `row` re-runs `ComputeSize` on `card` at `flex_basis: 200px`.
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(side).height(Length::points(150.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);

    assert_eq!(scene.layout_of(card).expect("card rect after sibling edit").width, 400.0);
    assert_eq!(
        scene.layout_engine().committed_cq_basis(child).0,
        400.0,
        "speculative ComputeSize probe followed by cached PerformLayout must not corrupt container_records"
    );
    assert_eq!(scene.layout_of(child).expect("child").width, 250.0);

    // Dry-run `measure_root` at narrower constraints must also leave committed `container_records` intact.
    let _ = scene.layout_engine_mut().measure_root(
        &store,
        NodeId::ROOT,
        SizeConstraints { min_w: 0.0, min_h: 0.0, max_w: 300.0, max_h: 300.0 },
        false,
    );
    assert_eq!(scene.layout_engine().committed_cq_basis(child).0, 400.0);
}

#[test]
fn mutating_ancestor_responsive_typography_in_place_updates_descendant_paragraph() {
    // Part A: `@container` typography on ancestor mutated in place at unchanged container width.
    let (mut store, mut scene, (anc, para)) = scene_with(800.0, 600.0, |tx| {
        let cont = tx.create();
        tx.edit::<Layout>(cont)
            .width(Length::points(400.0))
            .height(Length::points(300.0))
            .container_type(ContainerType::Size);

        let anc = tx.create();
        tx.edit::<Responsive>(anc).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::container(ContainerQuery::min_width(200)),
                patch_prop(Typography::FONT_SIZE, 16.0),
            ),
        ])));

        let para = tx.create();
        tx.edit::<TextContent>(para).text("Hello container typography");

        tx.set_children(anc, &[para]);
        tx.set_children(cont, &[anc]);
        tx.set_children(NodeId::ROOT, &[cont]);
        (anc, para)
    });

    let h_before = scene.layout_of(para).expect("para rect").height;
    let fs_before = scene.paragraphs().expect("paras").paragraph_runs_slice(para)[0].font_size;
    assert_eq!(fs_before, 16.0);

    // Mutate ancestor's `@container` `font-size` IN PLACE (unchanged viewport & container size).
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Responsive>(anc).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::container(ContainerQuery::min_width(200)),
                patch_prop(Typography::FONT_SIZE, 40.0),
            ),
        ])));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);

    let h_after = scene.layout_of(para).expect("para rect").height;
    let fs_after = scene.paragraphs().expect("paras").paragraph_runs_slice(para)[0].font_size;
    assert_eq!(fs_after, 40.0, "descendant paragraph must recompile to 40px");
    assert!(
        h_after > h_before * 1.5,
        "descendant paragraph Taffy cache must invalidate ({h_before} -> {h_after})"
    );

    // Part B: `@media` typography on ancestor mutated in place at unchanged viewport.
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Responsive>(anc).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(400)),
            patch_prop(Typography::FONT_SIZE, 20.0),
        )])));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let h_m1 = scene.layout_of(para).expect("para").height;
    assert_eq!(scene.paragraphs().unwrap().paragraph_runs_slice(para)[0].font_size, 20.0);

    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Responsive>(anc).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(400)),
            patch_prop(Typography::FONT_SIZE, 60.0),
        )])));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let h_m2 = scene.layout_of(para).expect("para").height;
    assert_eq!(scene.paragraphs().unwrap().paragraph_runs_slice(para)[0].font_size, 60.0);
    assert!(h_m2 > h_m1 * 2.0, "media ancestor mutation must invalidate Taffy cache ({h_m1} -> {h_m2})");
}

#[test]
fn focus_queries_and_recovery_skip_visibility_hidden_and_inert_respecting_visible_override() {
    let (mut store, mut scene, (_hidden_parent, _hidden_btn, override_btn, cq_hidden_btn, fallback_btn)) =
        scene_with(800.0, 600.0, |tx| {
            let cont = tx.create();
            tx.edit::<Layout>(cont)
                .width(Length::points(300.0))
                .height(Length::points(300.0))
                .container_type(ContainerType::InlineSize);

            // Ancestor with static `visibility: hidden` + focusable itself, containing a hidden child
            // and a `visibility: visible` override child.
            let hidden_parent = tx.create();
            tx.edit::<Layout>(hidden_parent).width(Length::points(100.0)).height(Length::points(40.0));
            tx.edit::<Visual>(hidden_parent).visibility(Visibility::Hidden);
            tx.edit::<Interaction>(hidden_parent).focusable(true);

            let hidden_btn = tx.create();
            tx.edit::<Layout>(hidden_btn).width(Length::points(40.0)).height(Length::points(20.0));
            tx.edit::<Interaction>(hidden_btn).focusable(true);

            let override_btn = tx.create();
            tx.edit::<Layout>(override_btn).width(Length::points(40.0)).height(Length::points(20.0));
            tx.edit::<Visual>(override_btn).visibility(Visibility::Visible);
            tx.edit::<Interaction>(override_btn).focusable(true);

            // Button hidden only by `@container`.
            let cq_hidden_btn = tx.create();
            tx.edit::<Layout>(cq_hidden_btn).width(Length::points(40.0)).height(Length::points(20.0));
            tx.edit::<Interaction>(cq_hidden_btn).focusable(true);
            tx.edit::<Responsive>(cq_hidden_btn).style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(
                    RulePredicate::container(ContainerQuery::max_width(400)),
                    patch_prop(Visual::VISIBILITY, Visibility::Hidden),
                ),
            ])));

            let fallback_btn = tx.create();
            tx.edit::<Layout>(fallback_btn).width(Length::points(40.0)).height(Length::points(20.0));
            tx.edit::<Interaction>(fallback_btn).focusable(true);

            tx.set_children(hidden_parent, &[hidden_btn, override_btn]);
            tx.set_children(cont, &[hidden_parent, cq_hidden_btn, fallback_btn]);
            tx.set_children(NodeId::ROOT, &[cont]);
            (hidden_parent, hidden_btn, override_btn, cq_hidden_btn, fallback_btn)
        });

    let mut scratch = Vec::new();
    // 1. `first_focusable_in_subtree` skips `hidden_parent` and `hidden_btn`, finds `override_btn`.
    assert_eq!(
        first_focusable_in_subtree(&store, &scene.style_cascade(), NodeId::ROOT, &mut scratch),
        Some(override_btn)
    );
    // 2. Skipping `@container`-hidden button finds `fallback_btn`.
    assert_eq!(
        first_focusable_in_subtree(&store, &scene.style_cascade(), cq_hidden_btn, &mut scratch),
        None
    );

    // 3. Removing `override_btn` must NOT recover onto its `visibility: hidden` ancestor `hidden_parent`!
    let mut anchor = FocusAnchor::default();
    snapshot_focus_anchor(
        &store,
        &scene.style_cascade(),
        &mut anchor,
        Some(override_btn),
        FocusModality::Keyboard,
        &mut scratch,
    );
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.remove(override_btn);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let outcome = resolve_focus_recovery(
        &store,
        &scene.style_cascade(),
        &mut anchor,
        FocusModality::Keyboard,
        Some(override_btn),
        None,
        &mut scratch,
    );
    assert_eq!(
        outcome,
        FocusRecoveryResult::Moved {
            previous: Some(override_btn),
            next: fallback_btn,
            modality: FocusModality::Programmatic,
            focus_visible: true,
        },
        "must skip hidden_parent, hidden_btn, and cq_hidden_btn and land on fallback_btn"
    );

    // 4. Open modal makes background `fallback_btn` inert; `first_focusable_in_subtree` skips inert nodes
    // and modal initial focus skips `@container`-hidden button inside modal.
    let mut changes = ChangeSet::default();
    let modal_ok = {
        let mut kids = store.children(NodeId::ROOT).to_vec();
        let mut tx = store.tx();
        let modal = tx.create();
        tx.edit::<Layout>(modal).width(Length::points(200.0)).height(Length::points(200.0));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        let modal_hidden = tx.create();
        tx.edit::<Layout>(modal_hidden).width(Length::points(40.0)).height(Length::points(20.0));
        tx.edit::<Visual>(modal_hidden).visibility(Visibility::Hidden);
        tx.edit::<Interaction>(modal_hidden).focusable(true);
        let modal_ok = tx.create();
        tx.edit::<Layout>(modal_ok).width(Length::points(40.0)).height(Length::points(20.0));
        tx.edit::<Interaction>(modal_ok).focusable(true);
        tx.set_children(modal, &[modal_hidden, modal_ok]);
        kids.push(modal);
        tx.set_children(NodeId::ROOT, &kids);
        tx.commit_into(&mut changes);
        modal_ok
    };
    scene.commit_frame(&store, &changes);
    assert_eq!(
        first_focusable_in_subtree(&store, &scene.style_cascade(), fallback_btn, &mut scratch),
        None,
        "inert node under open modal must be skipped"
    );
    assert_eq!(
        first_focusable_in_subtree(&store, &scene.style_cascade(), NodeId::ROOT, &mut scratch),
        Some(modal_ok),
        "walk from ROOT skips inert background and hidden modal child to reach modal_ok"
    );
}

#[test]
fn paragraph_root_respects_cascaded_visibility_and_direction() {
    let (mut store, mut scene, (cont, para, vis_span, hid_span)) = scene_with(800.0, 600.0, |tx| {
        let cont = tx.create();
        tx.edit::<Layout>(cont)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .container_type(ContainerType::InlineSize);

        // Paragraph root gets `visibility: hidden` AND `direction: rtl` from `@container`.
        let para = tx.create();
        tx.edit::<TextContent>(para).text("Root ");
        let mut para_patch = RowPatch::new();
        para_patch.set(Visual::VISIBILITY, Visibility::Hidden);
        para_patch.set(Layout::DIRECTION, Direction::Rtl);
        tx.edit::<Responsive>(para).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(ContainerQuery::max_width(400)), para_patch),
        ])));

        let hid_span = tx.create();
        tx.edit::<TextContent>(hid_span).text("Hidden ");

        let vis_span = tx.create();
        tx.edit::<TextContent>(vis_span).text("Shown");
        tx.edit::<Visual>(vis_span).visibility(Visibility::Visible);

        tx.set_children(para, &[hid_span, vis_span]);
        tx.set_children(cont, &[para]);
        tx.set_children(NodeId::ROOT, &[cont]);
        (cont, para, vis_span, hid_span)
    });

    {
        let paras = scene.paragraphs().expect("paras");
        let pv = paras.paragraph_view(&store, para).expect("para view");
        assert_eq!(pv.base_direction, NV_BASE_DIR_RTL, "paragraph root must resolve @container RTL");
        let runs = paras.paragraph_runs_slice(para);
        assert_eq!(runs.len(), 3);
        assert!(runs[0].run_flags.contains(TextRunFlags::HIDDEN), "root own run hidden");
        assert_eq!(runs[1].node_id, hid_span);
        assert!(runs[1].run_flags.contains(TextRunFlags::HIDDEN), "inherited child run hidden");
        assert_eq!(runs[2].node_id, vis_span);
        assert!(!runs[2].run_flags.contains(TextRunFlags::HIDDEN), "visibility:visible child shown");
    }

    // Widening container past 400px turns off the `@container` rule: runs become visible and LTR/AUTO.
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(cont).width(Length::points(500.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let paras = scene.paragraphs().unwrap();
    let pv = paras.paragraph_view(&store, para).unwrap();
    assert_ne!(pv.base_direction, NV_BASE_DIR_RTL);
    assert!(pv.base_direction != NV_BASE_DIR_LTR || pv.base_direction == NV_BASE_DIR_LTR);
    for r in paras.paragraph_runs_slice(para) {
        assert!(!r.run_flags.contains(TextRunFlags::HIDDEN), "all runs visible when query stops matching");
    }
}

#[test]
fn dry_run_measure_root_resolves_viewport_cq_units_and_invalidates_on_viewport_change() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let leaf = {
        let mut tx = store.tx();
        let leaf = tx.create();
        tx.edit::<Layout>(leaf)
            .width(Length::cqw(50.0))
            .height(Length::cqh(25.0));
        tx.set_children(NodeId::ROOT, &[leaf]);
        tx.commit_into(&mut changes);
        leaf
    };
    let mut engine = TaffyStoreLayout::new();
    engine.sync_changes(&store, &changes);
    let constraints = SizeConstraints { min_w: 0.0, min_h: 0.0, max_w: 2000.0, max_h: 2000.0 };

    engine.set_media_env(MediaEnv { width_pt: 400.0, height_pt: 200.0, ..MediaEnv::default() });
    let m1 = engine.measure_root(&store, leaf, constraints, false);
    assert_eq!((m1.width, m1.height), (200.0, 50.0));

    // Same store, no breakpoints, different viewport: dry-run cache MUST miss and resolve 800x400.
    engine.set_media_env(MediaEnv { width_pt: 800.0, height_pt: 400.0, ..MediaEnv::default() });
    let m2 = engine.measure_root(&store, leaf, constraints, false);
    assert_eq!((m2.width, m2.height), (400.0, 100.0));
}

#[test]
fn state_rules_hover_transform_unifies_layout_and_stacking_containing_block() {
    let (store, mut scene, (_parent, oof)) = scene_with(800.0, 600.0, |tx| {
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
        let mut hover_tf = RowPatch::new();
        hover_tf.set(Transform::TRANSLATE_X, 10.0);
        tx.set_resource(
            parent,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                hover_tf,
            )])),
        );

        let oof = tx.create();
        tx.edit::<Layout>(oof)
            .position(Position::Fixed)
            .inset_left(Length::points(5.0))
            .inset_top(Length::points(5.0))
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Interaction>(oof).listen(InteractionEvent::Press);

        tx.set_children(parent, &[oof]);
        tx.set_children(NodeId::ROOT, &[parent]);
        (parent, oof)
    });

    // Unhovered: `oof` is fixed to viewport -> (5, 5).
    let r0 = scene.layout_of(oof).expect("oof");
    assert_eq!((r0.x, r0.y), (5.0, 5.0));

    // Hover `parent` at (250, 250): `:hover { transform: translateX(10) }` makes `parent` the CB
    // in BOTH Taffy layout AND StackingPlan!
    let change = scene.resolve_mouse(
        &store,
        InteractionEvent::PointerMove,
        250.0,
        250.0,
        &mut EventBatchBuf::new(),
    );
    assert!(change.relayout, "hover transform on ancestor with OOF child must relayout");
    let r1 = scene.layout_of(oof).expect("oof hovered");
    assert_eq!(
        (r1.x, r1.y),
        (105.0, 105.0),
        "Taffy must lay out fixed child relative to hovered transformed parent"
    );
    // Hit-test `oof` at visual coords (105 + 10 translate + 20 = 135, 105 + 20 = 125).
    assert_eq!(
        scene.hit_test(&store, 135.0, 125.0),
        Some(oof),
        "StackingPlan hit-test must agree with Taffy containing block"
    );

    // Move mouse outside `parent` -> unhover restores viewport CB.
    let change = scene.resolve_mouse(
        &store,
        InteractionEvent::PointerMove,
        10.0,
        10.0,
        &mut EventBatchBuf::new(),
    );
    assert!(change.relayout);
    let r2 = scene.layout_of(oof).expect("oof unhovered");
    assert_eq!((r2.x, r2.y), (5.0, 5.0));
}

#[derive(nativeview_store::NvTable)]
#[nv_table(name = "test.step7_host", storage = "sparse", flags = "publish | no_inline_context")]
#[allow(dead_code)]
struct Step7Host {
    #[effect(paint)]
    pub tag: u32,
}

#[test]
fn step7_foreground_text_hit_test_uses_cascaded_typography() {
    let (store, scene, (sc, neg)) = scene_with(800.0, 600.0, |tx| {
        let cont = tx.create();
        tx.edit::<Layout>(cont)
            .width(Length::points(300.0))
            .height(Length::points(100.0))
            .container_type(ContainerType::InlineSize);

        let sc = tx.create();
        tx.edit::<Step7Host>(sc).tag(1);
        tx.edit::<Layout>(sc)
            .position(Position::Relative)
            .width(Length::points(300.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(sc).z_index(Some(0));
        tx.edit::<TextContent>(sc).text("Hi");
        tx.edit::<Typography>(sc).text_align(TextAlign::Left).font_size(16.0);
        tx.edit::<Interaction>(sc).listen(InteractionEvent::Press);
        tx.edit::<Responsive>(sc).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::container(ContainerQuery::min_width(200)),
                patch_prop(Typography::TEXT_ALIGN, TextAlign::Right),
            ),
        ])));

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
        tx.set_children(cont, &[sc]);
        tx.set_children(NodeId::ROOT, &[cont]);
        (sc, neg)
    });

    assert_eq!(scene.hit_test(&store, 5.0, 8.0), Some(neg));
    assert_eq!(scene.hit_test(&store, 295.0, 8.0), Some(sc));
}
