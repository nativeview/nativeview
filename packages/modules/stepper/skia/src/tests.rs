use std::hint::black_box;

use nativeview_abi::{ColorRgba, EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_stepper::{StepperEvent, StepperValue, stepper_event_value};
use nativeview_store::{ChangeSet, Length};
use nativeview_tables::tables::{ColorSchemeHint, Display, Layout, TextContent};

use super::*;

nativeview_test_support::install_counting_allocator!();

#[test]
fn stepper_skia_paints_ltr_rtl_boundary_dimming_zero_alloc_and_hit_tests() {
    let (_, probe) = nativeview_test_support::count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control");

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let ltr = tx.create();
    let rtl = tx.create();
    let at_min = tx.create();
    let disabled_node = tx.create();
    let with_child = tx.create();
    let child = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();

    StepperValue {
        value: 5.0,
        min: 0.0,
        max: 10.0,
        step: 1.0,
        wraps: false,
        disabled: false,
        label: "LTR".to_owned(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, ltr);

    StepperValue {
        value: 5.0,
        min: 0.0,
        max: 10.0,
        step: 1.0,
        wraps: false,
        disabled: false,
        label: "RTL".to_owned(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, rtl);
    tx.edit::<Layout>(rtl).direction(Direction::Rtl);

    StepperValue {
        value: 0.0,
        min: 0.0,
        max: 10.0,
        step: 1.0,
        wraps: false,
        disabled: false,
        label: "AtMin".to_owned(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, at_min);

    StepperValue {
        value: 5.0,
        min: 0.0,
        max: 10.0,
        step: 1.0,
        wraps: false,
        disabled: true,
        label: "Dis".to_owned(),
        tint: None,
    }
    .write(&mut tx, disabled_node);

    tx.edit::<Stepper>(with_child).value(2.0);
    tx.set_children(with_child, &[child]);

    tx.edit::<Stepper>(with_hidden).value(2.0);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.set_children(
        NodeId::ROOT,
        &[ltr, rtl, at_min, disabled_node, with_child, with_hidden],
    );
    tx.commit_into(&mut ChangeSet::default());

    // RTL-aware hit-testing (0 alloc).
    assert_eq!(hit_test_stepper_part(&store, ltr, 10.0, 94.0, false), Some(StepperPart::Decrement));
    assert_eq!(hit_test_stepper_part(&store, ltr, 80.0, 94.0, false), Some(StepperPart::Increment));
    assert_eq!(hit_test_stepper_part(&store, rtl, 10.0, 94.0, false), Some(StepperPart::Increment));
    assert_eq!(hit_test_stepper_part(&store, rtl, 80.0, 94.0, false), Some(StepperPart::Decrement));
    assert_eq!(hit_test_stepper_part(&store, at_min, 10.0, 94.0, false), None);
    assert_eq!(hit_test_stepper_part(&store, at_min, 80.0, 94.0, false), Some(StepperPart::Increment));
    assert_eq!(hit_test_stepper_part(&store, disabled_node, 80.0, 94.0, false), None);

    // Zero-alloc pointer & keyboard dispatch.
    let mut events = EventBatchBuf::with_capacity(8, 0);
    let (ok_ptr, ptr_allocs) = nativeview_test_support::count_allocs(|| {
        dispatch_pointer_click(&store, ltr, SurfaceId::ROOT, TimestampUs(1), 80.0, 94.0, false, &mut events)
    });
    assert!(ok_ptr);
    assert_eq!(ptr_allocs, 0);
    let (ok_key, key_allocs) = nativeview_test_support::count_allocs(|| {
        dispatch_key_down(&store, rtl, SurfaceId::ROOT, TimestampUs(2), "ArrowLeft", false, &mut events)
    });
    assert!(ok_key);
    assert_eq!(key_allocs, 0);
    let val = events.as_validated();
    assert_eq!(stepper_event_value(&val.get(0).unwrap()), Some((StepperEvent::Change, 6.0)));
    assert_eq!(stepper_event_value(&val.get(1).unwrap()), Some((StepperEvent::Commit, 6.0)));
    assert_eq!(stepper_event_value(&val.get(2).unwrap()), Some((StepperEvent::Change, 6.0)));
    assert_eq!(stepper_event_value(&val.get(3).unwrap()), Some((StepperEvent::Commit, 6.0)));

    let mut surf = CpuSkiaSurface::new_with_scale(94, 32, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(94, 32);

    // Defer on visual children (0 alloc).
    let target = PluginCanvas::new(surf.canvas(), 94.0, 32.0, Rgba::WHITE);
    let (drew_child, allocs) = nativeview_test_support::count_allocs(|| {
        StepperSkiaSystem.paint(&store, with_child, &target)
    });
    assert!(!drew_child);
    assert_eq!(allocs, 0);

    // Display::None child still paints (0 alloc).
    let (drew_hid, allocs) = nativeview_test_support::count_allocs(|| {
        StepperSkiaSystem.paint(&store, with_hidden, &target)
    });
    assert!(drew_hid);
    assert_eq!(allocs, 0);

    // Paint LTR & RTL with 0 alloc, verifying vertical plus stroke swaps sides.
    let has_green_vertical = |buf: &PixelBuffer, cx: u32| {
        let (_, g_top, _) = buf.get_rgb(cx, 12).unwrap();
        let (r_top, _, b_top) = buf.get_rgb(cx, 12).unwrap();
        g_top > r_top.saturating_add(30) && g_top > b_top.saturating_add(30)
    };

    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 94.0, 32.0, Rgba::WHITE);
    let (drew_ltr, ltr_allocs) =
        nativeview_test_support::count_allocs(|| StepperSkiaSystem.paint(&store, ltr, &target));
    assert!(drew_ltr);
    assert_eq!(ltr_allocs, 0, "StepperSkiaSystem::paint must be 0-alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(buf.get_rgb(0, 0).unwrap(), (0, 0, 0), "rounded corner clear");
    assert!(has_green_vertical(&buf, 70), "LTR plus vertical bar on right half");
    assert!(!has_green_vertical(&buf, 23), "LTR minus half has no vertical bar");

    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 94.0, 32.0, Rgba::WHITE);
    let (drew_rtl, rtl_allocs) =
        nativeview_test_support::count_allocs(|| StepperSkiaSystem.paint(&store, rtl, &target));
    assert!(drew_rtl);
    assert_eq!(rtl_allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(has_green_vertical(&buf, 23), "RTL plus vertical bar mirrored to left half");
    assert!(!has_green_vertical(&buf, 70), "RTL minus half on right has no vertical bar");

    // Per-half boundary dimming: at_min dims left minus glyph while keeping right plus bright.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 94.0, 32.0, Rgba::WHITE);
    assert!(StepperSkiaSystem.paint(&store, at_min, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let left_px = buf.get_rgb(23, 16).unwrap();
    let right_px = buf.get_rgb(70, 16).unwrap();
    // On light #F1F5F9 surface, bright green (0,180,0) has much lower red than 38%-dimmed green.
    assert!(
        left_px.0 > right_px.0 + 40,
        "at_min decrement glyph must be dimmed relative to increment: left={left_px:?}, right={right_px:?}"
    );
}

#[test]
fn stepper_skia_full_scene_dark_mode_and_warm_zero_alloc() {
    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let st = tx.create();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(94.0))
        .height(Length::points(32.0));
    tx.edit::<Layout>(st)
        .width(Length::points(94.0))
        .height(Length::points(32.0));
    StepperValue {
        value: 3.0,
        min: 0.0,
        max: 10.0,
        step: 1.0,
        wraps: false,
        disabled: false,
        label: "Qty".to_owned(),
        tint: None,
    }
    .write(&mut tx, st);
    tx.edit::<TextContent>(st).text("SUPPRESSED");
    tx.set_children(NodeId::ROOT, &[st]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut backend = SkiaBackend::new();
    register(backend.table_registry_mut());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 94.0, height: 32.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("commit");

    let mut surface = CpuSkiaSurface::new_with_scale(94, 32, 1.0).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
        .expect("cold render");

    let (warm_res, warm_allocs) = nativeview_test_support::count_allocs(|| {
        surface.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
    });
    warm_res.expect("warm render");
    assert_eq!(warm_allocs, 0, "warm cached replay of stepper must allocate 0 bytes");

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
    let mut buf_dark = PixelBuffer::new(94, 32);
    surface.copy_to_pixel_buffer(&mut buf_dark).expect("dark readback");
    let dark_bg = buf_dark.get_rgb(10, 6).unwrap();
    assert!(
        dark_bg.0 < 60 && dark_bg.1 < 60 && dark_bg.2 < 80,
        "dark mode stepper must paint dark surface, got {dark_bg:?}"
    );
}
