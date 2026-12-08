//! Crate-internal guards of the one style cascade: `stacking_style` agrees with `effective_box`,
//! hit-test plans key on the responsive epoch, and scroll anchoring reads cascaded position.

use nativeview_abi::InteractionEvent;
use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::container::{ContainerQuery, ContainerRule, ContainerRules};
use nativeview_tables::interaction::{InteractionState, StateStyleRule};
use nativeview_tables::media::{MediaQuery, ResponsiveRule};
use nativeview_tables::tables::{
    ContainerType, Direction, Display, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer,
    Position, Responsive, ResponsiveRules, Scroll, StateRules, Visual, core_realization_order,
};

use super::LaidOutScene;
use crate::TaffyStoreLayout;

fn vp(width: f32) -> Viewport {
    Viewport {
        width,
        height: 600.0,
        scale_factor: 1.0,
    }
}

fn set<V: nativeview_store::ScalarField>(
    prop: nativeview_store::Prop<Layout, V>,
    value: V,
) -> RowPatch {
    let mut p = RowPatch::new();
    p.set(prop, value);
    p
}

fn media(tx: &mut Transaction<'_>, id: NodeId, query: MediaQuery, patch: RowPatch) {
    tx.edit::<Responsive>(id)
        .rules(Some(&ResponsiveRules::new(vec![ResponsiveRule { query, patch }])));
}

/// A `w x h` box that never shrinks (scroll content keeps its size).
fn sized(tx: &mut Transaction<'_>, w: f32, h: f32) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id)
        .width(Length::points(w))
        .height(Length::points(h))
        .flex_shrink(0.0);
    id
}

fn scene_with<R>(
    width: f32,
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
    scene.set_viewport(vp(width));
    scene.commit_frame(&store, &changes);
    (store, scene, r)
}

fn relayout(store: &NodeStore, scene: &mut LaidOutScene<TaffyStoreLayout>, width: f32) {
    scene.set_viewport(vp(width));
    scene.commit_frame(store, &ChangeSet::default());
}

#[test]
fn stacking_style_box_equals_effective_box_for_every_cascade_input() {
    let (store, mut scene, ids) = scene_with(800.0, |tx| {
        let show_on = sized(tx, 10.0, 10.0);
        let (w, e) = Responsive::pack_media_query(MediaQuery::min_width(2000));
        tx.edit::<Responsive>(show_on).show_on_widths(w).show_on_env(e);
        let closed = sized(tx, 10.0, 10.0);
        tx.edit::<Overlay>(closed)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::empty());
        let contents = sized(tx, 10.0, 10.0);
        tx.edit::<Layout>(contents).display(Display::Contents);
        let media_abs = sized(tx, 10.0, 10.0);
        media(tx, media_abs, MediaQuery::min_width(500), set(Layout::POSITION, Position::Absolute));
        let hover = sized(tx, 10.0, 10.0);
        tx.edit::<Interaction>(hover).listen(InteractionEvent::Press);
        tx.set_resource(
            hover,
            Interaction::STATE_RULES,
            Some(&StateRules::new(vec![StateStyleRule::new(
                InteractionState::HOVER,
                set(Layout::DISPLAY, Display::None),
            )])),
        );
        let c = sized(tx, 300.0, 100.0);
        tx.edit::<Layout>(c).container_type(ContainerType::InlineSize);
        let queried = sized(tx, 10.0, 10.0);
        tx.edit::<Responsive>(queried).container_rules(Some(&ContainerRules::new(vec![
            ContainerRule::new(ContainerQuery::max_width(479), set(Layout::POSITION, Position::Relative)),
            ContainerRule::new(ContainerQuery::max_width(479), set(Layout::DISPLAY, Display::Grid)),
        ])));
        tx.set_children(c, &[queried]);
        tx.set_children(NodeId::ROOT, &[show_on, closed, contents, media_abs, hover, c]);
        vec![show_on, closed, contents, media_abs, hover, c, queried]
    });
    let check = |scene: &LaidOutScene<TaffyStoreLayout>| {
        let cascade = scene.style_cascade();
        for &id in &ids {
            let eb = cascade.effective_box(&store, id);
            let st = cascade.stacking_style(&store, id);
            assert_eq!((st.display, st.position), (eb.display, eb.position), "{id:?}");
        }
    };
    check(&scene);
    scene.hover_for_test(&store, Some(ids[4]), false);
    check(&scene);
    let cascade = scene.style_cascade();
    assert_eq!(cascade.stacking_style(&store, ids[0]).display, Display::None, "show_on");
    assert_eq!(cascade.stacking_style(&store, ids[1]).display, Display::None, "closed");
    assert_eq!(cascade.stacking_style(&store, ids[2]).display, Display::Contents);
    assert_eq!(cascade.stacking_style(&store, ids[3]).position, Position::Absolute);
    assert_eq!(cascade.stacking_style(&store, ids[4]).display, Display::None, ":hover");
    let q = cascade.stacking_style(&store, ids[6]);
    assert_eq!((q.display, q.position), (Display::Grid, Position::Relative), "@container");
}

#[test]
fn hit_test_plan_key_changes_only_with_responsive_resolution() {
    let (store, mut scene, _) = scene_with(800.0, |tx| {
        let a = sized(tx, 50.0, 50.0);
        media(tx, a, MediaQuery::min_width(500), set(Layout::POSITION, Position::Relative));
        tx.set_children(NodeId::ROOT, &[a]);
    });
    let key = scene.stacking_cache_key(&store);
    relayout(&store, &mut scene, 700.0);
    assert_eq!(scene.stacking_cache_key(&store), key, "no breakpoint crossed: plan kept");
    relayout(&store, &mut scene, 400.0);
    assert_ne!(scene.stacking_cache_key(&store), key, "breakpoint crossed: plan rebuilt");

    // Only a committed container env changes (no `@media` rules at all).
    let (store, mut scene, _) = scene_with(1000.0, |tx| {
        let c = tx.create();
        tx.edit::<Layout>(c)
            .width(Length::percent(50.0))
            .container_type(ContainerType::InlineSize);
        let queried = sized(tx, 10.0, 10.0);
        tx.edit::<Responsive>(queried).container_rules(Some(&ContainerRules::new(vec![
            ContainerRule::new(ContainerQuery::min_width(400), set(Layout::POSITION, Position::Relative)),
        ])));
        tx.set_children(c, &[queried]);
        tx.set_children(NodeId::ROOT, &[c]);
    });
    let key = scene.stacking_cache_key(&store);
    relayout(&store, &mut scene, 600.0);
    assert_ne!(scene.stacking_cache_key(&store), key, "container env changed: plan rebuilt");
}

#[test]
fn scroll_anchor_skips_a_box_a_media_rule_takes_out_of_flow() {
    let (store, mut scene, (scroller, positioned, in_flow)) = scene_with(800.0, |tx| {
        let scroller = sized(tx, 100.0, 100.0);
        tx.edit::<Layout>(scroller).flex_direction(nativeview_tables::tables::FlexDirection::Column);
        tx.edit::<Scroll>(scroller);
        let spacer = sized(tx, 100.0, 60.0);
        let positioned = sized(tx, 100.0, 40.0);
        // Out of flow it sits at `top: 80` (inside the scrolled viewport); in flow `top` is inert.
        tx.edit::<Layout>(positioned).inset_top(Length::points(80.0));
        media(tx, positioned, MediaQuery::min_width(500), set(Layout::POSITION, Position::Absolute));
        let in_flow = sized(tx, 100.0, 40.0);
        let tail = sized(tx, 100.0, 400.0);
        tx.set_children(scroller, &[spacer, positioned, in_flow, tail]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        (scroller, positioned, in_flow)
    });
    // Viewport 70..170: the spacer (0..60) is above it; `positioned` sits at its static
    // position over `in_flow` (60..100) but is out of flow, so `in_flow` anchors.
    scene.set_scroll_offset_raw(scroller, 0.0, 70.0);
    scene.capture_scroll_anchors(&store);
    let anchors: Vec<NodeId> = scene.scroll.captured_anchors.iter().map(|c| c.anchor).collect();
    assert!(!anchors.contains(&positioned), "out-of-flow box anchored: {anchors:?}");
    assert_eq!(anchors, vec![in_flow]);
}

#[test]
fn paragraph_content_insets_honors_rtl_logical_and_physical_extra_padding() {
    let (store, mut scene, (direct_rtl, inherited_rtl, with_phys, ltr_ctrl, hover_logical)) =
        scene_with(400.0, |tx| {
            // 1. Direct RTL node with logical inline-start=20, inline-end=4, border=2.
            let direct_rtl = sized(tx, 160.0, 40.0);
            tx.edit::<Layout>(direct_rtl)
                .direction(Direction::Rtl)
                .padding_inline_logical(true)
                .padding_left(Length::points(20.0))
                .padding_right(Length::points(4.0))
                .padding_top(Length::points(6.0))
                .padding_bottom(Length::points(8.0));
            tx.edit::<Visual>(direct_rtl).border_width(2.0);

            // 2. Inherited RTL from ancestor + logical inline padding.
            let rtl_ancestor = sized(tx, 200.0, 120.0);
            tx.edit::<Layout>(rtl_ancestor).direction(Direction::Rtl);
            let inherited_rtl = sized(tx, 160.0, 40.0);
            tx.edit::<Layout>(inherited_rtl)
                .padding_inline_logical(true)
                .padding_left(Length::points(20.0))
                .padding_right(Length::points(4.0));
            tx.edit::<Visual>(inherited_rtl).border_width(2.0);

            // 3. Inherited RTL + asymmetric logical padding + asymmetric physical extra insets.
            let with_phys = sized(tx, 160.0, 40.0);
            tx.edit::<Layout>(with_phys)
                .padding_inline_logical(true)
                .padding_left(Length::points(20.0))
                .padding_right(Length::points(4.0))
                .padding_phys_left(11.0)
                .padding_phys_right(7.0);
            tx.edit::<Visual>(with_phys).border_width(2.0);

            // 4. LTR control: logical inline-start stays on physical left.
            let ltr_ctrl = sized(tx, 160.0, 40.0);
            tx.edit::<Layout>(ltr_ctrl)
                .direction(Direction::Ltr)
                .padding_inline_logical(true)
                .padding_left(Length::points(20.0))
                .padding_right(Length::points(4.0));
            tx.edit::<Visual>(ltr_ctrl).border_width(2.0);

            // 5. State rule toggling `PADDING_INLINE_LOGICAL` + `PADDING_PHYS_LEFT` on hover in RTL.
            let hover_logical = sized(tx, 160.0, 40.0);
            tx.edit::<Layout>(hover_logical)
                .direction(Direction::Rtl)
                .padding_left(Length::points(20.0))
                .padding_right(Length::points(4.0));
            tx.edit::<Visual>(hover_logical).border_width(1.0);
            tx.edit::<Interaction>(hover_logical).listen(InteractionEvent::Press);
            let mut patch = RowPatch::new();
            patch
                .set(Layout::PADDING_INLINE_LOGICAL, true)
                .set(Layout::PADDING_PHYS_LEFT, 5.0);
            tx.set_resource(
                hover_logical,
                Interaction::STATE_RULES,
                Some(&StateRules::new(vec![StateStyleRule::new(
                    InteractionState::HOVER,
                    patch,
                )])),
            );

            tx.set_children(rtl_ancestor, &[inherited_rtl, with_phys]);
            tx.set_children(
                NodeId::ROOT,
                &[direct_rtl, rtl_ancestor, ltr_ctrl, hover_logical],
            );
            (direct_rtl, inherited_rtl, with_phys, ltr_ctrl, hover_logical)
        });

    // Enable Taffy box_edges capture and re-layout so we verify exact Taffy parity.
    scene.layout_engine_mut().set_capture_box_edges(true);
    relayout(&store, &mut scene, 400.0);

    let assert_matches_taffy = |scene: &LaidOutScene<TaffyStoreLayout>, id: NodeId, expected: (f32, f32, f32, f32)| {
        let insets = scene.paragraph_content_insets(&store, id, 160.0);
        assert_eq!(insets, expected, "paragraph_content_insets mismatch for {id:?}");
        let edges = scene.layout_engine().box_edges_of(id).expect("taffy box_edges");
        assert_eq!(
            (
                edges.padding[3] + edges.border[3],
                edges.padding[0] + edges.border[0],
                edges.padding[1] + edges.border[1],
                edges.padding[2] + edges.border[2],
            ),
            expected,
            "Taffy box_edges mismatch for {id:?}",
        );
    };

    assert_matches_taffy(&scene, direct_rtl, (6.0, 8.0, 22.0, 10.0));
    assert_matches_taffy(&scene, inherited_rtl, (6.0, 2.0, 22.0, 2.0));
    assert_matches_taffy(&scene, with_phys, (17.0, 2.0, 29.0, 2.0));
    assert_matches_taffy(&scene, ltr_ctrl, (22.0, 2.0, 6.0, 2.0));

    // Before hover: physical padding (not logical) -> left=20+1, right=4+1.
    assert_eq!(
        scene.paragraph_content_insets(&store, hover_logical, 160.0),
        (21.0, 1.0, 5.0, 1.0)
    );
    // On hover: logical swapped in RTL -> left=4+5(phys)+1=10, right=20+1=21.
    scene.hover_for_test(&store, Some(hover_logical), false);
    assert_eq!(
        scene.paragraph_content_insets(&store, hover_logical, 160.0),
        (10.0, 1.0, 21.0, 1.0)
    );
}
