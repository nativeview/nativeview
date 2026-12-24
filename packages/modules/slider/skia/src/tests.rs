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

#[test]
fn slider_skia_fluid_capsule_expands_on_press_and_has_no_thumb() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let rest = tx.create();
    let pressed = tx.create();
    let vert = tx.create();
    let rtl = tx.create();

    tx.edit::<Slider>(rest)
        .value(50.0)
        .min(0.0)
        .max(100.0)
        .style(SliderStyle::Fluid)
        .tint(Some(Rgba::rgb(0, 180, 0)));

    tx.edit::<Slider>(pressed)
        .value(50.0)
        .min(0.0)
        .max(100.0)
        .style(SliderStyle::Fluid)
        .tint(Some(Rgba::rgb(0, 180, 0)));
    tx.edit::<Accessibility>(pressed).pressed(Some(AriaTriState::True));

    tx.edit::<Slider>(vert)
        .value(75.0)
        .min(0.0)
        .max(100.0)
        .vertical(true)
        .style(SliderStyle::Fluid)
        .tint(Some(Rgba::rgb(0, 120, 240)));

    tx.edit::<Slider>(rtl)
        .value(25.0)
        .min(0.0)
        .max(100.0)
        .style(SliderStyle::Fluid)
        .tint(Some(Rgba::rgb(0, 180, 0)));
    tx.edit::<Layout>(rtl).direction(Direction::Rtl);

    tx.set_children(NodeId::ROOT, &[rest, pressed, vert, rtl]);
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(160, 28, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(160, 28);

    // Rest fluid capsule (7px tall centered at y=14 -> y in 10.5..17.5):
    // no circular white thumb at x=80, and y=8 stays black (clear).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    // The first paint of a thread sets up its thread-local storage, which allocates on Linux.
    let _ = SliderSkiaSystem.paint(&store, rest, &target);
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    let (drew, allocs) =
        nativeview_test_support::count_allocs(|| SliderSkiaSystem.paint(&store, rest, &target));
    assert!(drew);
    assert_eq!(allocs, 0, "fluid slider paint must be 0-alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let left_fill = buf.get_rgb(30, 14).unwrap();
    let right_track = buf.get_rgb(130, 14).unwrap();
    let above_rest = buf.get_rgb(30, 8).unwrap();
    assert!(left_fill.1 > 160 && left_fill.0 < 30, "fluid active fill green: {left_fill:?}");
    assert!(right_track.0 > 180 && right_track.1 > 180, "fluid inactive track gray: {right_track:?}");
    assert_eq!(above_rest, (0, 0, 0), "rest fluid capsule (7px) must not reach y=8: {above_rest:?}");
    // No white thumb at center (x=80, y=6 is outside 7px capsule).
    assert_eq!(buf.get_rgb(80, 6).unwrap(), (0, 0, 0), "thumbless fluid slider has no thumb at y=6");

    // Pressed fluid capsule (14px tall centered at y=14 -> y in 7..21): y=9 is now green active fill.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    let (drew_p, allocs_p) =
        nativeview_test_support::count_allocs(|| SliderSkiaSystem.paint(&store, pressed, &target));
    assert!(drew_p);
    assert_eq!(allocs_p, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let expanded_px = buf.get_rgb(30, 9).unwrap();
    assert!(
        expanded_px.1 > 160 && expanded_px.0 < 30,
        "pressed fluid capsule (14px) expands to y=9: {expanded_px:?}"
    );

    // RTL fluid slider at 25%: active green fill on right (x=140), inactive track on left (x=30).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    assert!(SliderSkiaSystem.paint(&store, rtl, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(buf.get_rgb(140, 14).unwrap().1 > 160, "RTL fluid fill on right");
    assert!(buf.get_rgb(30, 14).unwrap().0 > 180, "RTL fluid track on left");

    // Dark mode fluid slider uses dark track color instead of light gray.
    surf.canvas().clear(Color::BLACK);
    let dark_target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE)
        .with_dark_color_scheme(true);
    assert!(SliderSkiaSystem.paint(&store, rest, &dark_target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let dark_track = buf.get_rgb(130, 14).unwrap();
    assert!(dark_track.0 < 80 && dark_track.2 > 60, "dark mode fluid track: {dark_track:?}");

    // Vertical fluid slider at 75%: blue fill on bottom (y=120), inactive track on top (y=15).
    let mut vsurf = CpuSkiaSurface::new_with_scale(28, 160, 1.0).expect("vertical surface");
    let mut vbuf = PixelBuffer::new(28, 160);
    vsurf.canvas().clear(Color::BLACK);
    let vtarget = PluginCanvas::new(vsurf.canvas(), 28.0, 160.0, Rgba::WHITE);
    let (drew_v, allocs_v) =
        nativeview_test_support::count_allocs(|| SliderSkiaSystem.paint(&store, vert, &vtarget));
    assert!(drew_v);
    assert_eq!(allocs_v, 0);
    vsurf.copy_to_pixel_buffer(&mut vbuf).expect("readback");
    assert!(vbuf.get_rgb(14, 120).unwrap().2 > 200, "vertical fluid fill blue on bottom");
    assert!(vbuf.get_rgb(14, 15).unwrap().0 > 180, "vertical fluid track gray on top");
}

#[test]
fn slider_skia_bidirectional_neutral_fill_and_ticks_zero_alloc() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let fluid_neutral = tx.create();
    let default_neutral = tx.create();
    let fluid_ticks = tx.create();

    // Bidirectional fluid slider: range [-100, 100], neutral=0 (50%), value=-50 (25%).
    // Active fill must cover [25%, 50%] (x=40..80), while [0..25%] (x=15) and [50..100%] (x=130) stay track.
    tx.edit::<Slider>(fluid_neutral)
        .value(-50.0)
        .min(-100.0)
        .max(100.0)
        .neutral_value(Some(0.0))
        .style(SliderStyle::Fluid)
        .tint(Some(Rgba::rgb(0, 180, 0)));

    // Bidirectional default slider: range [-100, 100], neutral=0 (50%), value=50 (75%).
    tx.edit::<Slider>(default_neutral)
        .value(50.0)
        .min(-100.0)
        .max(100.0)
        .neutral_value(Some(0.0))
        .tick_count(5)
        .tint(Some(Rgba::rgb(0, 180, 0)));

    // Fluid slider with 5 ticks at 50%.
    tx.edit::<Slider>(fluid_ticks)
        .value(50.0)
        .min(0.0)
        .max(100.0)
        .tick_count(5)
        .style(SliderStyle::Fluid)
        .tint(Some(Rgba::rgb(0, 180, 0)));

    tx.set_children(NodeId::ROOT, &[fluid_neutral, default_neutral, fluid_ticks]);
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(160, 28, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(160, 28);

    // Fluid bidirectional fill.
    // The first paint of a thread sets up its thread-local storage, which allocates on Linux.
    let _ = SliderSkiaSystem.paint(
        &store,
        fluid_neutral,
        &PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE),
    );
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    let (drew, allocs) = nativeview_test_support::count_allocs(|| {
        SliderSkiaSystem.paint(&store, fluid_neutral, &target)
    });
    assert!(drew);
    assert_eq!(allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let before_val = buf.get_rgb(15, 14).unwrap();
    let active_mid = buf.get_rgb(60, 14).unwrap();
    let after_neutral = buf.get_rgb(130, 14).unwrap();
    let neutral_mark = buf.get_rgb(80, 14).unwrap();
    assert!(before_val.0 > 180 && before_val.1 > 180, "below value stays inactive: {before_val:?}");
    assert!(active_mid.1 > 160 && active_mid.0 < 30, "between value and neutral is active: {active_mid:?}");
    assert!(after_neutral.0 > 180 && after_neutral.1 > 180, "above neutral stays inactive: {after_neutral:?}");
    assert!(
        neutral_mark != after_neutral && neutral_mark != active_mid,
        "neutral anchor marker visible at x=80: {neutral_mark:?}"
    );

    // Default bidirectional fill + ticks (0-alloc).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    let (drew_d, allocs_d) = nativeview_test_support::count_allocs(|| {
        SliderSkiaSystem.paint(&store, default_neutral, &target)
    });
    assert!(drew_d);
    assert_eq!(allocs_d, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let left_inactive = buf.get_rgb(30, 14).unwrap();
    let right_active = buf.get_rgb(98, 14).unwrap();
    assert!(left_inactive.0 > 180 && left_inactive.1 > 180, "default neutral left stays inactive: {left_inactive:?}");
    assert!(right_active.1 > 140 && right_active.0 < 60, "default neutral right active: {right_active:?}");

    // Fluid ticks (0-alloc) draw visible dots on inactive side (tick 3 at 75% -> x ~ 118).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    let (drew_t, allocs_t) = nativeview_test_support::count_allocs(|| {
        SliderSkiaSystem.paint(&store, fluid_ticks, &target)
    });
    assert!(drew_t);
    assert_eq!(allocs_t, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let plain_track = buf.get_rgb(100, 14).unwrap();
    let tick_dot = buf.get_rgb(118, 14).unwrap();
    assert!(
        tick_dot.0 < plain_track.0 - 20,
        "tick dot at 75% darker than inactive track: dot={tick_dot:?} track={plain_track:?}"
    );

    // Huge tick_count is capped to `slider_max_rendered_ticks()` (128) and stays 0-alloc.
    let mut tx2 = store.tx();
    let many_ticks_fluid = tx2.create();
    let many_ticks_default = tx2.create();
    tx2.edit::<Slider>(many_ticks_fluid)
        .value(50.0)
        .tick_count(u16::MAX)
        .style(SliderStyle::Fluid);
    tx2.edit::<Slider>(many_ticks_default)
        .value(50.0)
        .tick_count(u16::MAX);
    tx2.set_children(
        NodeId::ROOT,
        &[fluid_neutral, default_neutral, fluid_ticks, many_ticks_fluid, many_ticks_default],
    );
    tx2.commit_into(&mut ChangeSet::default());

    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    let (drew_mf, allocs_mf) = nativeview_test_support::count_allocs(|| {
        SliderSkiaSystem.paint(&store, many_ticks_fluid, &target)
    });
    assert!(drew_mf);
    assert_eq!(allocs_mf, 0);

    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
    let (drew_md, allocs_md) = nativeview_test_support::count_allocs(|| {
        SliderSkiaSystem.paint(&store, many_ticks_default, &target)
    });
    assert!(drew_md);
    assert_eq!(allocs_md, 0);
}
