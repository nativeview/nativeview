use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    FlexDirection, Interaction, InteractionEvent, Layout, Overflow, Visual, register_core_tables,
};
use nativeview_tables::{ClipShape, ClipShapeRes};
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
        .clip_path(Some(&ClipShapeRes(ClipShape::circle(0.5, 0.5, 0.5))));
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
        .clip_path(Some(&ClipShapeRes(ClipShape::circle(0.5, 0.5, 0.5))));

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
        .clip_path(Some(&ClipShapeRes(ClipShape::circle(0.5, 0.5, 0.5))));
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
