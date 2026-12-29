//! Skia backend overlay scrollbar tests: `Scrollbars::Never` hides thumbs identically in both
//! `CompositorScene` and the DisplayList oracle, and dragging a thumb via `resolve_mouse` moves
//! the scroll offset and updates retained compositor pixels immediately.

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, InteractionEvent, NodeId, ScrollEvent, SurfaceId,
    TimestampUs, NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_layout::PointerOutcomeFlags;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{
    FlexDirection, Interaction, Layout, Overflow, Position, Scroll, ScrollAxes, Scrollbars, Transform, Visual,
    register_core_tables,
};

fn build_scroll_fixture(scrollbars: Scrollbars) -> (NodeStore, SkiaBackend, NodeId, NodeId) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroll, top) = {
        let mut tx = store.tx();
        let scroll = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        tx.edit::<Layout>(scroll)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(scroll).background(Rgba::rgb(255, 255, 255));
        tx.edit::<Scroll>(scroll)
            .axes(ScrollAxes::Vertical)
            .scrollbars(scrollbars)
            .listen(ScrollEvent::Scroll);

        let top = tx.create();
        tx.edit::<Layout>(top)
            .width(Length::points(200.0))
            .height(Length::points(200.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(top).background(Rgba::rgb(240, 240, 240));
        tx.edit::<Interaction>(top).listen(InteractionEvent::Press);

        let bottom = tx.create();
        tx.edit::<Layout>(bottom)
            .width(Length::points(200.0))
            .height(Length::points(200.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(bottom).background(Rgba::rgb(20, 80, 220));

        tx.set_children(scroll, &[top, bottom]);
        tx.set_children(NodeId::ROOT, &[scroll]);
        tx.commit_into(&mut changes);
        (scroll, top)
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 200.0,
            height: 100.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("initial commit");
    (store, backend, scroll, top)
}

fn pixel_at(buf: &PixelBuffer, x: u32, y: u32) -> [u8; 3] {
    let px = buf.pixels()[(y * buf.width() + x) as usize];
    [((px >> 16) & 0xff) as u8, ((px >> 8) & 0xff) as u8, (px & 0xff) as u8]
}

#[test]
fn scrollbars_never_hides_thumb_in_compositor_and_toggles_cleanly() {
    let (mut store, mut backend, scroll, _) = build_scroll_fixture(Scrollbars::Auto);
    let ops_auto = backend.materialize_display_list().ops.len();
    let mut buf_auto = PixelBuffer::new(200, 100);
    backend.rasterize(&mut buf_auto, ColorRgba::WHITE);
    let thumb_px_auto = pixel_at(&buf_auto, 194, 12);
    let bg_px_auto = pixel_at(&buf_auto, 50, 12);
    assert_ne!(thumb_px_auto, bg_px_auto, "Auto scrollbar must paint overlay thumb");

    // Toggle to `Scrollbars::Never`: thumb op and pixels must disappear.
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroll).scrollbars(Scrollbars::Never);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("toggle Never");

    let ops_never = backend.materialize_display_list().ops.len();
    assert_eq!(ops_never + 1, ops_auto, "Scrollbars::Never must remove the overlay thumb paint op");

    let mut buf_never = PixelBuffer::new(200, 100);
    backend.rasterize(&mut buf_never, ColorRgba::WHITE);
    assert_eq!(
        pixel_at(&buf_never, 194, 12),
        pixel_at(&buf_never, 50, 12),
        "Scrollbars::Never must hide overlay thumb in retained compositor"
    );

    // Toggle back to `Scrollbars::Auto`: thumb op and pixels return.
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroll).scrollbars(Scrollbars::Auto);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("toggle Auto");
    assert_eq!(backend.materialize_display_list().ops.len(), ops_auto);
}

#[test]
fn skia_thumb_drag_scrolls_and_updates_compositor_pixels_without_child_press() {
    let (store, mut backend, scroll, _) = build_scroll_fixture(Scrollbars::Auto);
    let mut out = EventBatchBuf::with_capacity(8, 32);

    let mut before = PixelBuffer::new(200, 100);
    backend.rasterize(&mut before, ColorRgba::WHITE);
    // At scroll_y=0, y=50 shows `top` (light gray 240,240,240).
    assert_eq!(pixel_at(&before, 50, 50)[0], 240);

    // Grab thumb at (194, 10) and drag down to bottom (y=200 -> clamped scroll_y = 300).
    let send_mouse = |backend: &mut SkiaBackend,
                      kind: InteractionEvent,
                      x: f32,
                      y: f32,
                      buttons: u16,
                      out: &mut EventBatchBuf| {
        let mut inp = EventBatchBuf::with_capacity(1, 0);
        inp.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(1_000), event: kind, x, y, pointer_id: 1, buttons, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
        let v = inp.as_validated();
        let ev = v.get(0).expect("mouse sample");
        backend.resolve_pointer(&store, &ev, out).expect("resolved")
    };
    let r_down = send_mouse(&mut backend, InteractionEvent::PointerDown, 194.0, 10.0, 1, &mut out);
    assert!(r_down.outcome.contains(PointerOutcomeFlags::CONSUMED));
    let r_move = send_mouse(&mut backend, InteractionEvent::PointerMove, 194.0, 200.0, 1, &mut out);
    assert!(r_move.outcome.contains(PointerOutcomeFlags::CONSUMED) && r_move.scrolled);
    assert!((backend.scroll_offset(scroll).1 - 300.0).abs() < 0.5);
    let r_up = send_mouse(&mut backend, InteractionEvent::PointerUp, 194.0, 200.0, 0, &mut out);
    assert!(r_up.outcome.contains(PointerOutcomeFlags::CONSUMED));

    // No Press emitted to child; Scroll event emitted to container.
    assert!(out.as_validated().iter().all(|e| e.interaction() != Some(InteractionEvent::Press)));
    assert!(out.as_validated().iter().any(|e| e.scroll_event() == Some(ScrollEvent::Scroll) && e.node() == scroll));

    // Retained compositor synced immediately: y=50 now shows `bottom` (blue 20,80,220).
    let mut after = PixelBuffer::new(200, 100);
    backend.rasterize(&mut after, ColorRgba::WHITE);
    assert_eq!(pixel_at(&after, 50, 50), [20, 80, 220]);
}

#[test]
fn overlay_thumb_follows_promoted_content_before_a_higher_sibling() {
    use nativeview_compositor::{SdfBatchSink, replay_scene_into};
    use nativeview_test_support::measure_allocs;

    let (mut store, mut backend, scroll, content) = build_scroll_fixture(Scrollbars::Auto);
    let mut pixels = PixelBuffer::new(200, 100);
    backend.rasterize(&mut pixels, ColorRgba::WHITE);
    let thumb = pixel_at(&pixels, 194, 12);
    assert_ne!(thumb, [240; 3]);

    let mut changes = ChangeSet::default();
    let mut sink = SdfBatchSink::with_capacity(8);
    for stage in 0..5 {
        let mut tx = store.tx();
        match stage {
            0 => { tx.edit::<Layout>(content).position(Position::Relative); }
            1 => { tx.edit::<Transform>(content).translate_x(2.0); }
            2 => { tx.edit::<Visual>(content).z_index(Some(10)); }
            3 => {
                let overlay = tx.create();
                tx.edit::<Layout>(overlay)
                    .position(Position::Absolute)
                    .inset_top(Length::points(0.0))
                    .inset_left(Length::points(0.0))
                    .width(Length::points(200.0))
                    .height(Length::points(16.0));
                tx.edit::<Visual>(overlay).z_index(Some(11)).background(Rgba::rgb(10, 20, 30));
                tx.set_children(NodeId::ROOT, &[scroll, overlay]);
            }
            // A composite-only resort moves the row and its thumb past the sibling.
            _ => { tx.edit::<Visual>(content).z_index(Some(12)); }
        }
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).unwrap();
        backend.rasterize(&mut pixels, ColorRgba::WHITE);
        assert_eq!(pixel_at(&pixels, 194, 12), if stage == 3 { [10, 20, 30] } else { thumb }, "stage {stage}");
        assert_eq!(pixel_at(&pixels, 194, 18), thumb, "stage {stage}");

        sink.clear();
        let (_, allocs) = measure_allocs(|| replay_scene_into(backend.scene(), &mut sink));
        assert_eq!((allocs.allocs, allocs.bytes), (0, 0));
        let quads = sink.instances();
        let bar = quads.iter().position(|q| q.bounds[2] < 10.0).unwrap();
        assert_eq!(bar, if stage == 4 { 3 } else { 2 }, "stage {stage}: {quads:?}");
        assert_eq!(quads.len(), if stage < 3 { 3 } else { 4 });
    }
}

#[test]
fn overlay_thumb_nested_scrollers_unwind_to_their_own_clip() {
    use nativeview_compositor::{SdfBatchSink, replay_scene_into};

    let (mut store, mut backend, outer, inner) = build_scroll_fixture(Scrollbars::Auto);
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Scroll>(inner).axes(ScrollAxes::Vertical);
    let content = tx.create();
    tx.edit::<Layout>(content)
        .width(Length::points(200.0))
        .height(Length::points(400.0))
        .flex_shrink(0.0)
        .position(Position::Relative);
    tx.edit::<Transform>(content).translate_x(2.0);
    tx.edit::<Visual>(content).background(Rgba::rgb(240, 240, 240)).z_index(Some(10));
    tx.set_children(inner, &[content]);
    let clip = tx.create();
    tx.edit::<Layout>(clip)
        .width(Length::points(200.0))
        .height(Length::points(20.0));
    tx.edit::<Visual>(clip).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden);
    tx.edit::<Layout>(outer).flex_shrink(0.0);
    tx.set_children(clip, &[outer]);
    tx.set_children(NodeId::ROOT, &[clip]);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).unwrap();

    let mut sink = SdfBatchSink::with_capacity(8);
    replay_scene_into(backend.scene(), &mut sink);
    let [_, _, row, inner_bar, outer_bar] = sink.instances() else {
        panic!("unexpected quads: {:?}", sink.instances());
    };
    assert_eq!(row.bounds, [2.0, 0.0, 200.0, 400.0]);
    assert!(inner_bar.bounds[3] > outer_bar.bounds[3]);
    assert_eq!(inner_bar.bounds[0], outer_bar.bounds[0]);
    assert_eq!(inner_bar.clip_rect, [0.0, 0.0, 200.0, 20.0]);
    assert_eq!(outer_bar.clip_rect, inner_bar.clip_rect);
    // A subtree capture keeps enclosing clips, but emits only the inner thumb.
    sink.clear();
    nativeview_compositor::replay_scene_into_filtered(
        backend.scene(),
        nativeview_engine::LayoutRect { x: 0.0, y: 0.0, width: 200.0, height: 100.0 },
        nativeview_compositor::ReplayFilter::subtree(inner, &[]),
        &mut sink,
    );
    let [_, row, bar] = sink.instances() else {
        panic!("unexpected capture: {:?}", sink.instances());
    };
    assert_eq!(row.bounds[0], 2.0);
    assert_eq!(bar.clip_rect[3], 20.0);
    assert!(bar.bounds[2] < 10.0);
    let mut pixels = PixelBuffer::new(200, 100);
    backend.rasterize(&mut pixels, ColorRgba::BLACK);
    let both = pixel_at(&pixels, 194, 12);
    assert_eq!(pixel_at(&pixels, 194, 21), [0; 3]);
    let mut tx = store.tx();
    tx.edit::<Scroll>(inner).scrollbars(Scrollbars::Never);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).unwrap();
    backend.rasterize(&mut pixels, ColorRgba::BLACK);
    let one = pixel_at(&pixels, 194, 12);
    assert!(both[0] < one[0] && one[0] < 240, "both {both:?}, outer {one:?}");
    assert_eq!(pixel_at(&pixels, 194, 21), [0; 3]);
}

#[test]
fn overlay_thumb_ignores_escaping_and_unpainted_descendants() {
    use nativeview_compositor::{SdfBatchSink, replay_scene_into};

    let (mut store, mut backend, scroll, row) = build_scroll_fixture(Scrollbars::Auto);
    let mut changes = ChangeSet::default();
    let mut pixels = PixelBuffer::new(200, 100);
    let mut sink = SdfBatchSink::with_capacity(8);
    let mut tx = store.tx();
    let header = tx.create();
    tx.edit::<Layout>(scroll).position(Position::Static);
    tx.edit::<Layout>(header).position(Position::Absolute)
        .inset_top(Length::points(0.0)).inset_left(Length::points(0.0))
        .width(Length::points(200.0)).height(Length::points(16.0));
    tx.edit::<Visual>(header).z_index(Some(50)).background(Rgba::rgb(10, 20, 30));
    tx.edit::<Layout>(row).width(Length::points(20.0));
    tx.edit::<Visual>(row).z_index(Some(100));
    tx.set_children(NodeId::ROOT, &[scroll, header]);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).unwrap();
    for (position, opacity, above) in [
        (Position::Fixed, 1.0, false),
        (Position::Absolute, 1.0, false),
        (Position::Relative, 0.0, false),
        (Position::Relative, 0.5, true),
        (Position::Relative, 0.0, false),
    ] {
        let mut tx = store.tx();
        tx.edit::<Layout>(row).position(position);
        tx.edit::<Visual>(row).opacity(opacity);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).unwrap();
        backend.rasterize(&mut pixels, ColorRgba::WHITE);
        assert_eq!(pixel_at(&pixels, 194, 12) != [10, 20, 30], above, "{position:?} opacity {opacity}");
        sink.clear();
        replay_scene_into(backend.scene(), &mut sink);
        let quads = sink.instances();
        let bar = quads.iter().position(|q| q.bounds[2] == 6.0).unwrap();
        let header = quads.iter().position(|q| q.bounds[3] == 16.0).unwrap();
        assert_eq!(bar > header, above, "{position:?} opacity {opacity}: {quads:?}");
    }
}
