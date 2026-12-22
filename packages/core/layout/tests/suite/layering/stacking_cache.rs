//! Soundness and rebuild-count tests for Win 1a (`StackingCacheKey` decoupled from
//! `store.commit_epoch()`): paint-only mutations cause 0 `StackingPlan` rebuilds while every
//! stacking-relevant mutation rebuilds and produces the exact hit-test target.

use nativeview_abi::{EventSet, InteractionEvent};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba, RowPatch};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::shape::{BoxShape, BoxShapeRes};
use nativeview_tables::tables::{
    Accessibility, AriaRole, AriaTriState, CursorKind, Display, Interaction, Layout, Overflow,
    Overlay, OverlayFlags, OverlayLayer, PointerEvents, Position, Responsive, TextContent,
    Transform as TransformTable, Typography, Visibility, Visual, core_realization_order,
};

const VP: Viewport = Viewport {
    width: 400.0,
    height: 300.0,
    scale_factor: 1.0,
};

#[derive(NvTable)]
#[nv_table(name = "test.win1a_sc_marker", storage = "sparse", flags = "stacking_context")]
struct TestScMarker {
    #[effect(composite)]
    pub active: bool,
}

fn new_store_and_scene() -> (NodeStore, ChangeSet, LaidOutScene<TaffyStoreLayout>) {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let changes = ChangeSet::default();
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(VP);
    (store, changes, scene)
}

#[test]
fn paint_only_mutations_do_not_rebuild_stacking_plan() {
    let (mut store, mut changes, mut scene) = new_store_and_scene();
    let (card, text_node) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(200.0))
            .height(Length::points(120.0));
        tx.edit::<Visual>(card)
            .background(Rgba::rgb(10, 20, 30))
            .border_color(Rgba::rgb(40, 50, 60))
            .border_radius(4.0)
            .outline_color(Rgba::rgb(70, 80, 90))
            .outline_width(2.0);
        tx.edit::<Typography>(card)
            .color(Rgba::rgb(255, 255, 255))
            .font_size(14.0);
        tx.edit::<Accessibility>(card)
            .role(Some(AriaRole::Button))
            .label("Initial");
        tx.edit::<Interaction>(card)
            .listeners(EventSet::one(InteractionEvent::Press))
            .cursor(CursorKind::Pointer);

        let text_node = tx.create();
        tx.edit::<Layout>(text_node)
            .width(Length::points(100.0))
            .height(Length::points(30.0));
        tx.edit::<TextContent>(text_node).text("hello");
        tx.set_children(card, &[text_node]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        (card, text_node)
    };
    scene.commit_frame(&store, &changes);

    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(card));
    let builds_after_warm = scene.stacking_plan_build_count();
    assert_eq!(builds_after_warm, 1);

    // Paint-only, typography, text-content, ARIA label/role, and cursor mutations must never
    // invalidate StackingPlan.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(card)
            .background(Rgba::rgb(200, 100, 50))
            .border_color(Rgba::rgb(10, 200, 30))
            .border_radius(12.0)
            .outline_color(Rgba::rgb(250, 10, 10))
            .outline_width(4.0);
        tx.edit::<Typography>(card)
            .color(Rgba::rgb(0, 0, 0))
            .font_size(18.0);
        tx.edit::<TextContent>(text_node).text("updated text payload");
        tx.edit::<Accessibility>(card)
            .role(Some(AriaRole::Link))
            .label("Updated label");
        tx.edit::<Interaction>(card).cursor(CursorKind::Text);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);

    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(card));
    assert_eq!(
        scene.stacking_plan_build_count(),
        builds_after_warm,
        "paint-only / text / typography / ARIA mutations must cause 0 StackingPlan rebuilds"
    );
}

#[test]
fn state_rules_semantic_aria_rebuilds_while_label_edit_does_not() {
    let (mut store, mut changes, mut scene) = new_store_and_scene();
    let (back, front) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height));
        let back = tx.create();
        tx.edit::<Layout>(back)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(120.0))
            .height(Length::points(120.0));
        tx.edit::<Visual>(back).z_index(Some(1));
        let mut checked_patch = RowPatch::new();
        checked_patch.set(Visual::Z_INDEX, Some(20));
        tx.edit::<Interaction>(back)
            .listeners(EventSet::one(InteractionEvent::Press));
        tx.edit::<Responsive>(back)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::CHECKED),
                checked_patch,
            )])));
        tx.edit::<Accessibility>(back)
            .label("back-a")
            .checked(Some(AriaTriState::False));

        let front = tx.create();
        tx.edit::<Layout>(front)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(120.0))
            .height(Length::points(120.0));
        tx.edit::<Visual>(front).z_index(Some(5));
        tx.edit::<Interaction>(front).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(NodeId::ROOT, &[back, front]);
        tx.commit_into(&mut changes);
        (back, front)
    };
    scene.commit_frame(&store, &changes);

    assert_eq!(scene.hit_test(&store, 40.0, 40.0), Some(front));
    let b0 = scene.stacking_plan_build_count();

    // Even with StateRules present, editing Accessibility::label must NOT rebuild StackingPlan.
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(back).label("back-b");
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 40.0, 40.0), Some(front));
    assert_eq!(
        scene.stacking_plan_build_count(),
        b0,
        "Accessibility::label must not rebuild StackingPlan even when StateRules exists"
    );

    // Flipping Accessibility::checked activates :checked StateRule (z_index = 20) — even without
    // calling scene.commit_frame().
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(back).checked(Some(AriaTriState::True));
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 40.0, 40.0), Some(back));
    assert!(
        scene.stacking_plan_build_count() > b0,
        "Accessibility::checked with StateRules must rebuild StackingPlan"
    );
}

#[test]
fn stacking_relevant_mutations_rebuild_and_hit_exact_target() {
    let (mut store, mut changes, mut scene) = new_store_and_scene();
    let (a, b, clip_box, overflow_child, opacity_wrap, high_z_child, overlay) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height));

        let a = tx.create();
        tx.edit::<Layout>(a)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(a).z_index(Some(1));
        tx.edit::<Interaction>(a).listeners(EventSet::one(InteractionEvent::Press));

        let b = tx.create();
        tx.edit::<Layout>(b)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(b).z_index(Some(2));
        tx.edit::<Interaction>(b).listeners(EventSet::one(InteractionEvent::Press));

        let clip_box = tx.create();
        tx.edit::<Layout>(clip_box)
            .position(Position::Absolute)
            .inset_left(Length::points(150.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(clip_box).overflow_y(Overflow::Visible);

        let overflow_child = tx.create();
        tx.edit::<Layout>(overflow_child)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Interaction>(overflow_child)
            .listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(clip_box, &[overflow_child]);

        let opacity_wrap = tx.create();
        tx.edit::<Layout>(opacity_wrap)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(150.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        let high_z_child = tx.create();
        tx.edit::<Layout>(high_z_child)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(high_z_child).z_index(Some(50));
        tx.edit::<Interaction>(high_z_child)
            .listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(opacity_wrap, &[high_z_child]);

        let cover = tx.create();
        tx.edit::<Layout>(cover)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(150.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(cover).z_index(Some(5));
        tx.edit::<Interaction>(cover)
            .listeners(EventSet::one(InteractionEvent::Press));

        let overlay = tx.create();
        tx.edit::<Layout>(overlay)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height));
        tx.edit::<Overlay>(overlay)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::NONE);
        tx.edit::<Interaction>(overlay)
            .listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(NodeId::ROOT, &[a, b, clip_box, opacity_wrap, cover, overlay]);
        tx.commit_into(&mut changes);
        (a, b, clip_box, overflow_child, opacity_wrap, high_z_child, overlay)
    };
    scene.commit_frame(&store, &changes);

    // 1. z_index mutation (direct NodeStore commit without scene.commit_frame).
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(b));
    let mut prev = scene.stacking_plan_build_count();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(a).z_index(Some(10));
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(a));
    assert!(scene.stacking_plan_build_count() > prev, "z_index must rebuild");
    prev = scene.stacking_plan_build_count();

    // 2. pointer_events mutation.
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(a)
            .pointer_events(Some(PointerEvents::None));
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(b));
    assert!(scene.stacking_plan_build_count() > prev, "pointer_events must rebuild");
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(a).pointer_events(Some(PointerEvents::Auto));
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(a));
    prev = scene.stacking_plan_build_count();

    // 3. display mutation.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(a).display(Display::None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(b));
    assert!(scene.stacking_plan_build_count() > prev, "display must rebuild");
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(a).display(Display::Block);
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(a));
    prev = scene.stacking_plan_build_count();

    // 4. overflow mutation.
    assert_eq!(scene.hit_test(&store, 200.0, 75.0), Some(overflow_child));
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(clip_box).overflow_y(Overflow::Hidden);
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 200.0, 75.0), None);
    assert!(scene.stacking_plan_build_count() > prev, "overflow must rebuild");
    prev = scene.stacking_plan_build_count();

    // 5. opacity 1.0 <-> 0.5 establishes / removes stacking context on opacity_wrap.
    assert_eq!(scene.hit_test(&store, 50.0, 200.0), Some(high_z_child));
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(opacity_wrap).opacity(0.5);
        tx.commit_into(&mut changes);
    }
    assert_ne!(scene.hit_test(&store, 50.0, 200.0), Some(high_z_child));
    assert!(scene.stacking_plan_build_count() > prev, "opacity 1.0 -> <1.0 must rebuild");
    prev = scene.stacking_plan_build_count();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(opacity_wrap).opacity(1.0);
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 200.0), Some(high_z_child));
    assert!(scene.stacking_plan_build_count() > prev, "opacity <1.0 -> 1.0 must rebuild");
    prev = scene.stacking_plan_build_count();

    // 6. Custom table_flags::STACKING_CONTEXT attach/detach.
    {
        let mut tx = store.tx();
        tx.edit::<TestScMarker>(opacity_wrap).active(true);
        tx.commit_into(&mut changes);
    }
    assert_ne!(scene.hit_test(&store, 50.0, 200.0), Some(high_z_child));
    assert!(scene.stacking_plan_build_count() > prev, "STACKING_CONTEXT attach must rebuild");
    prev = scene.stacking_plan_build_count();
    {
        let mut tx = store.tx();
        tx.detach::<TestScMarker>(opacity_wrap);
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 200.0), Some(high_z_child));
    assert!(scene.stacking_plan_build_count() > prev, "STACKING_CONTEXT detach must rebuild");
    prev = scene.stacking_plan_build_count();

    // 7. Transform attach/mutate and detach.
    {
        let mut tx = store.tx();
        tx.edit::<TransformTable>(a).translate_x(280.0);
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(b));
    assert_eq!(scene.hit_test(&store, 330.0, 50.0), Some(a));
    assert!(scene.stacking_plan_build_count() > prev, "transform must rebuild");
    prev = scene.stacking_plan_build_count();
    {
        let mut tx = store.tx();
        tx.detach::<TransformTable>(a);
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(a));
    assert!(scene.stacking_plan_build_count() > prev, "transform detach must rebuild");
    prev = scene.stacking_plan_build_count();

    // 8. clip_path set and clear.
    {
        let shape = BoxShapeRes(BoxShape::inset_rect(0.0, 0.0, 20.0, 20.0, 0.0, 100.0, 100.0));
        let mut tx = store.tx();
        tx.edit::<Visual>(a).clip_path(Some(&shape));
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(b));
    assert_eq!(scene.hit_test(&store, 10.0, 10.0), Some(a));
    assert!(scene.stacking_plan_build_count() > prev, "clip_path must rebuild");
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(a).clip_path(None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(a));

    // 9. Child order swap (equal z=None -> later child paints on top).
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(a).z_index(None);
        tx.edit::<Visual>(b).z_index(None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(b));
    prev = scene.stacking_plan_build_count();
    {
        let mut kids: Vec<NodeId> = store.children(NodeId::ROOT).to_vec();
        kids.swap(0, 1);
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &kids);
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(a));
    assert!(scene.stacking_plan_build_count() > prev, "child order swap must rebuild");
    prev = scene.stacking_plan_build_count();

    // 10. position: Absolute -> Static drops `a` below positioned `b`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(a).position(Position::Static);
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(b));
    assert!(scene.stacking_plan_build_count() > prev, "position must rebuild");
    prev = scene.stacking_plan_build_count();

    // 11. visibility: Hidden hides `b`.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(b).visibility(Visibility::Hidden);
        tx.commit_into(&mut changes);
    }
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(a));
    assert!(scene.stacking_plan_build_count() > prev, "visibility must rebuild");
    prev = scene.stacking_plan_build_count();

    // 12. Overlay opened captures hit.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(overlay)
            .options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(overlay));
    assert!(scene.stacking_plan_build_count() > prev, "Overlay open must rebuild");
}

#[test]
fn same_frame_detach_and_reattach_visual_rebuilds_stacking_plan() {
    let (mut store, mut changes, mut scene) = new_store_and_scene();
    let (a, b) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height));

        let a = tx.create();
        tx.edit::<Layout>(a)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(a).z_index(Some(10));
        tx.edit::<Interaction>(a).listeners(EventSet::one(InteractionEvent::Press));

        let b = tx.create();
        tx.edit::<Layout>(b)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Interaction>(b).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut changes);
        (a, b)
    };
    scene.commit_frame(&store, &changes);

    // Frame 1: `a` (z_index = 10) sits above `b` (z_index = None).
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(a));
    let builds_before = scene.stacking_plan_build_count();

    // Frame 2: same-frame detach + re-attach touching only a paint-only word resets `z_index`
    // back to default (`None`) without writing `z_index`'s word; `detach_epoch` MUST still bump.
    {
        let mut tx = store.tx();
        tx.detach::<Visual>(a);
        tx.edit::<Visual>(a).background(Rgba::rgb(255, 0, 0));
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Visual>(a).z_index(), None);
    assert_eq!(
        scene.hit_test(&store, 50.0, 50.0),
        Some(b),
        "same-frame detach + re-attach must drop a's z_index(10) so later sibling b wins"
    );
    assert!(
        scene.stacking_plan_build_count() > builds_before,
        "same-frame detach + re-attach must rebuild StackingPlan"
    );
}

#[test]
fn mixing_hit_test_and_empty_override_epoch_never_scans_or_rebuilds() {
    use std::cell::Cell;
    use nativeview_layout::{EpochTransformOverrides, HitOverrideSourceId};

    let (mut store, mut changes, mut scene) = new_store_and_scene();
    let card = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.edit::<Interaction>(card).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        card
    };
    scene.commit_frame(&store, &changes);

    // Warm via plain `hit_test`.
    assert_eq!(scene.hit_test(&store, 40.0, 40.0), Some(card));
    let builds_warm = scene.stacking_plan_build_count();
    assert_eq!(builds_warm, 1);

    // Mixing with `Epoch(HitOverrideSourceId::EMPTY, 0)` (equivalent to `NoFrameHooks`) must
    // take the O(1) fast path without running `has_override_mismatch` or rebuilding.
    let mismatch_probes = Cell::new(0usize);
    let empty_ov = EpochTransformOverrides::new(HitOverrideSourceId::EMPTY, 0, |_, base| {
        mismatch_probes.set(mismatch_probes.get() + 1);
        base
    });
    assert_eq!(
        scene.hit_test_where_with_overrides(&store, 40.0, 40.0, empty_ov, |id| id == card),
        Some(card)
    );
    assert_eq!(
        mismatch_probes.get(),
        0,
        "EMPTY/0 override epoch must match StackingOverrideState::None without running has_override_mismatch"
    );
    assert_eq!(scene.stacking_plan_build_count(), builds_warm);

    // Calling plain `hit_test` right after must also stay at 0 rebuilds.
    assert_eq!(scene.hit_test(&store, 40.0, 40.0), Some(card));
    assert_eq!(scene.stacking_plan_build_count(), builds_warm);
}
