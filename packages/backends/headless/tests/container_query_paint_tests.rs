//! Native `@media` / `@container` paint overrides through `HeadlessBackend`: the scene's single
//! effective-patch cascade (`base -> @media -> @container -> state`) feeds `effective_visual`,
//! `effective_transform`, and the visitor Skia paints from.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::{ContainerQuery, ContainerRule, ContainerRules};
use nativeview_tables::interaction::{InteractionState, StateStyleRule};
use nativeview_tables::media::{MediaEnv, MediaQuery, ResponsiveRule};
use nativeview_tables::tables::{
    ContainerType, Interaction, Layout, Responsive, ResponsiveRules, StateRules,
    core_realization_order,
};

const BASE: ColorRgba = ColorRgba::rgb(10, 10, 10);
const DARK: ColorRgba = ColorRgba::rgb(20, 20, 20);
const WIDE: ColorRgba = ColorRgba::rgb(200, 0, 0);
const HOVER: ColorRgba = ColorRgba::rgb(0, 0, 200);

fn vp(width: f32) -> Viewport {
    Viewport { width, height: 600.0, scale_factor: 1.0 }
}

#[test]
fn container_and_media_overrides_cascade_into_effective_paint() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let card = tx.create();
    let tile = tx.create();
    tx.set_children(NodeId::ROOT, &[card]);
    tx.set_children(card, &[tile]);
    tx.edit::<Layout>(card)
        .container_type(ContainerType::InlineSize)
        .width(Length::percent(50.0));
    tx.edit::<Layout>(tile).height(Length::points(20.0));
    tx.edit::<nativeview_tables::tables::Visual>(tile).background(nativeview_store::Rgba::rgb(10, 10, 10));
    tx.edit::<Responsive>(tile)
        .rules(Some(&ResponsiveRules::new(vec![ResponsiveRule::new(
            MediaQuery::dark(),
            RowPatch::new().bg(DARK),
        )])))
        .container_rules(Some(&ContainerRules::new(vec![ContainerRule::new(
            ContainerQuery::min_width(480),
            RowPatch::new().bg(WIDE).translate(4.0, 0.0),
        )])));
    tx.edit::<Interaction>(tile).state_rules(Some(&StateRules(
        vec![StateStyleRule::new(InteractionState::HOVER, RowPatch::new().bg(HOVER))].into(),
    )));
    tx.commit_into(&mut changes);

    let mut backend = HeadlessBackend::new();
    backend.set_viewport(SurfaceId::ROOT, vp(800.0)); // card 400px: narrow
    backend.commit(&store, &changes).expect("commit");
    assert_eq!(backend.effective_visual(&store, tile).background, BASE);
    assert!(backend.effective_transform(&store, tile).is_none());

    let changes = ChangeSet::default();
    backend.set_viewport(SurfaceId::ROOT, vp(1000.0)); // card 500px: wide
    backend.commit(&store, &changes).expect("commit");
    assert_eq!(backend.effective_visual(&store, tile).background, WIDE);
    assert_eq!(backend.effective_transform(&store, tile).map(|t| t.translate_x), Some(4.0));

    // `@container` (layer nv-cq) beats `@media` (nv-m) even when both match.
    assert!(backend.set_media_env(MediaEnv { dark_mode: true, ..MediaEnv::default() }));
    backend.commit(&store, &changes).expect("commit");
    assert_eq!(backend.effective_visual(&store, tile).background, WIDE);
    backend.set_viewport(SurfaceId::ROOT, vp(800.0));
    backend.commit(&store, &changes).expect("commit");
    assert_eq!(backend.effective_visual(&store, tile).background, DARK);

    // Inactive state rules add nothing; responsive patches are visited first.
    let mut merged = Vec::new();
    backend.visit_effective_patches(&store, tile, |p| merged.push(p.get_prop(nativeview_tables::tables::Visual::BACKGROUND)));
    assert_eq!(merged, vec![Some(nativeview_store::Rgba::rgb(20, 20, 20))]);
}

/// Stacking and hit-testing read the same cascade as paint: an `@container` `z-index` reorders
/// overlapping boxes and an `@container` `visibility: hidden` stops a box from being hit.
#[test]
fn container_rules_drive_stacking_order_and_hit_visibility() {
    use nativeview_abi::{EventSet, InteractionEvent};
    use nativeview_tables::tables::{Position, Visibility};

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let card = tx.create();
    tx.set_children(NodeId::ROOT, &[card]);
    tx.edit::<Layout>(card)
        .container_type(ContainerType::InlineSize)
        .width(Length::percent(50.0))
        .height(Length::points(100.0))
        .position(Position::Relative);
    let boxes: Vec<NodeId> = (0..2)
        .map(|_| {
            let b = tx.create();
            tx.edit::<Layout>(b)
                .position(Position::Absolute)
                .inset_top(Length::points(0.0))
                .inset_left(Length::points(0.0))
                .width(Length::points(50.0))
                .height(Length::points(50.0));
            tx.edit::<Interaction>(b).listeners(EventSet::one(InteractionEvent::Press));
            b
        })
        .collect();
    let (under, over) = (boxes[0], boxes[1]);
    tx.edit::<Responsive>(under).container_rules(Some(&ContainerRules::new(vec![
        ContainerRule::new(ContainerQuery::min_width(480), RowPatch::new().z_index(5)),
    ])));
    tx.edit::<Responsive>(over).container_rules(Some(&ContainerRules::new(vec![
        ContainerRule::new(
            ContainerQuery::max_width(399),
            {
                let mut p = RowPatch::new();
                p.set(nativeview_tables::tables::Visual::VISIBILITY, Visibility::Hidden);
                p
            },
        ),
    ])));
    tx.set_children(card, &boxes);
    tx.commit_into(&mut changes);

    let mut backend = HeadlessBackend::new();
    let hit = |backend: &mut HeadlessBackend, width: f32| {
        backend.set_viewport(SurfaceId::ROOT, vp(width));
        backend.commit(&store, &ChangeSet::default()).expect("commit");
        backend.hit_test(&store, 10.0, 10.0)
    };
    backend.set_viewport(SurfaceId::ROOT, vp(900.0));
    backend.commit(&store, &changes).expect("commit");
    // 450px card: no rule matches, DOM order puts `over` on top.
    assert_eq!(backend.hit_test(&store, 10.0, 10.0), Some(over));
    // 500px card: `under` gets `z-index: 5` and wins.
    assert_eq!(hit(&mut backend, 1000.0), Some(under));
    // 350px card: `over` is `visibility: hidden` and no longer hit-testable.
    assert_eq!(hit(&mut backend, 700.0), Some(under));
}
