use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    FlexDirection, Interaction, InteractionEvent, Layout, Overflow, Visual, register_core_tables,
};
use nativeview_tables::{BoxShape, BoxShapeRes, pct};
use nativeview_test_support::count_allocs;

#[test]
fn overflow_clip_preserves_flex_auto_min_size_and_clips_without_scroll_container() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();

    // Parent row width=100px holding a flex item with a 180px wide inner child:
    // - With `Overflow::Hidden`: CSS scroll container zeroes `min-width: auto`, so item shrinks to 100px.
    // - With `Overflow::Clip`: NOT a scroll container, so `min-width: auto` keeps item at 180px!
    let hidden_row = tx.create();
    tx.edit::<Layout>(hidden_row)
        .width(Length::points(100.0))
        .height(Length::points(40.0))
        .flex_direction(FlexDirection::Row);
    let hidden_item = tx.create();
    tx.edit::<Layout>(hidden_item).height(Length::points(40.0));
    tx.edit::<Visual>(hidden_item)
        .overflow_x(Overflow::Hidden)
        .overflow_y(Overflow::Hidden);
    let hidden_content = tx.create();
    tx.edit::<Layout>(hidden_content)
        .width(Length::points(180.0))
        .height(Length::points(40.0));
    tx.set_children(hidden_item, &[hidden_content]);
    tx.set_children(hidden_row, &[hidden_item]);

    let clip_row = tx.create();
    tx.edit::<Layout>(clip_row)
        .width(Length::points(100.0))
        .height(Length::points(40.0))
        .flex_direction(FlexDirection::Row);
    let clip_item = tx.create();
    tx.edit::<Layout>(clip_item).height(Length::points(40.0));
    tx.edit::<Visual>(clip_item)
        .overflow_x(Overflow::Clip)
        .overflow_y(Overflow::Clip);
    let clip_content = tx.create();
    tx.edit::<Layout>(clip_content)
        .width(Length::points(180.0))
        .height(Length::points(40.0));
    tx.edit::<Interaction>(clip_content).listen(InteractionEvent::Press);
    tx.set_children(clip_item, &[clip_content]);
    tx.set_children(clip_row, &[clip_item]);

    // Fixed-size 60x40 `overflow: clip` box with an overflowing 120x40 child to verify hit clipping.
    let clip_box = tx.create();
    tx.edit::<Layout>(clip_box)
        .width(Length::points(60.0))
        .height(Length::points(40.0));
    tx.edit::<Visual>(clip_box)
        .overflow_x(Overflow::Clip)
        .overflow_y(Overflow::Clip);
    let overflow_child = tx.create();
    tx.edit::<Layout>(overflow_child)
        .width(Length::points(120.0))
        .height(Length::points(40.0))
        .flex_shrink(0.0);
    tx.edit::<Interaction>(overflow_child).listen(InteractionEvent::Press);
    tx.set_children(clip_box, &[overflow_child]);

    tx.set_children(NodeId::ROOT, &[hidden_row, clip_row, clip_box]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);

    let hidden_w = scene.layout_of(hidden_item).unwrap().width;
    let clip_w = scene.layout_of(clip_item).unwrap().width;
    assert!(
        (hidden_w - 100.0).abs() < 0.5,
        "overflow:hidden should zero flex min-width:auto and shrink to 100px, got {hidden_w}"
    );
    assert!(
        (clip_w - 180.0).abs() < 0.5,
        "overflow:clip must preserve flex min-width:auto (180px), got {clip_w}"
    );

    // `Overflow::Clip` is NOT a scroll container, yet DOES clip and marks `has_clipping_descendant`.
    assert!(!scene.is_scroll_container(&store, clip_item));
    assert!(!scene.is_scroll_container(&store, clip_box));
    assert!(scene.has_clipping_descendant(&store, NodeId::ROOT));
    assert!(scene.subtree_clips(&store, clip_box));

    let box_rect = scene.layout_of(clip_box).unwrap();
    assert_eq!(
        scene.hit_test(&store, box_rect.x + 30.0, box_rect.y + 20.0),
        Some(overflow_child),
        "inside overflow:clip bounds must hit"
    );
    assert_eq!(
        scene.hit_test(&store, box_rect.x + 90.0, box_rect.y + 20.0),
        None,
        "outside overflow:clip bounds must be clipped"
    );
}

#[test]
fn clip_path_clips_self_and_descendant_hit_testing_with_zero_allocs() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();

    // 100x100 parent with `clip-path: circle(50% at 50% 50%)` and a 100x100 interactive child.
    let host = tx.create();
    tx.edit::<Layout>(host)
        .width(Length::points(100.0))
        .height(Length::points(100.0));
    tx.edit::<Visual>(host)
        .clip_path(Some(&BoxShapeRes(BoxShape::circle(pct(50.0), pct(50.0), pct(50.0)))));
    tx.edit::<Interaction>(host).listen(InteractionEvent::Press);

    let child = tx.create();
    tx.edit::<Layout>(child)
        .width(Length::points(100.0))
        .height(Length::points(100.0));
    tx.edit::<Interaction>(child).listen(InteractionEvent::Press);
    tx.set_children(host, &[child]);
    tx.set_children(NodeId::ROOT, &[host]);

    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 200.0, height: 200.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);

    // Warm the stacking cache once.
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(child));
    assert_eq!(scene.hit_test(&store, 5.0, 5.0), None);
    assert!(scene.has_clipping_descendant(&store, NodeId::ROOT));

    // Steady-state hit-testing through `clip-path` must allocate 0 bytes.
    let ((inside, corner), allocs) = count_allocs(|| {
        (
            scene.hit_test(&store, 50.0, 50.0),
            scene.hit_test(&store, 5.0, 5.0),
        )
    });
    assert_eq!(allocs, 0, "clip_path hit_test must be zero-alloc");
    assert_eq!(inside, Some(child));
    assert_eq!(corner, None);
}

#[test]
fn clip_path_clips_escaping_fixed_descendant_and_root_clip_path_clips_hits() {
    use nativeview_layout::{SceneStackingStyleSource, StackingNodeRole};
    use nativeview_tables::tables::Position;

    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();

    // 1. `overflow: hidden` outer (100x100) -> `clip-path: circle(50% at 50% 50%)` mid (100x100)
    //    -> escaping `position: fixed` child (200x200 at (0, 0)):
    //    The fixed child escapes `overflow: hidden` (not its containing block), yet MUST be
    //    clipped by `mid`'s `clip-path`!
    let outer = tx.create();
    tx.edit::<Layout>(outer)
        .width(Length::points(100.0))
        .height(Length::points(100.0));
    tx.edit::<Visual>(outer)
        .overflow_x(Overflow::Hidden)
        .overflow_y(Overflow::Hidden);

    let mid = tx.create();
    tx.edit::<Layout>(mid)
        .width(Length::points(100.0))
        .height(Length::points(100.0));
    tx.edit::<Visual>(mid)
        .clip_path(Some(&BoxShapeRes(BoxShape::circle(pct(50.0), pct(50.0), pct(50.0)))));

    let fixed_child = tx.create();
    tx.edit::<Layout>(fixed_child)
        .position(Position::Fixed)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(200.0))
        .height(Length::points(200.0));
    tx.edit::<Interaction>(fixed_child).listen(InteractionEvent::Press);

    tx.set_children(mid, &[fixed_child]);
    tx.set_children(outer, &[mid]);
    tx.set_children(NodeId::ROOT, &[outer]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 200.0, height: 200.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);

    // Inside `mid`'s circle hits `fixed_child`.
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(fixed_child));
    // Corner inside `outer` (5, 5) is outside `mid`'s circle -> MUST NOT hit `fixed_child`.
    assert_eq!(scene.hit_test(&store, 5.0, 5.0), None);
    // Outside both `outer` and `mid`'s circle (150, 150) -> MUST NOT hit `fixed_child`.
    assert_eq!(scene.hit_test(&store, 150.0, 150.0), None);

    // Verify `StackingNodeRole` tracks `has_clip_path`.
    let style_src = SceneStackingStyleSource::new(scene.style_cascade(), |_, tf| tf);
    assert!(StackingNodeRole::resolve(&store, &style_src, mid, false, false).has_clip_path);
    assert!(!StackingNodeRole::resolve(&store, &style_src, outer, false, false).has_clip_path);

    // 2. Root `NodeId::ROOT` `clip-path` clips hits on root and descendants.
    let mut root_store = NodeStore::new();
    let mut rtx = root_store.tx();
    rtx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(100.0))
        .height(Length::points(100.0));
    rtx.edit::<Visual>(NodeId::ROOT)
        .clip_path(Some(&BoxShapeRes(BoxShape::circle(pct(50.0), pct(50.0), pct(50.0)))));
    let rchild = rtx.create();
    rtx.edit::<Layout>(rchild)
        .width(Length::points(100.0))
        .height(Length::points(100.0));
    rtx.edit::<Interaction>(rchild).listen(InteractionEvent::Press);
    rtx.set_children(NodeId::ROOT, &[rchild]);
    let mut rchanges = ChangeSet::default();
    rtx.commit_into(&mut rchanges);

    let mut rscene = LaidOutScene::new(TaffyStoreLayout::new());
    rscene.set_viewport(Viewport { width: 100.0, height: 100.0, scale_factor: 1.0 });
    rscene.commit_frame(&root_store, &rchanges);
    assert_eq!(rscene.hit_test(&root_store, 50.0, 50.0), Some(rchild));
    assert_eq!(rscene.hit_test(&root_store, 4.0, 4.0), None, "root clip-path must clip corner hits");
}

#[test]
fn border_shape_180deg_badge_cutout_misses_card_and_hits_badge_sibling_zero_alloc() {
    use core::f32::consts::SQRT_2;
    use nativeview_engine::shape::{BoxShapeExt, Cutout};
    use nativeview_tables::shape::{BoxShape, BoxShapeRes, Corner};
    use nativeview_tables::tables::Position;

    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();

    // Badge diameter = 40px, clearance gap = 6px -> cutout radius r = 26px, center c = r * sqrt(2).
    let d = 40.0f32;
    let gap = 6.0f32;
    let r = d * 0.5 + gap;
    let c = r * SQRT_2;

    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(240.0))
        .height(Length::points(200.0));

    // Sibling circular badge placed BEFORE the card in DOM order (so the card paints on top of it,
    // and only the concave cutout lets clicks at `(c, c)` pass through to the badge).
    let badge = tx.create();
    tx.edit::<Layout>(badge)
        .position(Position::Absolute)
        .inset_left(Length::points(c - d * 0.5))
        .inset_top(Length::points(c - d * 0.5))
        .width(Length::points(d))
        .height(Length::points(d));
    tx.edit::<Visual>(badge).border_shape(Some(&BoxShapeRes(BoxShape::circle(
        nativeview_tables::shape::pct(50.0),
        nativeview_tables::shape::pct(50.0),
        nativeview_tables::shape::pct(50.0),
    ))));
    tx.edit::<Interaction>(badge).listen(InteractionEvent::Press);

    // Card with 180° top-left concave cutout and `overflow: clip` + full-bleed child.
    let card = tx.create();
    tx.edit::<Layout>(card)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(200.0))
        .height(Length::points(160.0));
    let card_shape = BoxShape::rect(20.0).cutout(
        Corner::TopLeft,
        Cutout::circle(d).gap(gap).hug_deg(180.0),
    );
    tx.edit::<Visual>(card)
        .overflow_x(Overflow::Clip)
        .overflow_y(Overflow::Clip)
        .border_shape(Some(&BoxShapeRes(card_shape)));
    tx.edit::<Interaction>(card).listen(InteractionEvent::Press);

    // Full-bleed child inside the overflow-clipping card: must also be clipped out of `(c, c)`!
    let card_child = tx.create();
    tx.edit::<Layout>(card_child)
        .width(Length::points(200.0))
        .height(Length::points(160.0));
    tx.edit::<Interaction>(card_child).listen(InteractionEvent::Press);
    tx.set_children(card, &[card_child]);

    tx.set_children(NodeId::ROOT, &[badge, card]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 240.0, height: 200.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);

    // Warm caches.
    assert_eq!(
        scene.hit_test(&store, c, c),
        Some(badge),
        "click at cutout center ({c}, {c}) must miss card & card_child and hit sibling badge"
    );
    assert_eq!(
        scene.hit_test(&store, 120.0, 90.0),
        Some(card_child),
        "click inside card body must hit card_child"
    );
    // Point inside the clearance gap ring (distance d/2 + gap/2 = 23px from `(c, c)` toward `(0, 0)`):
    // outside badge (radius 20) and outside card cutout (radius 26) -> hits neither!
    let gap_x = c - 23.0 / SQRT_2;
    let gap_y = c - 23.0 / SQRT_2;
    assert_eq!(
        scene.hit_test(&store, gap_x, gap_y),
        None,
        "click inside clearance gap between badge and card cutout must miss both"
    );

    // Steady-state hit-testing through `border_shape` must allocate 0 bytes.
    let ((at_badge, at_body, at_gap), allocs) = count_allocs(|| {
        (
            scene.hit_test(&store, c, c),
            scene.hit_test(&store, 120.0, 90.0),
            scene.hit_test(&store, gap_x, gap_y),
        )
    });
    assert_eq!(allocs, 0, "border_shape hit_test must be zero-alloc");
    assert_eq!(at_badge, Some(badge));
    assert_eq!(at_body, Some(card_child));
    assert_eq!(at_gap, None);
}

#[test]
fn svg_clip_path_concave_and_nonzero_vs_evenodd_hit_testing_zero_alloc() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();

    // Two 100x100 sibling boxes side by side:
    // - Left: NonZero 5-point star `clip-path: path(...)` -> center (50, 52) HITS.
    // - Right: EvenOdd 5-point star `clip-path: path(evenodd, ...)` -> center (150, 52) MISSES.
    // - Below: Concave C-shape -> bay (65, 150) MISSES, spine (20, 150) HITS.
    let star_d = "M 50 0 L 80 100 L 0 38 L 100 38 L 20 100 Z";
    let row = tx.create();
    tx.edit::<Layout>(row)
        .width(Length::points(200.0))
        .height(Length::points(100.0))
        .flex_direction(FlexDirection::Row);

    let nz_box = tx.create();
    tx.edit::<Layout>(nz_box).width(Length::points(100.0)).height(Length::points(100.0));
    tx.edit::<Visual>(nz_box).clip_path(Some(&BoxShapeRes(BoxShape::from_svg_path(star_d))));
    tx.edit::<Interaction>(nz_box).listen(InteractionEvent::Press);

    let eo_box = tx.create();
    tx.edit::<Layout>(eo_box).width(Length::points(100.0)).height(Length::points(100.0));
    tx.edit::<Visual>(eo_box).clip_path(Some(&BoxShapeRes(BoxShape::from_svg_path(&format!(
        "evenodd, {star_d}"
    )))));
    tx.edit::<Interaction>(eo_box).listen(InteractionEvent::Press);
    tx.set_children(row, &[nz_box, eo_box]);

    let concave_box = tx.create();
    tx.edit::<Layout>(concave_box).width(Length::points(100.0)).height(Length::points(100.0));
    tx.edit::<Visual>(concave_box).clip_path(Some(&BoxShapeRes(BoxShape::from_svg_path(
        "M 10 10 H 90 V 30 H 35 V 70 H 90 V 90 H 10 Z",
    ))));
    tx.edit::<Interaction>(concave_box).listen(InteractionEvent::Press);

    tx.set_children(NodeId::ROOT, &[row, concave_box]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 200.0, height: 220.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);

    // Warm caches.
    assert_eq!(scene.hit_test(&store, 50.0, 52.0), Some(nz_box));
    assert_eq!(scene.hit_test(&store, 150.0, 52.0), None);
    assert_eq!(scene.hit_test(&store, 150.0, 20.0), Some(eo_box));
    assert_eq!(scene.hit_test(&store, 20.0, 150.0), Some(concave_box));
    assert_eq!(scene.hit_test(&store, 65.0, 150.0), None);

    let ((h_nz, h_eo_hole, h_eo_arm, h_spine, h_bay), allocs) = count_allocs(|| {
        (
            scene.hit_test(&store, 50.0, 52.0),
            scene.hit_test(&store, 150.0, 52.0),
            scene.hit_test(&store, 150.0, 20.0),
            scene.hit_test(&store, 20.0, 150.0),
            scene.hit_test(&store, 65.0, 150.0),
        )
    });
    assert_eq!(allocs, 0, "SVG clip-path hit_test must be zero-alloc");
    assert_eq!(h_nz, Some(nz_box));
    assert_eq!(h_eo_hole, None);
    assert_eq!(h_eo_arm, Some(eo_box));
    assert_eq!(h_spine, Some(concave_box));
    assert_eq!(h_bay, None);
}
