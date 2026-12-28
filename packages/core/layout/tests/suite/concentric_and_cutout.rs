//! Integration tests for Wave 1D `nativeview-layout` features:
//! - Top-down concentric corner radius propagation (nested cards/pills, min floor, transparent
//!   wrappers, `DisplayCornerRadii` root seeding + continuous squircle propagation, paint-only
//!   ancestor radius invalidation skipping Taffy, hoisted OOF / top-layer overlay reset).
//! - `MaskImage::cutout` and `MaskImage::cutout_clipped` hit-test hole exclusion.

use nativeview_abi::{DisplayCornerRadii, InteractionEvent};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::shape::{BoxShape, BoxShapeRes, CornerKind, CornerSpec, DimCoord, RectShape};
use nativeview_tables::tables::{
    CornerCurve, CornerRadiusMode, CornerShapeKind, Direction, Interaction, Layout, MaskImage,
    MaskImageRes, Overflow, Overlay, OverlayFlags, OverlayLayer, PointerEvents, Position,
    Responsive, Visual, core_realization_order, register_core_tables,
};
use nativeview_test_support::count_allocs;

fn vp(w: f32, h: f32) -> Viewport {
    Viewport { width: w, height: h, scale_factor: 1.0 }
}

fn scene_with<R>(
    w: f32,
    h: f32,
    display_corners: DisplayCornerRadii,
    build: impl FnOnce(&mut Transaction<'_>) -> R,
) -> (NodeStore, LaidOutScene<TaffyStoreLayout>, R) {
    register_core_tables();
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
    scene.set_viewport(vp(w, h));
    let _ = scene.set_display_corners(display_corners);
    scene.commit_frame(&store, &changes);
    (store, scene, r)
}

fn radii_px(rect: RectShape) -> [f32; 4] {
    rect.corners.map(|c| c.radius.px)
}

fn kinds(rect: RectShape) -> [CornerKind; 4] {
    rect.corners.map(|c| c.kind)
}

#[test]
fn nested_concentric_cards_pills_and_asymmetric_insets() {
    let (store, scene, (card_inner, pill_inner, header)) = scene_with(400.0, 400.0, DisplayCornerRadii::ZERO, |tx| {
        // 1. Nested concentric card: outer 200x120 r=24 padding=12 -> inner 176x96 -> r=12.
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(200.0))
            .height(Length::points(120.0))
            .padding_top(Length::points(12.0))
            .padding_right(Length::points(12.0))
            .padding_bottom(Length::points(12.0))
            .padding_left(Length::points(12.0));
        tx.edit::<Visual>(card).border_radius(24.0);
        let card_inner = tx.create();
        tx.edit::<Layout>(card_inner)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0));
        tx.edit::<Visual>(card_inner).corner_radius_mode(CornerRadiusMode::Concentric);
        tx.set_children(card, &[card_inner]);

        // 2. Nested concentric pill: outer 120x40 r=9999 (clamped to 20) padding=4 -> inner r=16.
        let pill = tx.create();
        tx.edit::<Layout>(pill)
            .width(Length::points(120.0))
            .height(Length::points(40.0))
            .padding_top(Length::points(4.0))
            .padding_right(Length::points(4.0))
            .padding_bottom(Length::points(4.0))
            .padding_left(Length::points(4.0));
        tx.edit::<Visual>(pill).border_radius(9999.0);
        let pill_inner = tx.create();
        tx.edit::<Layout>(pill_inner)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0));
        tx.edit::<Visual>(pill_inner).corner_radius_mode(CornerRadiusMode::Concentric);
        tx.set_children(pill, &[pill_inner]);

        // 3. Asymmetric top header inside 200x120 r=24 padding=8 (header h=40 -> db=72).
        let asym_card = tx.create();
        tx.edit::<Layout>(asym_card)
            .width(Length::points(200.0))
            .height(Length::points(120.0))
            .padding_top(Length::points(8.0))
            .padding_right(Length::points(8.0))
            .padding_bottom(Length::points(8.0))
            .padding_left(Length::points(8.0));
        tx.edit::<Visual>(asym_card).border_radius(24.0);
        let header = tx.create();
        tx.edit::<Layout>(header)
            .width(Length::percent(100.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(header).corner_radius_mode(CornerRadiusMode::Concentric);
        tx.set_children(asym_card, &[header]);

        tx.set_children(NodeId::ROOT, &[card, pill, asym_card]);
        (card_inner, pill_inner, header)
    });

    let r_card = scene.resolved_concentric(card_inner).expect("card_inner concentric");
    assert_eq!(radii_px(r_card), [12.0, 12.0, 12.0, 12.0]);
    assert_eq!(scene.effective_composed_rect_shape(&store, card_inner), Some(r_card));

    let r_pill = scene.resolved_concentric(pill_inner).expect("pill_inner concentric");
    assert_eq!(radii_px(r_pill), [16.0, 16.0, 16.0, 16.0]);

    let r_hdr = scene.resolved_concentric(header).expect("header concentric");
    assert_eq!(radii_px(r_hdr), [16.0, 16.0, 0.0, 0.0]);
}

#[test]
fn concentric_min_floor_and_transparent_wrapper_passthrough() {
    let (_store, scene, (floored, wrapped_inner)) =
        scene_with(300.0, 300.0, DisplayCornerRadii::ZERO, |tx| {
            // Outer r=24 with top/left/right inset 8, bottom inset 72; min floor 6.0.
            let card = tx.create();
            tx.edit::<Layout>(card)
                .width(Length::points(200.0))
                .height(Length::points(120.0))
                .padding_top(Length::points(8.0))
                .padding_right(Length::points(8.0))
                .padding_bottom(Length::points(8.0))
                .padding_left(Length::points(8.0));
            tx.edit::<Visual>(card).border_radius(24.0);
            let floored = tx.create();
            tx.edit::<Layout>(floored)
                .width(Length::percent(100.0))
                .height(Length::points(40.0));
            tx.edit::<Visual>(floored)
                .border_radius(6.0)
                .corner_radius_mode(CornerRadiusMode::Concentric);
            tx.set_children(card, &[floored]);

            // Transparent wrapper (border_radius = 0) between outer (r=24, p=4) and inner (p=6).
            let outer = tx.create();
            tx.edit::<Layout>(outer)
                .width(Length::points(200.0))
                .height(Length::points(100.0))
                .padding_top(Length::points(4.0))
                .padding_right(Length::points(4.0))
                .padding_bottom(Length::points(4.0))
                .padding_left(Length::points(4.0));
            tx.edit::<Visual>(outer).border_radius(24.0);
            let wrapper = tx.create();
            tx.edit::<Layout>(wrapper)
                .width(Length::percent(100.0))
                .height(Length::percent(100.0))
                .padding_top(Length::points(6.0))
                .padding_right(Length::points(6.0))
                .padding_bottom(Length::points(6.0))
                .padding_left(Length::points(6.0));
            let wrapped_inner = tx.create();
            tx.edit::<Layout>(wrapped_inner)
                .width(Length::percent(100.0))
                .height(Length::percent(100.0));
            tx.edit::<Visual>(wrapped_inner).corner_radius_mode(CornerRadiusMode::Concentric);
            tx.set_children(wrapper, &[wrapped_inner]);
            tx.set_children(outer, &[wrapper]);

            tx.set_children(NodeId::ROOT, &[card, outer]);
            (floored, wrapped_inner)
        });

    assert_eq!(radii_px(scene.resolved_concentric(floored).expect("floored")), [16.0, 16.0, 6.0, 6.0]);
    assert_eq!(
        radii_px(scene.resolved_concentric(wrapped_inner).expect("wrapped_inner")),
        [14.0, 14.0, 14.0, 14.0]
    );
}

#[test]
fn display_corners_root_seeding_squircle_propagation_and_engine_swap() {
    let dc = DisplayCornerRadii::uniform(44.0, true);
    let (store, mut scene, (screen_card, beveled_child)) = scene_with(300.0, 300.0, dc, |tx| {
        tx.edit::<Layout>(NodeId::ROOT)
            .padding_top(Length::points(12.0))
            .padding_right(Length::points(12.0))
            .padding_bottom(Length::points(12.0))
            .padding_left(Length::points(12.0));
        let screen_card = tx.create();
        tx.edit::<Layout>(screen_card)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0))
            .padding_top(Length::points(8.0))
            .padding_right(Length::points(8.0))
            .padding_bottom(Length::points(8.0))
            .padding_left(Length::points(8.0));
        tx.edit::<Visual>(screen_card).corner_radius_mode(CornerRadiusMode::Concentric);

        let beveled_child = tx.create();
        tx.edit::<Layout>(beveled_child)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0));
        tx.edit::<Visual>(beveled_child)
            .corner_radius_mode(CornerRadiusMode::Concentric)
            .corner_shape(CornerShapeKind::Bevel);

        tx.set_children(screen_card, &[beveled_child]);
        tx.set_children(NodeId::ROOT, &[screen_card]);
        (screen_card, beveled_child)
    });

    let sc = scene.resolved_concentric(screen_card).expect("screen_card");
    assert_eq!(radii_px(sc), [32.0, 32.0, 32.0, 32.0]);
    assert_eq!(kinds(sc), [CornerKind::Squircle; 4], "continuous display corners propagate Squircle");

    let bc = scene.resolved_concentric(beveled_child).expect("beveled_child");
    assert_eq!(radii_px(bc), [24.0, 24.0, 24.0, 24.0]);
    assert_eq!(kinds(bc), [CornerKind::Bevel; 4], "explicit child corner_shape overrides inherited Squircle");
    assert_eq!(scene.effective_composed_rect_shape(&store, beveled_child), Some(bc));

    // Preserved across swap_layout_engine and replace_layout_engine.
    scene.replace_layout_engine(TaffyStoreLayout::new());
    assert_eq!(scene.display_corners(), dc);
    let swapped = scene.swap_layout_engine(TaffyStoreLayout::new());
    assert_eq!(swapped.display_corners(), dc);
}

#[test]
fn paint_only_ancestor_radius_edit_skips_taffy_and_records_delta() {
    let (mut store, mut scene, (outer, inner)) =
        scene_with(300.0, 300.0, DisplayCornerRadii::ZERO, |tx| {
            let outer = tx.create();
            tx.edit::<Layout>(outer)
                .width(Length::points(200.0))
                .height(Length::points(120.0))
                .padding_top(Length::points(12.0))
                .padding_right(Length::points(12.0))
                .padding_bottom(Length::points(12.0))
                .padding_left(Length::points(12.0));
            tx.edit::<Visual>(outer).border_radius(24.0);
            let inner = tx.create();
            tx.edit::<Layout>(inner)
                .width(Length::percent(100.0))
                .height(Length::percent(100.0));
            tx.edit::<Visual>(inner).corner_radius_mode(CornerRadiusMode::Concentric);
            tx.set_children(outer, &[inner]);
            tx.set_children(NodeId::ROOT, &[outer]);
            (outer, inner)
        });

    assert_eq!(radii_px(scene.resolved_concentric(inner).expect("initial")), [12.0; 4]);
    let epoch_0 = scene.concentric_epoch();

    // Paint-only edit on ancestor radius: must NOT run Taffy, MUST update resolved_concentric!
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(outer).border_radius(30.0);
        tx.commit_into(&mut changes);
    }
    let out = scene.commit_frame(&store, &changes);
    assert!(!out.layout_ran, "paint-only radius change must not re-run Taffy layout");
    assert_eq!(scene.changed_concentric(), &[inner]);
    assert!(scene.concentric_epoch() > epoch_0);
    assert_eq!(radii_px(scene.resolved_concentric(inner).expect("updated")), [18.0; 4]);

    // Subsequent clean frame clears changed_concentric.
    let out_clean = scene.commit_frame(&store, &ChangeSet::default());
    assert!(!out_clean.layout_ran);
    assert!(scene.changed_concentric().is_empty());

    // Switching inner back to Explicit clears resolved_concentric and reports delta.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(inner).corner_radius_mode(CornerRadiusMode::Explicit);
        tx.commit_into(&mut changes);
    }
    let out_exp = scene.commit_frame(&store, &changes);
    assert!(!out_exp.layout_ran);
    assert_eq!(scene.changed_concentric(), &[inner]);
    assert_eq!(scene.resolved_concentric(inner), None);
}

#[test]
fn hoisted_top_layer_overlay_and_fixed_reset_to_display_corners() {
    let dc = DisplayCornerRadii::uniform(40.0, true);
    let (_store, scene, (overlay, fixed_box)) = scene_with(300.0, 300.0, dc, |tx| {
        let outer = tx.create();
        tx.edit::<Layout>(outer)
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Visual>(outer).border_radius(16.0);

        // Open top-layer overlay nested in DOM under `outer`, inset 8px from viewport.
        let overlay = tx.create();
        tx.edit::<Overlay>(overlay)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        tx.edit::<Layout>(overlay)
            .position(Position::Fixed)
            .inset_top(Length::points(8.0))
            .inset_right(Length::points(8.0))
            .inset_bottom(Length::points(8.0))
            .inset_left(Length::points(8.0));
        tx.edit::<Visual>(overlay).corner_radius_mode(CornerRadiusMode::Concentric);

        // Regular `position: fixed` box nested under `outer`, inset 10px from viewport.
        let fixed_box = tx.create();
        tx.edit::<Layout>(fixed_box)
            .position(Position::Fixed)
            .inset_top(Length::points(10.0))
            .inset_right(Length::points(10.0))
            .inset_bottom(Length::points(10.0))
            .inset_left(Length::points(10.0));
        tx.edit::<Visual>(fixed_box).corner_radius_mode(CornerRadiusMode::Concentric);

        tx.set_children(outer, &[overlay, fixed_box]);
        tx.set_children(NodeId::ROOT, &[outer]);
        (overlay, fixed_box)
    });

    let r_ov = scene.resolved_concentric(overlay).expect("overlay concentric");
    assert_eq!(radii_px(r_ov), [32.0, 32.0, 32.0, 32.0]);
    assert_eq!(kinds(r_ov), [CornerKind::Squircle; 4]);

    let r_fix = scene.resolved_concentric(fixed_box).expect("fixed concentric");
    assert_eq!(radii_px(r_fix), [30.0, 30.0, 30.0, 30.0]);
    assert_eq!(kinds(r_fix), [CornerKind::Squircle; 4]);
}

#[test]
fn mask_image_cutout_and_cutout_clipped_exclude_hits_inside_hole() {
    let (store, scene, (back, front, front_child, clipped_front)) =
        scene_with(200.0, 200.0, DisplayCornerRadii::ZERO, |tx| {
            let back = tx.create();
            tx.edit::<Layout>(back)
                .position(Position::Absolute)
                .inset_top(Length::points(0.0))
                .inset_left(Length::points(0.0))
                .width(Length::points(200.0))
                .height(Length::points(200.0));
            tx.edit::<Interaction>(back).listen(InteractionEvent::Press);

            // Front container covering [0..100, 0..100] with centered circular cutout r=25px.
            let front = tx.create();
            tx.edit::<Layout>(front)
                .position(Position::Absolute)
                .inset_top(Length::points(0.0))
                .inset_left(Length::points(0.0))
                .width(Length::points(100.0))
                .height(Length::points(100.0));
            tx.edit::<Interaction>(front).listen(InteractionEvent::Press);
            let hole = BoxShape::circle(DimCoord::pct(50.0), DimCoord::pct(50.0), DimCoord::px(25.0));
            let hole_mask = MaskImageRes(MaskImage::cutout_one(hole.clone()));
            tx.edit::<Visual>(front).mask_image(Some(&hole_mask));

            // Interactive child inside `front` covering the hole area.
            let front_child = tx.create();
            tx.edit::<Layout>(front_child)
                .width(Length::points(100.0))
                .height(Length::points(100.0));
            tx.edit::<Interaction>(front_child).listen(InteractionEvent::Press);
            tx.set_children(front, &[front_child]);

            // Clipped cutout covering [100..200, 0..100] with centered circular cutout r=25px.
            let clipped_front = tx.create();
            tx.edit::<Layout>(clipped_front)
                .position(Position::Absolute)
                .inset_top(Length::points(0.0))
                .inset_left(Length::points(100.0))
                .width(Length::points(100.0))
                .height(Length::points(100.0));
            tx.edit::<Interaction>(clipped_front).listen(InteractionEvent::Press);
            let clipped_mask = MaskImageRes(MaskImage::cutout_clipped([hole]));
            tx.edit::<Visual>(clipped_front)
                .mask_image(Some(&clipped_mask));

            tx.set_children(NodeId::ROOT, &[back, front, clipped_front]);
            (back, front, front_child, clipped_front)
        });

    // Outside the hole at corner (5, 5): hits `front_child`.
    assert_eq!(scene.hit_test(&store, 5.0, 5.0), Some(front_child));
    // Inside the punched-out hole at center (50, 50): rejects `front` & `front_child`, hits `back`!
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(back));

    // Clipped cutout at [100..200, 0..100]: corner (105, 5) hits `clipped_front`, center (150, 50) hits `back`.
    assert_eq!(scene.hit_test(&store, 105.0, 5.0), Some(clipped_front));
    assert_eq!(scene.hit_test(&store, 150.0, 50.0), Some(back));
    let _ = front;
}

#[test]
fn paint_only_concentric_pass_is_zero_alloc_steady_state() {
    let (mut store, mut scene, (outer, inner)) =
        scene_with(240.0, 160.0, DisplayCornerRadii::ZERO, |tx| {
            let outer = tx.create();
            tx.edit::<Layout>(outer)
                .width(Length::points(200.0)).height(Length::points(120.0))
                .padding_top(Length::points(8.0)).padding_right(Length::points(8.0))
                .padding_bottom(Length::points(8.0)).padding_left(Length::points(8.0));
            tx.edit::<Visual>(outer).border_radius(24.0);
            let inner = tx.create();
            tx.edit::<Layout>(inner).width(Length::percent(100.0)).height(Length::percent(100.0));
            tx.edit::<Visual>(inner).corner_radius_mode(CornerRadiusMode::Concentric);
            tx.set_children(outer, &[inner]);
            tx.set_children(NodeId::ROOT, &[outer]);
            (outer, inner)
        });
    let mut changes = ChangeSet::default();
    for r in [28.0f32, 24.0, 30.0] {
        { let mut tx = store.tx(); tx.edit::<Visual>(outer).border_radius(r); tx.commit_into(&mut changes); }
        let _ = scene.commit_frame(&store, &changes);
        scene.clear_pending_concentric_dirty();
    }
    { let mut tx = store.tx(); tx.edit::<Visual>(outer).border_radius(26.0); tx.commit_into(&mut changes); }
    let (out, allocs) = count_allocs(|| scene.commit_frame(&store, &changes));
    assert!(!out.layout_ran);
    assert_eq!(allocs, 0, "paint-only concentric pass must allocate 0 bytes in steady state");
    assert_eq!(scene.changed_concentric(), &[inner]);
    assert_eq!(radii_px(scene.resolved_concentric(inner).expect("resolved")), [18.0; 4]);
}

#[test]
fn concentric_hit_testing_clips_outside_rounded_corner() {
    let (store, scene, (back, inner, inner_child)) =
        scene_with(200.0, 200.0, DisplayCornerRadii::ZERO, |tx| {
            let back = tx.create();
            tx.edit::<Layout>(back).position(Position::Absolute)
                .inset_top(Length::points(0.0)).inset_left(Length::points(0.0))
                .width(Length::points(200.0)).height(Length::points(200.0));
            tx.edit::<Interaction>(back).listen(InteractionEvent::Press);

            let outer = tx.create();
            tx.edit::<Layout>(outer).position(Position::Absolute)
                .inset_top(Length::points(0.0)).inset_left(Length::points(0.0))
                .width(Length::points(120.0)).height(Length::points(120.0))
                .padding_top(Length::points(10.0)).padding_right(Length::points(10.0))
                .padding_bottom(Length::points(10.0)).padding_left(Length::points(10.0));
            tx.edit::<Visual>(outer).border_radius(50.0);
            tx.edit::<Interaction>(outer).pointer_events(Some(PointerEvents::None));

            // Inner sits at [10..110, 10..110], concentric radius = 40px, overflow: hidden.
            let inner = tx.create();
            tx.edit::<Layout>(inner).width(Length::percent(100.0)).height(Length::percent(100.0));
            tx.edit::<Visual>(inner)
                .overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden)
                .corner_radius_mode(CornerRadiusMode::Concentric);
            tx.edit::<Interaction>(inner)
                .pointer_events(Some(PointerEvents::Auto))
                .listen(InteractionEvent::Press);

            let inner_child = tx.create();
            tx.edit::<Layout>(inner_child).width(Length::percent(100.0)).height(Length::percent(100.0));
            tx.edit::<Interaction>(inner_child).listen(InteractionEvent::Press);

            tx.set_children(inner, &[inner_child]);
            tx.set_children(outer, &[inner]);
            tx.set_children(NodeId::ROOT, &[back, outer]);
            (back, inner, inner_child)
        });
    assert_eq!(radii_px(scene.resolved_concentric(inner).expect("inner")), [40.0; 4]);
    // Center of inner (60, 60) hits `inner_child`; corner tip (12, 12) is outside the 40px arc -> falls through to `back`.
    assert_eq!(scene.hit_test(&store, 60.0, 60.0), Some(inner_child));
    assert_eq!(scene.hit_test(&store, 12.0, 12.0), Some(back));
}

#[test]
fn rtl_mixed_kinds_inset_circle_square_sharp_floor_and_hoisted_abs() {
    let dc = DisplayCornerRadii::uniform(40.0, true);
    let (_store, scene, (rtl_in, inset_in, circ_in, sq_in, sharp_in, clamp_in, abs_root)) =
        scene_with(400.0, 600.0, dc, |tx| {
            // Root has its own border_radius=24 to test hoisted position:absolute vs display corners.
            tx.edit::<Visual>(NodeId::ROOT).border_radius(24.0);

            // 1. RTL logical corners with mixed kinds [Bevel 24, Round 0, Round 0, Scoop 16].
            let rtl = tx.create();
            tx.edit::<Layout>(rtl).direction(Direction::Rtl)
                .width(Length::points(120.0)).height(Length::points(80.0))
                .padding_top(Length::points(4.0)).padding_right(Length::points(4.0))
                .padding_bottom(Length::points(4.0)).padding_left(Length::points(4.0));
            let rtl_shape = BoxShapeRes(BoxShape::corners(
                CornerSpec::bevel(24.0), CornerSpec::round(0.0),
                CornerSpec::round(0.0), CornerSpec::scoop(16.0),
            ));
            tx.edit::<Visual>(rtl).corners_logical(true).border_shape(Some(&rtl_shape));
            let rtl_in = tx.create();
            tx.edit::<Layout>(rtl_in).width(Length::percent(100.0)).height(Length::percent(100.0));
            tx.edit::<Visual>(rtl_in).corner_radius_mode(CornerRadiusMode::Concentric);
            tx.set_children(rtl, &[rtl_in]);

            // 2. BoxShape::Inset (10px inset on all sides, r=24) -> child inset 14px from outer = 4px from inset box -> r=20.
            let inset_box = tx.create();
            tx.edit::<Layout>(inset_box)
                .width(Length::points(120.0)).height(Length::points(100.0))
                .padding_top(Length::points(14.0)).padding_right(Length::points(14.0))
                .padding_bottom(Length::points(14.0)).padding_left(Length::points(14.0));
            let inset_sh = BoxShapeRes(BoxShape::inset(10.0, 10.0, 10.0, 10.0, 24.0));
            tx.edit::<Visual>(inset_box).border_shape(Some(&inset_sh));
            let inset_in = tx.create();
            tx.edit::<Layout>(inset_in).width(Length::percent(100.0)).height(Length::percent(100.0));
            tx.edit::<Visual>(inset_in).corner_radius_mode(CornerRadiusMode::Concentric);
            tx.set_children(inset_box, &[inset_in]);

            // 3. BoxShape::Circle (100x100, centered r=40 -> inscribed 80x80 at +10,+10) with child at +16,+16 (6px inside -> r=34).
            let circ_box = tx.create();
            tx.edit::<Layout>(circ_box)
                .width(Length::points(100.0)).height(Length::points(100.0))
                .padding_top(Length::points(16.0)).padding_right(Length::points(16.0))
                .padding_bottom(Length::points(16.0)).padding_left(Length::points(16.0));
            let circ_sh = BoxShapeRes(BoxShape::circle(DimCoord::pct(50.0), DimCoord::pct(50.0), DimCoord::px(40.0)));
            tx.edit::<Visual>(circ_box).border_shape(Some(&circ_sh));
            let circ_in = tx.create();
            tx.edit::<Layout>(circ_in).width(Length::percent(100.0)).height(Length::percent(100.0));
            tx.edit::<Visual>(circ_in).corner_radius_mode(CornerRadiusMode::Concentric);
            tx.set_children(circ_box, &[circ_in]);

            // 4. Explicit CornerShapeKind::Square parent blocks grandparent's r=24.
            let gp = tx.create();
            tx.edit::<Layout>(gp).width(Length::points(100.0)).height(Length::points(80.0));
            tx.edit::<Visual>(gp).border_radius(24.0);
            let sq_parent = tx.create();
            tx.edit::<Layout>(sq_parent).width(Length::percent(100.0)).height(Length::percent(100.0))
                .padding_top(Length::points(4.0)).padding_right(Length::points(4.0))
                .padding_bottom(Length::points(4.0)).padding_left(Length::points(4.0));
            tx.edit::<Visual>(sq_parent).corner_shape(CornerShapeKind::Square);
            let sq_in = tx.create();
            tx.edit::<Layout>(sq_in).width(Length::percent(100.0)).height(Length::percent(100.0));
            tx.edit::<Visual>(sq_in).border_radius(6.0).corner_radius_mode(CornerRadiusMode::Concentric);
            tx.set_children(sq_parent, &[sq_in]);
            tx.set_children(gp, &[sq_parent]);

            // 5. Non-root `[20, 0, 0, 20]` sharp corners stay 0 even with floor=6, and floor=8 > outer=4 clamps to 4.
            let sharp_p = tx.create();
            tx.edit::<Layout>(sharp_p).width(Length::points(100.0)).height(Length::points(60.0))
                .padding_top(Length::points(4.0)).padding_right(Length::points(4.0))
                .padding_bottom(Length::points(4.0)).padding_left(Length::points(4.0));
            let sharp_sh = BoxShapeRes(BoxShape::corners(
                CornerSpec::round(20.0), CornerSpec::round(0.0),
                CornerSpec::round(0.0), CornerSpec::round(20.0),
            ));
            tx.edit::<Visual>(sharp_p).border_shape(Some(&sharp_sh));
            let sharp_in = tx.create();
            tx.edit::<Layout>(sharp_in).width(Length::percent(100.0)).height(Length::percent(100.0));
            tx.edit::<Visual>(sharp_in).border_radius(6.0).corner_radius_mode(CornerRadiusMode::Concentric);
            tx.set_children(sharp_p, &[sharp_in]);

            let small_p = tx.create();
            tx.edit::<Layout>(small_p).width(Length::points(80.0)).height(Length::points(60.0))
                .padding_top(Length::points(3.0)).padding_right(Length::points(3.0))
                .padding_bottom(Length::points(3.0)).padding_left(Length::points(3.0));
            tx.edit::<Visual>(small_p).border_radius(4.0);
            let clamp_in = tx.create();
            tx.edit::<Layout>(clamp_in).width(Length::percent(100.0)).height(Length::percent(100.0));
            tx.edit::<Visual>(clamp_in).border_radius(8.0).corner_radius_mode(CornerRadiusMode::Concentric);
            tx.set_children(small_p, &[clamp_in]);

            // 6. position:absolute child hoisted to ROOT respects ROOT's border_radius=24 (not display=40).
            let abs_root = tx.create();
            tx.edit::<Layout>(abs_root).position(Position::Absolute)
                .inset_top(Length::points(8.0)).inset_right(Length::points(8.0))
                .inset_bottom(Length::points(8.0)).inset_left(Length::points(8.0));
            tx.edit::<Visual>(abs_root).corner_radius_mode(CornerRadiusMode::Concentric);

            tx.set_children(NodeId::ROOT, &[rtl, inset_box, circ_box, gp, sharp_p, small_p, abs_root]);
            (rtl_in, inset_in, circ_in, sq_in, sharp_in, clamp_in, abs_root)
        });

    let r_rtl = scene.resolved_concentric(rtl_in).expect("rtl");
    assert_eq!(radii_px(r_rtl), [0.0, 20.0, 12.0, 0.0]);
    assert_eq!(kinds(r_rtl), [CornerKind::Round, CornerKind::Bevel, CornerKind::Scoop, CornerKind::Round]);
    assert_eq!(radii_px(scene.resolved_concentric(inset_in).expect("inset")), [20.0; 4]);
    assert_eq!(radii_px(scene.resolved_concentric(circ_in).expect("circle")), [34.0; 4]);
    assert_eq!(radii_px(scene.resolved_concentric(sq_in).expect("square")), [0.0; 4]);
    assert_eq!(radii_px(scene.resolved_concentric(sharp_in).expect("sharp")), [16.0, 0.0, 0.0, 16.0]);
    assert_eq!(radii_px(scene.resolved_concentric(clamp_in).expect("clamped")), [4.0; 4]);
    let r_abs = scene.resolved_concentric(abs_root).expect("abs_root");
    assert_eq!(radii_px(r_abs), [16.0; 4], "position:absolute hoisted to ROOT must use ROOT's r=24");
    assert_eq!(kinds(r_abs), [CornerKind::Round; 4]);

    // Display-root desktop fallback: DisplayCornerRadii::ZERO + rounded_concentric_min(8.0) -> [8; 4].
    let (_s2, sc2, desk_bar) = scene_with(300.0, 200.0, DisplayCornerRadii::ZERO, |tx| {
        let bar = tx.create();
        tx.edit::<Layout>(bar).width(Length::points(200.0)).height(Length::points(44.0));
        tx.edit::<Visual>(bar).border_radius(8.0).corner_radius_mode(CornerRadiusMode::Concentric);
        tx.set_children(NodeId::ROOT, &[bar]);
        bar
    });
    assert_eq!(radii_px(sc2.resolved_concentric(desk_bar).expect("desk_bar")), [8.0; 4]);
}

#[test]
fn corner_round_rule_overrides_base_continuous_curve() {
    let (store, mut scene, inner) = scene_with(200.0, 200.0, DisplayCornerRadii::ZERO, |tx| {
        let outer = tx.create();
        tx.edit::<Layout>(outer).width(Length::points(160.0)).height(Length::points(100.0))
            .padding_top(Length::points(8.0)).padding_right(Length::points(8.0))
            .padding_bottom(Length::points(8.0)).padding_left(Length::points(8.0));
        tx.edit::<Visual>(outer).border_radius(24.0);
        let inner = tx.create();
        tx.edit::<Layout>(inner).width(Length::percent(100.0)).height(Length::percent(100.0));
        tx.edit::<Visual>(inner)
            .corner_curve(CornerCurve::Continuous)
            .corner_radius_mode(CornerRadiusMode::Concentric);
        let mut hover_round = RowPatch::new();
        hover_round.set(Visual::CORNER_SHAPE, CornerShapeKind::Round);
        tx.edit::<Responsive>(inner).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::state(InteractionState::HOVER), hover_round),
        ])));
        tx.set_children(outer, &[inner]);
        tx.set_children(NodeId::ROOT, &[outer]);
        inner
    });
    assert_eq!(kinds(scene.effective_composed_rect_shape(&store, inner).expect("base")), [CornerKind::Squircle; 4]);
    let mut events = nativeview_abi::EventBatchBuf::new();
    let _ = scene.resolve_mouse(&store, InteractionEvent::PointerMove, 40.0, 40.0, &mut events);
    assert_eq!(kinds(scene.resolved_concentric(inner).expect("hovered")), [CornerKind::Round; 4]);
    assert_eq!(kinds(scene.effective_composed_rect_shape(&store, inner).expect("hovered")), [CornerKind::Round; 4]);
}
