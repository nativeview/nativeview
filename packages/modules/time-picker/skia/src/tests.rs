use std::hint::black_box;

use nativeview_abi::{ColorRgba, EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length};
use nativeview_tables::tables::{ColorSchemeHint, Display, Layout, TextContent};
use nativeview_time_picker::{TIME_NONE, TimePickerValue, pack_time, time_picker_event_value};

use super::*;

nativeview_test_support::install_counting_allocator!();

#[test]
fn time_picker_skia_paints_ltr_rtl_disabled_dark_zero_alloc_and_defers_on_children() {
    let (_, probe) = nativeview_test_support::count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control");

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let ltr = tx.create();
    let rtl = tx.create();
    let disabled_node = tx.create();
    let with_child = tx.create();
    let child = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();

    TimePickerValue {
        value: TIME_NONE,
        min: TIME_NONE,
        max: TIME_NONE,
        step_seconds: 60,
        use_24h: true,
        disabled: false,
        placeholder: String::new(),
        label: "LTR".to_owned(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, ltr);

    TimePickerValue {
        value: TIME_NONE,
        min: TIME_NONE,
        max: TIME_NONE,
        step_seconds: 60,
        use_24h: true,
        disabled: false,
        placeholder: String::new(),
        label: "RTL".to_owned(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, rtl);
    tx.edit::<Layout>(rtl).direction(Direction::Rtl);

    TimePickerValue {
        value: TIME_NONE,
        min: TIME_NONE,
        max: TIME_NONE,
        step_seconds: 60,
        use_24h: true,
        disabled: true,
        placeholder: String::new(),
        label: String::new(),
        tint: Some(Rgba::rgb(0, 200, 0)),
    }
    .write(&mut tx, disabled_node);

    tx.edit::<TimePicker>(with_child).value(32_400);
    tx.set_children(with_child, &[child]);

    tx.edit::<TimePicker>(with_hidden).value(TIME_NONE);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.set_children(
        NodeId::ROOT,
        &[ltr, rtl, disabled_node, with_child, with_hidden],
    );
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(156, 36, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(156, 36);

    // Defer on visual children (0 alloc).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 156.0, 36.0, Rgba::WHITE);
    let (drew_child, allocs) = nativeview_test_support::count_allocs(|| {
        TimePickerSkiaSystem.paint(&store, with_child, &target)
    });
    assert!(!drew_child);
    assert_eq!(allocs, 0);

    // Display::None child still paints (0 alloc).
    let (drew_hid, allocs) = nativeview_test_support::count_allocs(|| {
        TimePickerSkiaSystem.paint(&store, with_hidden, &target)
    });
    assert!(drew_hid);
    assert_eq!(allocs, 0);

    let has_green_in = |buf: &PixelBuffer, xs: std::ops::Range<u32>| {
        (8..28).any(|y| {
            xs.clone().any(|x| {
                let (r, g, b) = buf.get_rgb(x, y).unwrap();
                g > r.saturating_add(40) && g > b.saturating_add(40)
            })
        })
    };

    // LTR: clock icon on trailing right edge, 0 alloc.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 156.0, 36.0, Rgba::WHITE);
    let (drew_ltr, ltr_allocs) =
        nativeview_test_support::count_allocs(|| TimePickerSkiaSystem.paint(&store, ltr, &target));
    assert!(drew_ltr);
    assert_eq!(ltr_allocs, 0, "TimePickerSkiaSystem::paint must be 0-alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(buf.get_rgb(0, 0).unwrap(), (0, 0, 0), "rounded corner clear");
    assert!(has_green_in(&buf, 126..148), "LTR clock glyph on trailing right edge");
    assert!(!has_green_in(&buf, 8..30), "LTR leading left edge free of clock glyph");

    // RTL: clock icon mirrored to left edge, 0 alloc.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 156.0, 36.0, Rgba::WHITE);
    let (drew_rtl, rtl_allocs) =
        nativeview_test_support::count_allocs(|| TimePickerSkiaSystem.paint(&store, rtl, &target));
    assert!(drew_rtl);
    assert_eq!(rtl_allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(has_green_in(&buf, 8..30), "RTL clock glyph mirrored to left edge");
    assert!(!has_green_in(&buf, 126..148), "RTL right edge free of clock glyph");

    // Disabled dims ~50% with 0 alloc.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 156.0, 36.0, Rgba::WHITE);
    let (drew_dis, dis_allocs) = nativeview_test_support::count_allocs(|| {
        TimePickerSkiaSystem.paint(&store, disabled_node, &target)
    });
    assert!(drew_dis);
    assert_eq!(dis_allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let dis_center = buf.get_rgb(78, 18).unwrap();
    assert!(
        dis_center.0 > 100 && dis_center.0 < 150,
        "disabled white trigger dimmed ~50%: {dis_center:?}"
    );

    // Direct paint with non-empty formatted time text (LTR) and placeholder (RTL) renders visible
    // glyph ink on the expected reading side, and warm retained replay allocates 0 bytes.
    let (text_ltr, text_rtl) = {
        let mut tx = store.tx();
        let tl = tx.create();
        let tr = tx.create();
        TimePickerValue {
            value: pack_time(14, 30, 0).unwrap(),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: true,
            disabled: false,
            placeholder: "HH:MM".to_owned(),
            label: "LTR text".to_owned(),
            tint: None,
        }
        .write(&mut tx, tl);
        TimePickerValue {
            value: TIME_NONE,
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: false,
            disabled: false,
            placeholder: "Select time".to_owned(),
            label: "RTL placeholder".to_owned(),
            tint: None,
        }
        .write(&mut tx, tr);
        tx.edit::<Layout>(tr).direction(Direction::Rtl);
        tx.set_children(NodeId::ROOT, &[ltr, rtl, disabled_node, with_child, with_hidden, tl, tr]);
        tx.commit_into(&mut ChangeSet::default());
        (tl, tr)
    };
    let count_dark_ink = |buf: &PixelBuffer, xs: std::ops::Range<u32>| -> usize {
        (6..30)
            .flat_map(|y| xs.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let (r, g, b) = buf.get_rgb(x, y).unwrap();
                r < 170 && g < 170 && b < 170
            })
            .count()
    };

    // Formatting onto stack buffer itself is strictly 0-alloc.
    let mut stack_buf = [0u8; 11];
    let (formatted, fmt_allocs) = nativeview_test_support::count_allocs(|| {
        format_display_time(pack_time(14, 30, 0).unwrap(), true, false, &mut stack_buf)
    });
    assert_eq!(formatted, Some("14:30"));
    assert_eq!(fmt_allocs, 0);

    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 156.0, 36.0, Rgba::WHITE);
    assert!(TimePickerSkiaSystem.paint(&store, text_ltr, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(count_dark_ink(&buf, 10..115) > 10, "expected LTR formatted time glyph ink");

    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 156.0, 36.0, Rgba::WHITE);
    assert!(TimePickerSkiaSystem.paint(&store, text_rtl, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(count_dark_ink(&buf, 40..146) > 10, "expected RTL placeholder glyph ink");

    // Warm retained replay of both non-empty LTR time and RTL placeholder nodes is strictly 0-alloc.
    let mut text_store = NodeStore::new();
    let mut text_changes = ChangeSet::default();
    {
        let mut tx = text_store.tx();
        let tl = tx.create();
        let tr = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(156.0))
            .height(Length::points(72.0));
        tx.edit::<Layout>(tl)
            .width(Length::points(156.0))
            .height(Length::points(36.0));
        tx.edit::<Layout>(tr)
            .width(Length::points(156.0))
            .height(Length::points(36.0))
            .direction(Direction::Rtl);
        TimePickerValue {
            value: pack_time(14, 30, 0).unwrap(),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: true,
            disabled: false,
            placeholder: "HH:MM".to_owned(),
            label: "LTR".to_owned(),
            tint: None,
        }
        .write(&mut tx, tl);
        TimePickerValue {
            value: TIME_NONE,
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: false,
            disabled: false,
            placeholder: "Select time".to_owned(),
            label: "RTL".to_owned(),
            tint: None,
        }
        .write(&mut tx, tr);
        tx.set_children(NodeId::ROOT, &[tl, tr]);
        tx.commit_into(&mut text_changes);
    }
    let mut text_backend = SkiaBackend::new();
    register(text_backend.table_registry_mut());
    text_backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 156.0, height: 72.0, scale_factor: 1.0 },
    );
    text_backend.commit(&text_store, &text_changes).expect("text commit");
    let mut text_surf = CpuSkiaSurface::new_with_scale(156, 72, 1.0).expect("text surface");
    let (text_scene, text_reg) = text_backend.scene_paint_parts();
    text_surf
        .render_scene_cached_with_plugins(
            text_scene,
            1.0,
            ColorRgba::BLACK,
            Some((&text_store, text_reg)),
        )
        .expect("cold text render");
    let (warm_res, warm_allocs) = nativeview_test_support::count_allocs(|| {
        text_surf.render_scene_cached_with_plugins(
            text_scene,
            1.0,
            ColorRgba::BLACK,
            Some((&text_store, text_reg)),
        )
    });
    warm_res.expect("warm text render");
    assert_eq!(warm_allocs, 0, "warm cached replay of LTR time + RTL placeholder must allocate 0 bytes");
}

#[test]
fn time_picker_skia_full_scene_dark_mode_and_dispatch_helpers() {
    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let tp = tx.create();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(156.0))
        .height(Length::points(36.0));
    tx.edit::<Layout>(tp)
        .width(Length::points(156.0))
        .height(Length::points(36.0));
    TimePickerValue {
        value: pack_time(14, 30, 0).unwrap(),
        min: pack_time(9, 0, 0).unwrap(),
        max: pack_time(17, 0, 0).unwrap(),
        step_seconds: 60,
        use_24h: true,
        disabled: false,
        placeholder: "HH:MM".to_owned(),
        label: "Time".to_owned(),
        tint: Some(Rgba::rgb(37, 99, 235)),
    }
    .write(&mut tx, tp);
    tx.edit::<TextContent>(tp).text("SUPPRESSED");
    tx.set_children(NodeId::ROOT, &[tp]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    // Keyboard & pointer dispatch helpers (0 alloc with pre-allocated EventBatchBuf).
    let mut events = EventBatchBuf::with_capacity(8, 0);
    let (ok_up, allocs_up) = nativeview_test_support::count_allocs(|| {
        dispatch_key_down(&store, tp, SurfaceId::ROOT, TimestampUs(1), "ArrowUp", &mut events)
    });
    assert!(ok_up);
    assert_eq!(allocs_up, 0);
    assert!(dispatch_key_down(&store, tp, SurfaceId::ROOT, TimestampUs(2), "ArrowDown", &mut events));
    assert!(dispatch_key_down(&store, tp, SurfaceId::ROOT, TimestampUs(3), "Backspace", &mut events));
    assert!(dispatch_pointer_click(&store, tp, SurfaceId::ROOT, TimestampUs(4), &mut events));
    let val = events.as_validated();
    assert_eq!(time_picker_event_value(&val.get(0).unwrap()), Some(Some(52_260)));
    assert_eq!(time_picker_event_value(&val.get(1).unwrap()), Some(Some(52_140)));
    assert_eq!(time_picker_event_value(&val.get(2).unwrap()), Some(None));
    assert_eq!(time_picker_event_value(&val.get(3).unwrap()), Some(Some(52_260)));

    let mut backend = SkiaBackend::new();
    register(backend.table_registry_mut());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 156.0, height: 36.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("commit");

    let mut surface = CpuSkiaSurface::new_with_scale(156, 36, 1.0).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
        .expect("cold render");

    let (warm_res, warm_allocs) = nativeview_test_support::count_allocs(|| {
        surface.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
    });
    warm_res.expect("warm render");
    assert_eq!(warm_allocs, 0, "warm cached replay of time picker must allocate 0 bytes");

    // Flip to Dark mode and verify dark surface + light glyphs.
    let mut tx_dark = store.tx();
    tx_dark
        .edit::<Visual>(NodeId::ROOT)
        .color_scheme(ColorSchemeHint::Dark);
    let mut changes_dark = ChangeSet::default();
    tx_dark.commit_into(&mut changes_dark);
    backend.commit(&store, &changes_dark).expect("dark commit");
    let (scene_dark, registry_dark) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene_dark, 1.0, ColorRgba::BLACK, Some((&store, registry_dark)))
        .expect("dark render");
    let mut buf_dark = PixelBuffer::new(156, 36);
    surface.copy_to_pixel_buffer(&mut buf_dark).expect("dark readback");
    let dark_bg = buf_dark.get_rgb(110, 6).unwrap();
    assert!(
        dark_bg.0 < 60 && dark_bg.1 < 60 && dark_bg.2 < 80,
        "dark mode time picker must paint dark surface, got {dark_bg:?}"
    );
}
