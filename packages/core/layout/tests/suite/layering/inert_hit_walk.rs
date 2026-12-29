//! Regression tests verifying `Interaction::inert` and `Accessibility::until_found` subtrees are
//! pruned DURING the hit-test paint walk so an overlapping inert/until-found foreground sibling
//! never blocks a clickable sibling underneath it.

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, InteractionEvent, NodeId, SurfaceId, TimestampUs,
    NV_POINTER_TYPE_MOUSE,
};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, PointerOutcomeFlags, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{
    Accessibility, Interaction, Layout, Position, core_realization_order,
};

use InteractionEvent::{PointerDown, PointerMove, PointerUp, Press};

const S: SurfaceId = SurfaceId::new(1, 0);

fn build_overlap_scene(
    make_inert: bool,
    make_until_found: bool,
) -> (NodeStore, LaidOutScene<TaffyStoreLayout>, NodeId, NodeId) {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let listeners = [PointerMove, PointerDown, PointerUp, Press]
        .into_iter()
        .fold(EventSet::default(), EventSet::with);
    let (behind, front) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(400.0));

        // Clickable sibling painted underneath at (0, 0, 200, 100).
        let behind = tx.create();
        tx.edit::<Layout>(behind)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        tx.edit::<Interaction>(behind).listeners(listeners);

        // Foreground sibling covering the exact same rect (0, 0, 200, 100), painted AFTER `behind`.
        let front = tx.create();
        tx.edit::<Layout>(front)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        tx.edit::<Interaction>(front)
            .listeners(listeners)
            .inert(make_inert);
        if make_until_found {
            tx.edit::<Accessibility>(front).until_found(true);
        }

        // Child inside `front` that would otherwise also intercept hits if the subtree weren't skipped.
        let front_child = tx.create();
        tx.edit::<Layout>(front_child)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        tx.edit::<Interaction>(front_child).listeners(listeners);
        tx.set_children(front, &[front_child]);

        tx.set_children(NodeId::ROOT, &[behind, front]);
        tx.commit_into(&mut changes);
        (behind, front)
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 400.0,
        height: 400.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);
    (store, scene, behind, front)
}

fn pointer_click_target(
    store: &NodeStore,
    scene: &mut LaidOutScene<TaffyStoreLayout>,
    x: f32,
    y: f32,
) -> (Option<NodeId>, Vec<(Option<InteractionEvent>, NodeId)>) {
    let mut raw = EventBatchBuf::with_capacity(1, 0);
    let mut out = EventBatchBuf::with_capacity(8, 32);
    raw.push_pointer_raw(nativeview_abi::RawPointerInput {
        surface: S,
        timestamp: TimestampUs(10),
        event: PointerDown,
        x,
        y,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::EMPTY,
    });
    let ev = raw.as_validated().get(0).expect("pointer down event");
    let res_down = scene.resolve_pointer(store, &ev, &mut out).expect("pointer down resolution");
    assert_eq!(res_down.outcome, PointerOutcomeFlags::TARGETED);
    let events: Vec<_> = out
        .as_validated()
        .iter()
        .map(|e| (e.interaction(), e.node()))
        .collect();

    raw.clear();
    out.clear();
    raw.push_pointer_raw(nativeview_abi::RawPointerInput {
        surface: S,
        timestamp: TimestampUs(20),
        event: PointerUp,
        x,
        y,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::EMPTY,
    });
    let ev_up = raw.as_validated().get(0).expect("pointer up event");
    let res_up = scene.resolve_pointer(store, &ev_up, &mut out).expect("pointer up resolution");
    (res_up.clicked, events)
}

#[test]
fn inert_foreground_sibling_is_skipped_during_paint_walk_and_does_not_occlude_behind() {
    let (store, mut scene, behind, front) = build_overlap_scene(true, false);
    let (clicked, down_events) = pointer_click_target(&store, &mut scene, 50.0, 50.0);
    assert_eq!(
        clicked,
        Some(behind),
        "clickable sibling behind an inert foreground sibling must still receive clicks"
    );
    assert!(
        down_events.iter().all(|(_, n)| *n != front),
        "inert foreground sibling must never receive pointer events"
    );
}

#[test]
fn until_found_foreground_sibling_is_skipped_during_paint_walk_and_does_not_occlude_behind() {
    let (store, mut scene, behind, front) = build_overlap_scene(false, true);
    let (clicked, down_events) = pointer_click_target(&store, &mut scene, 50.0, 50.0);
    assert_eq!(
        clicked,
        Some(behind),
        "clickable sibling behind a hidden=until-found foreground sibling must still receive clicks"
    );
    assert!(
        down_events.iter().all(|(_, n)| *n != front),
        "until-found foreground sibling must never receive pointer events"
    );
}
