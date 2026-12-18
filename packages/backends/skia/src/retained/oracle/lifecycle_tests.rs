//! Inherited typography stop-pruning, chunk arena compaction memory/pixel parity, and
//! `scroll_into_view` (including `display: none` and virtualized `virtual_top_spacer`) tests.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::tables::{
    BackgroundFillRes, Display, FlexDirection, Layout, Overflow, Position, Scroll, TextContent,
    Transform, Typography, Visual,
};

use super::tests::assert_scene_matches_fresh_display_list;
use crate::retained::SceneDirtyKind;
use crate::SkiaBackend;

#[test]
fn inherited_typography_stop_pruning_skips_overriding_subtree() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );

    let parent = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        let parent = tx.create();
        tx.edit::<Layout>(parent)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        tx.edit::<Typography>(parent).color(Rgba::rgb(200, 200, 200));

        let override_branch = tx.create();
        tx.edit::<Layout>(override_branch)
            .width(Length::points(150.0))
            .height(Length::points(200.0));
        tx.edit::<Typography>(override_branch).color(Rgba::rgb(255, 0, 0));
        let mut leaves = Vec::with_capacity(50);
        for _ in 0..50 {
            let leaf = tx.create();
            tx.edit::<Layout>(leaf)
                .width(Length::points(100.0))
                .height(Length::points(10.0));
            tx.edit::<TextContent>(leaf).text("Fixed Red");
            leaves.push(leaf);
        }
        tx.set_children(override_branch, &leaves);

        let inherit_leaf = tx.create();
        tx.edit::<Layout>(inherit_leaf)
            .width(Length::points(100.0))
            .height(Length::points(20.0));
        tx.edit::<TextContent>(inherit_leaf).text("Inherits");

        tx.set_children(parent, &[override_branch, inherit_leaf]);
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.commit_into(&mut changes);
        parent
    };
    backend.commit(&store, &changes).expect("initial commit");

    let before_emitted = backend.scene().stats().chunks_emitted;
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(parent).color(Rgba::rgb(0, 255, 128));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("color change");
    let emitted = backend.scene().stats().chunks_emitted - before_emitted;

    assert_eq!(
        backend.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::PaintOnly)
    );
    assert!(
        emitted <= 4,
        "stop-pruning must NOT re-emit the 50 descendants under overriding branch (emitted {emitted})"
    );
    assert_scene_matches_fresh_display_list(&mut backend, &store, 300, 200, "stop-pruning");
}

#[test]
fn chunk_arena_compaction_keeps_memory_bounded_and_preserves_pixel_parity() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 200.0,
            height: 100.0,
            scale_factor: 1.0,
        },
    );

    let card = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(180.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(card).background(Rgba::rgb(20, 40, 80));
        tx.edit::<TextContent>(card).text("Churn frame 0000000000000000");

        let grad_card = tx.create();
        tx.edit::<Layout>(grad_card)
            .width(Length::points(180.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(grad_card)
            .background_fill(Some(&BackgroundFillRes(BackgroundFill::linear(
                45.0,
                vec![
                    GradientStop::new(0.0, ColorRgba::rgb(239, 68, 68)),
                    GradientStop::new(1.0, ColorRgba::rgb(59, 130, 246)),
                ],
            ))));
        tx.set_children(NodeId::ROOT, &[card, grad_card]);
        tx.commit_into(&mut changes);
        card
    };
    backend.commit(&store, &changes).expect("init");

    for frame in 0..600u32 {
        let mut tx = store.tx();
        tx.edit::<Visual>(card)
            .background(Rgba::rgb((frame & 255) as u8, 80, 120));
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("churn frame");
    }

    assert!(
        backend.scene().arena_compactions() >= 1,
        "arena must compact dead ops under sustained paint churn"
    );
    assert!(
        backend.scene().arenas().ops.len() < 600,
        "compacted ops arena must stay bounded, got {}",
        backend.scene().arenas().ops.len()
    );
    assert_scene_matches_fresh_display_list(
        &mut backend,
        &store,
        200,
        100,
        "post-compaction pixel parity (including preserved gradient + text)",
    );
}

#[test]
fn scroll_into_view_handles_offscreen_display_none_and_virtual_top_spacer() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 200.0,
            height: 100.0,
            scale_factor: 1.0,
        },
    );

    let (scroll, target, hidden_target) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        let scroll = tx.create();
        tx.edit::<Layout>(scroll)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(scroll);
        tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);
        let mut kids = Vec::new();
        for _ in 0..10 {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(200.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            kids.push(item);
        }
        let hidden = tx.create();
        tx.edit::<Layout>(hidden)
            .display(Display::None)
            .width(Length::points(200.0))
            .height(Length::points(40.0));
        kids.push(hidden);
        let target = kids[7]; // y = 280..320
        tx.set_children(scroll, &kids);
        tx.set_children(NodeId::ROOT, &[scroll]);
        tx.commit_into(&mut changes);
        (scroll, target, hidden)
    };
    backend.commit(&store, &changes).expect("init");

    // 1. display: none target must be rejected cleanly without scrolling.
    assert!(!backend.scroll_into_view(&store, hidden_target));
    assert_eq!(backend.scroll_offset(scroll), (0.0, 0.0));

    // 2. Normal offscreen child scrolls minimally to bring y=280..320 into 0..100.
    assert!(backend.scroll_into_view(&store, target));
    let (_, sy) = backend.scroll_offset(scroll);
    assert!(
        (sy - 220.0).abs() <= 1.0,
        "expected minimal scroll y ~= 220, got {sy}"
    );
    assert!(!backend.scroll_into_view(&store, target));

    // 3. Virtualized container with `virtual_top_spacer = Some(1000.0)` starting at raw sy = 500.0.
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroll)
            .virtual_top_spacer(Some(1000.0))
            .virtual_total_height(Some(2000.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("virtual scroll");
    assert_eq!(
        backend.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::LayoutOrTree)
    );
    backend.set_scroll_offset(&store, scroll, 0.0, 500.0);
    assert_eq!(
        backend.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::CompositeOnly),
        "update_scroll must update last_dirty_kind from LayoutOrTree to CompositeOnly"
    );
    assert!(backend.scroll_into_view(&store, target));
    let (_, vsy) = backend.scroll_offset(scroll);
    assert!(
        (vsy - 1220.0).abs() <= 1.0,
        "expected virtualized raw scroll y ~= 1220 (spacer 1000 + shift 220), got {vsy}"
    );
    assert!(!backend.scroll_into_view(&store, target));

    // 4. Upward scroll (`dy < 0`) while `0 <= sy < virtual_top_spacer`:
    //    Translate the first item above `view.y` (`-30px`) with `sy = 500.0 < spacer (1000.0)`
    //    -> MUST scroll UPWARD (to `470.0`), NEVER jump forward to `spacer (1000.0)`!
    let top_item = store.children(scroll)[0];
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(top_item).translate_y(-30.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("translate top_item");
    backend.set_scroll_offset(&store, scroll, 0.0, 500.0);
    assert!(backend.scroll_into_view(&store, top_item));
    let (_, up_sy) = backend.scroll_offset(scroll);
    assert!(
        (up_sy - 470.0).abs() <= 1.0,
        "upward scroll_into_view with 0 <= sy < spacer must decrease sy to ~470 (never jump forward to spacer 1000), got {up_sy}"
    );
    // And when `sy == 0.0 < spacer`, upward scroll must clamp at `0.0` (not jump forward to 1000!).
    backend.set_scroll_offset(&store, scroll, 0.0, 0.0);
    assert!(!backend.scroll_into_view(&store, top_item));
    assert_eq!(backend.scroll_offset(scroll).1, 0.0);

    // 5. Ancestor `Transform` and `Position::Sticky` deltas inside a `Scroll` container.
    let (tf_scroll, tf_target, sticky_target) = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc);
        tx.edit::<Visual>(sc).overflow_y(Overflow::Scroll);

        let sticky = tx.create();
        tx.edit::<Layout>(sticky)
            .position(Position::Sticky)
            .inset_top(Length::points(0.0))
            .width(Length::points(200.0))
            .height(Length::points(30.0))
            .flex_shrink(0.0);

        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper)
            .width(Length::points(200.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        // Ancestor Transform shifts `tf_target` down by +180px (below the 100px viewport!).
        tx.edit::<Transform>(wrapper).translate_y(180.0);
        let tf_target = tx.create();
        tx.edit::<Layout>(tf_target)
            .width(Length::points(200.0))
            .height(Length::points(40.0));
        tx.set_children(wrapper, &[tf_target]);

        let spacer_box = tx.create();
        tx.edit::<Layout>(spacer_box)
            .width(Length::points(200.0))
            .height(Length::points(300.0))
            .flex_shrink(0.0);

        let content = tx.create();
        tx.edit::<Layout>(content)
            .width(Length::points(200.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.set_children(content, &[sticky, wrapper, spacer_box]);
        tx.set_children(sc, &[content]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, tf_target, sticky)
    };
    backend.commit(&store, &changes).expect("tf+sticky scroll");
    // `tf_target` layout y=30..70, shifted by wrapper's translate_y(+180) -> y=210..250 -> scroll to 150!
    assert!(backend.scroll_into_view(&store, tf_target));
    let (_, tf_sy) = backend.scroll_offset(tf_scroll);
    assert!(
        (tf_sy - 150.0).abs() <= 1.0,
        "ancestor Transform translate_y(+180) must scroll tf_target to ~150, got {tf_sy}"
    );
    // `sticky_target` is stuck at top of viewport (`sticky_y = +150`) -> already visible, zero scroll!
    assert!(
        !backend.scroll_into_view(&store, sticky_target),
        "currently stuck Position::Sticky header is already visible and must not scroll"
    );
    assert!((backend.scroll_offset(tf_scroll).1 - 150.0).abs() <= 1.0);
}

#[test]
fn border_shape_oracle_matches_retained_scene_pixels() {
    use nativeview_engine::shape::{BoxShapeExt, Cutout};
    use nativeview_tables::paint::{BackgroundFill, GradientStop};
    use nativeview_tables::shape::{BoxShape, BoxShapeRes, Corner};
    use nativeview_tables::tables::{BackgroundFillRes, BoxShadow, BoxShadows};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 240.0, height: 140.0, scale_factor: 1.0 },
    );

    let shape = BoxShape::rect(14.0)
        .cutout(Corner::TopLeft, Cutout::circle(24.0).gap(4.0).hug_deg(180.0));
    let hex = BoxShape::regular_polygon(6, 8.0);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(240.0))
            .height(Length::points(140.0))
            .position(Position::Relative);
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(12, 16, 28));

        let card = tx.create();
        tx.edit::<Layout>(card)
            .position(Position::Absolute)
            .inset_left(Length::points(16.0))
            .inset_top(Length::points(16.0))
            .width(Length::points(100.0))
            .height(Length::points(96.0));
        tx.edit::<Visual>(card)
            .background(Rgba::rgb(24, 34, 54))
            .border_width(3.0)
            .border_color(Rgba::rgb(37, 137, 255))
            .outline_width(2.0)
            .outline_offset(3.0)
            .outline_color(Rgba::rgb(250, 204, 21))
            .overflow_x(Overflow::Clip)
            .overflow_y(Overflow::Clip)
            .box_shadows(Some(&BoxShadows::new([
                BoxShadow::new(4.0, 4.0, 4.0, Rgba::new(0, 0, 0, 180)),
                BoxShadow::new(2.0, 2.0, 3.0, Rgba::new(56, 189, 248, 120)).inset(),
            ])))
            .border_shape(Some(&BoxShapeRes(shape)));
        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(100.0))
            .height(Length::points(96.0));
        tx.edit::<Visual>(child).background(Rgba::rgb(180, 50, 120));
        tx.set_children(card, &[child]);

        let grad_hex = tx.create();
        tx.edit::<Layout>(grad_hex)
            .position(Position::Absolute)
            .inset_left(Length::points(136.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(88.0))
            .height(Length::points(88.0));
        tx.edit::<Visual>(grad_hex)
            .background_fill(Some(&BackgroundFillRes(BackgroundFill::linear(
                45.0,
                [
                    GradientStop::new(0.0, ColorRgba::rgb(255, 80, 80)),
                    GradientStop::new(1.0, ColorRgba::rgb(80, 120, 255)),
                ],
            ))))
            .border_shape(Some(&BoxShapeRes(hex)));

        tx.set_children(NodeId::ROOT, &[card, grad_hex]);
        tx.commit_into(&mut changes);
    }

    backend.commit(&store, &changes).expect("commit");
    super::tests::assert_scene_matches_fresh_display_list(
        &mut backend,
        &store,
        240,
        140,
        "border_shape_oracle_parity",
    );
}

#[test]
fn border_shape_clip_path_and_display_contents_oracle_matches_retained_scene_pixels() {
    use nativeview_tables::shape::{pct, px, BoxShape, BoxShapeRes, ShapeCmd};
    use nativeview_tables::tables::{BoxShadow, BoxShadows};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 320.0, height: 160.0, scale_factor: 1.0 });
    let circle = BoxShape::circle(pct(50.0), pct(50.0), px(40.0));
    let triangle = BoxShape::path([
        ShapeCmd::MoveTo(px(0.0), pct(100.0)),
        ShapeCmd::LineTo(pct(50.0), px(0.0)),
        ShapeCmd::LineTo(pct(100.0), pct(100.0)),
        ShapeCmd::Close,
    ]);
    let abs = |tx: &mut nativeview_store::Transaction<'_>, x: f32, y: f32, w: f32, h: f32| {
        let id = tx.create();
        tx.edit::<Layout>(id)
            .position(Position::Absolute)
            .inset_left(Length::points(x))
            .inset_top(Length::points(y))
            .width(Length::points(w))
            .height(Length::points(h));
        id
    };
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(160.0))
            .position(Position::Relative);
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(12, 16, 28));

        // overflow: clip + border_shape + clip-path on one node, with a child to clip.
        let combo = abs(&mut tx, 10.0, 10.0, 80.0, 80.0);
        tx.edit::<Visual>(combo)
            .background(Rgba::rgb(20, 40, 200))
            .border_width(4.0)
            .border_color(Rgba::WHITE)
            .overflow_x(Overflow::Clip)
            .overflow_y(Overflow::Clip)
            .clip_path(Some(&BoxShapeRes(BoxShape::inset(0.0, 30.0, 0.0, 0.0, 0.0))))
            .border_shape(Some(&BoxShapeRes(circle.clone())));
        let child = tx.create();
        tx.edit::<Layout>(child).width(Length::points(80.0)).height(Length::points(80.0));
        tx.edit::<Visual>(child).background(Rgba::rgb(236, 72, 153));
        tx.set_children(combo, &[child]);

        // Transformed clip-path scope inside an overflow clip, with a fixed descendant that
        // escapes the clip (clip-path pushed before the scope's clip transition).
        let clipper = abs(&mut tx, 100.0, 10.0, 100.0, 100.0);
        tx.edit::<Visual>(clipper).overflow_x(Overflow::Clip).overflow_y(Overflow::Clip);
        let clipped = tx.create();
        tx.edit::<Layout>(clipped).width(Length::points(90.0)).height(Length::points(90.0));
        tx.edit::<Transform>(clipped).translate_x(6.0).translate_y(4.0);
        tx.edit::<Visual>(clipped)
            .background(Rgba::rgb(60, 200, 120))
            .clip_path(Some(&BoxShapeRes(BoxShape::circle(pct(50.0), pct(50.0), pct(50.0)))))
            .border_shape(Some(&BoxShapeRes(BoxShape::rect(12.0))));
        let escaping = tx.create();
        tx.edit::<Layout>(escaping)
            .position(Position::Fixed)
            .inset_left(Length::points(180.0))
            .inset_top(Length::points(100.0))
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(escaping).background(Rgba::rgb(250, 204, 21));
        tx.set_children(clipped, &[escaping]);
        tx.set_children(clipper, &[clipped]);

        // `display: contents` ignores its border_shape; its child still paints.
        let contents = tx.create();
        tx.edit::<Layout>(contents).display(Display::Contents);
        tx.edit::<Visual>(contents)
            .background(Rgba::rgb(255, 0, 0))
            .border_width(3.0)
            .border_color(Rgba::WHITE)
            .overflow_x(Overflow::Clip)
            .overflow_y(Overflow::Clip)
            .border_shape(Some(&BoxShapeRes(circle)));
        let inner = abs(&mut tx, 220.0, 10.0, 40.0, 40.0);
        tx.edit::<Visual>(inner).background(Rgba::rgb(80, 140, 250));
        tx.set_children(contents, &[inner]);

        // `BoxShape::Path` with outer and inset spread shadows and an outline.
        let path_box = abs(&mut tx, 230.0, 70.0, 70.0, 70.0);
        tx.edit::<Visual>(path_box)
            .background(Rgba::rgb(30, 30, 36))
            .border_width(2.0)
            .border_color(Rgba::WHITE)
            .outline_width(2.0)
            .outline_offset(3.0)
            .outline_color(Rgba::rgb(250, 204, 21))
            .box_shadows(Some(&BoxShadows::new([
                BoxShadow::new(2.0, 3.0, 2.0, Rgba::new(255, 0, 0, 200)).spread(4.0),
                BoxShadow::new(0.0, 0.0, 2.0, Rgba::rgb(0, 255, 0)).spread(6.0).inset(),
            ])))
            .border_shape(Some(&BoxShapeRes(triangle)));

        tx.set_children(NodeId::ROOT, &[combo, clipper, contents, path_box]);
        tx.commit_into(&mut changes);
    }

    backend.commit(&store, &changes).expect("commit");
    super::tests::assert_scene_matches_fresh_display_list(
        &mut backend,
        &store,
        320,
        160,
        "border_shape_clip_path_contents_oracle_parity",
    );
}
