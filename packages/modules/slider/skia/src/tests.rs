use super::*;
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer};
use nativeview_store::{ChangeSet, Length};
use nativeview_tables::tables::{Direction, Display, Layout};

nativeview_test_support::install_counting_allocator!();

#[test]
fn slider_skia_paints_horizontal_vertical_zero_alloc_and_defers_on_children() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let horiz = tx.create();
    let vert = tx.create();
    let with_children = tx.create();
    let child = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();

    tx.edit::<Slider>(horiz)
        .value(50.0)
        .min(0.0)
        .max(100.0)
        .tint(Some(Rgba::rgb(0, 180, 0)));

    tx.edit::<Slider>(vert)
        .value(75.0)
        .min(0.0)
        .max(100.0)
        .vertical(true)
        .tint(Some(Rgba::rgb(0, 120, 240)));

    tx.edit::<Slider>(with_children).value(50.0);
    tx.set_children(with_children, &[child]);

    tx.edit::<Slider>(with_hidden)
        .value(50.0)
        .tint(Some(Rgba::rgb(0, 180, 0)));
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.set_children(NodeId::ROOT, &[horiz, vert, with_children, with_hidden]);
    tx.commit_into(&mut ChangeSet::default());

    let watched = SliderSkiaSystem.watched_slots();
    assert!(watched.contains(Visual::slot()));
    assert!(watched.contains(Interaction::slot()));
    assert!(watched.contains(Layout::slot()));
    assert!(SliderSkiaSystem.invalidates_on_children());

    // Defer on visual children (0 alloc).
    let mut surf = CpuSkiaSurface::new_with_scale(160, 28, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(160, 28);
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    let (drew_parent, parent_allocs) = nativeview_test_support::count_allocs(|| {
        SliderSkiaSystem.paint(&store, with_children, &target)
    });
    assert!(!drew_parent, "must defer to visual children");
    assert_eq!(parent_allocs, 0);

    // Horizontal slider at 50%: green active fill on left, white thumb centered at x=80, gray track on right.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    let (drew_h, h_allocs) =
        nativeview_test_support::count_allocs(|| SliderSkiaSystem.paint(&store, horiz, &target));
    assert!(drew_h);
    assert_eq!(h_allocs, 0, "SliderSkiaSystem::paint must be 0-alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let left_fill = buf.get_rgb(30, 14).expect("left fill");
    let thumb_center = buf.get_rgb(80, 14).expect("thumb center");
    let right_track = buf.get_rgb(130, 14).expect("right track");
    assert!(left_fill.1 > 160 && left_fill.0 < 30, "active fill green on left: {left_fill:?}");
    assert!(
        thumb_center.0 > 240 && thumb_center.1 > 240 && thumb_center.2 > 240,
        "white thumb centered at 50%: {thumb_center:?}"
    );
    assert!(
        right_track.0 > 180 && right_track.1 > 180 && right_track.2 > 180,
        "inactive gray track on right: {right_track:?}"
    );

    // Display::None child still paints.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    assert!(SliderSkiaSystem.paint(&store, with_hidden, &target));

    // Vertical slider at 75%: blue fill on bottom, white thumb near upper quarter (y ~ 45), gray track on top.
    let mut vsurf = CpuSkiaSurface::new_with_scale(28, 160, 1.0).expect("vertical surface");
    let mut vbuf = PixelBuffer::new(28, 160);
    vsurf.canvas().clear(Color::BLACK);
    let vtarget = PluginCanvas::new(vsurf.canvas(), 28.0, 160.0, Rgba::WHITE);
    let (drew_v, v_allocs) =
        nativeview_test_support::count_allocs(|| SliderSkiaSystem.paint(&store, vert, &vtarget));
    assert!(drew_v);
    assert_eq!(v_allocs, 0);
    vsurf.copy_to_pixel_buffer(&mut vbuf).expect("readback");
    let bottom_fill = vbuf.get_rgb(14, 130).expect("bottom fill");
    let thumb_px = vbuf.get_rgb(14, 45).expect("vertical thumb");
    let top_track = vbuf.get_rgb(14, 15).expect("top track");
    assert!(bottom_fill.2 > 200 && bottom_fill.0 < 30, "vertical active fill blue: {bottom_fill:?}");
    assert!(
        thumb_px.0 > 240 && thumb_px.1 > 240 && thumb_px.2 > 240,
        "vertical thumb white at 75%: {thumb_px:?}"
    );
    assert!(
        top_track.0 > 180 && top_track.1 > 180 && top_track.2 > 180,
        "vertical inactive track at top: {top_track:?}"
    );
}

#[test]
fn slider_skia_respects_padding_border_explicit_bg_and_single_opacity() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let core_dis = tx.create();
    let explicit_op = tx.create();
    let explicit_bg = tx.create();
    let padded = tx.create();

    tx.edit::<Slider>(core_dis)
        .value(50.0)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Interaction>(core_dis).disabled(true);

    tx.edit::<Slider>(explicit_op)
        .value(50.0)
        .disabled(true)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Visual>(explicit_op).opacity(0.6);

    tx.edit::<Slider>(explicit_bg)
        .value(50.0)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Visual>(explicit_bg).background(Rgba::rgb(40, 40, 40));

    tx.edit::<Slider>(padded)
        .value(50.0)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Layout>(padded)
        .padding_left(Length::points(12.0))
        .padding_right(Length::points(12.0))
        .padding_top(Length::points(4.0))
        .padding_bottom(Length::points(4.0));
    tx.edit::<Visual>(padded).border_width(2.0);

    tx.set_children(NodeId::ROOT, &[core_dis, explicit_op, explicit_bg, padded]);
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(160, 28, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(160, 28);

    // Core Interaction::disabled dims active fill to ~50% when Visual::opacity is unset.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    assert!(SliderSkiaSystem.paint(&store, core_dis, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let dis_px = buf.get_rgb(30, 14).expect("dis");
    assert!(dis_px.1 > 80 && dis_px.1 < 125, "core disabled dims ~50%: {dis_px:?}");

    // Explicit Visual::opacity prevents double-dimming.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    assert!(SliderSkiaSystem.paint(&store, explicit_op, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let op_px = buf.get_rgb(30, 14).expect("op");
    assert!(op_px.1 > 180, "explicit Visual::opacity must not double-dim: {op_px:?}");

    // Explicit Visual::background still keeps inactive track rail visible behind the thumb.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    assert!(SliderSkiaSystem.paint(&store, explicit_bg, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let bg_track = buf.get_rgb(130, 14).unwrap();
    assert!(
        bg_track.0 > 180 && bg_track.1 > 180 && bg_track.2 > 180,
        "inactive track must still paint when Visual::background is set: {bg_track:?}"
    );
    assert!(buf.get_rgb(30, 14).unwrap().1 > 180, "active fill still paints");

    // Inset by explicit Layout padding + Visual::border_width leaves outer margin untouched.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    let (drew_pad, pad_allocs) =
        nativeview_test_support::count_allocs(|| SliderSkiaSystem.paint(&store, padded, &target));
    assert!(drew_pad);
    assert_eq!(pad_allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(buf.get_rgb(4, 14).unwrap(), (0, 0, 0), "padding+border margin untouched");
    assert!(buf.get_rgb(30, 14).unwrap().1 > 180, "inner active fill painted");
}

#[test]
fn slider_skia_mirrors_rtl_zero_stub_at_extremes_tiny_bounds_and_zero_alloc_disabled_layer() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let rtl_25 = tx.create();
    let at_zero = tx.create();
    let at_max = tx.create();
    let disabled_mid = tx.create();

    tx.edit::<Slider>(rtl_25)
        .value(25.0)
        .min(0.0)
        .max(100.0)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Layout>(rtl_25).direction(Direction::Rtl);

    tx.edit::<Slider>(at_zero)
        .value(0.0)
        .min(0.0)
        .max(100.0)
        .tint(Some(Rgba::rgb(0, 200, 0)));

    tx.edit::<Slider>(at_max)
        .value(100.0)
        .min(0.0)
        .max(100.0)
        .tint(Some(Rgba::rgb(0, 200, 0)));

    tx.edit::<Slider>(disabled_mid)
        .value(50.0)
        .disabled(true)
        .tint(Some(Rgba::rgb(0, 200, 0)));

    tx.set_children(NodeId::ROOT, &[rtl_25, at_zero, at_max, disabled_mid]);
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(160, 28, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(160, 28);

    // RTL at 25%: thumb is near right (~115), green active fill is on right (~135), inactive gray is on left (~35).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    assert!(SliderSkiaSystem.paint(&store, rtl_25, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let rtl_right_fill = buf.get_rgb(135, 14).unwrap();
    let rtl_left_track = buf.get_rgb(35, 14).unwrap();
    assert!(rtl_right_fill.1 > 160 && rtl_right_fill.0 < 30, "RTL active fill on right: {rtl_right_fill:?}");
    assert!(
        rtl_left_track.0 > 180 && rtl_left_track.1 > 180 && rtl_left_track.2 > 180,
        "RTL inactive rail on left: {rtl_left_track:?}"
    );

    // At 0% and 100%, active/inactive rails start/end at thumb centers so no rail stub bleeds behind
    // or past the circular thumb (inside the white thumb at x=3 / x=157, pixels stay pure neutral).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    assert!(SliderSkiaSystem.paint(&store, at_zero, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let zero_thumb = buf.get_rgb(5, 14).unwrap();
    assert_eq!(zero_thumb, (255, 255, 255), "thumb at 0% must be clean white with zero green rail stub");
    assert_eq!(buf.get_rgb(5, 2).unwrap(), (0, 0, 0), "outside thumb above left edge stays clear");

    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    assert!(SliderSkiaSystem.paint(&store, at_max, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let max_thumb = buf.get_rgb(155, 14).unwrap();
    assert_eq!(max_thumb, (255, 255, 255), "thumb at 100% must be clean white with zero inactive rail stub");
    assert_eq!(buf.get_rgb(155, 2).unwrap(), (0, 0, 0), "outside thumb above right edge stays clear");

    // Disabled save_layer_alpha_f stays 0-alloc and isolates thumb over rail cleanly.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    let (drew, allocs) = nativeview_test_support::count_allocs(|| {
        SliderSkiaSystem.paint(&store, disabled_mid, &target)
    });
    assert!(drew);
    assert_eq!(allocs, 0, "disabled save_layer_alpha_f must be 0-alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let dis_thumb = buf.get_rgb(80, 14).unwrap();
    assert!(
        dis_thumb.0 > 100 && dis_thumb.0 < 145 && dis_thumb.1 > 100 && dis_thumb.1 < 145,
        "disabled thumb uniformly ~50% white without rail bleed: {dis_thumb:?}"
    );

    // Tiny 1x1 canvas stays within bounds without overflowing thumb radius.
    let mut tiny_surf = CpuSkiaSurface::new_with_scale(1, 1, 1.0).expect("tiny surface");
    let tiny_target = PluginCanvas::new(tiny_surf.canvas(), 1.0, 1.0, Rgba::WHITE);
    assert!(SliderSkiaSystem.paint(&store, at_max, &tiny_target));
}
