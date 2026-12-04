//! Crate-internal guards of the one style cascade: `stacking_style` agrees with `effective_box`,
//! hit-test plans key on the responsive epoch, and scroll anchoring reads cascaded position.

use nativeview_abi::InteractionEvent;
use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::container::{ContainerQuery, ContainerRule, ContainerRules};
use nativeview_tables::interaction::{InteractionState, StateStyleRule};
use nativeview_tables::media::{MediaQuery, ResponsiveRule};
use nativeview_tables::tables::{
    ContainerType, Display, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer, Position,
    Responsive, ResponsiveRules, Scroll, StateRules, core_realization_order,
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
    let _ = scene.pointer_move_in_store(&store, Some(ids[4]));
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
