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
    FlexDirection, Interaction, Layout, Scroll, ScrollAxes, Scrollbars, Visual,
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
        inp.push_pointer_raw(
            SurfaceId::ROOT,
            TimestampUs(1_000),
            kind,
            x,
            y,
            1,
            buttons,
            NV_POINTER_TYPE_MOUSE,
            EventFlags::EMPTY,
        );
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
