use std::hint::black_box;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_date_picker::{DATE_NONE, DatePickerValue};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length};
use nativeview_tables::tables::{Direction, Display, Layout, TextContent};
use skia_safe::Color;

use super::*;

nativeview_test_support::install_counting_allocator!();

#[test]
fn date_picker_skia_paints_ltr_rtl_square_disabled_zero_alloc_and_defers_on_children() {
    let (_, probe) = nativeview_test_support::count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control");

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let ltr = tx.create();
    let explicit_ltr = tx.create();
    let rtl = tx.create();
    let square = tx.create();
    let disabled_node = tx.create();
    let explicit_op = tx.create();
    let with_child = tx.create();
    let child = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();

    DatePickerValue {
        value: DATE_NONE,
        min: DATE_NONE,
        max: DATE_NONE,
        disabled: false,
        placeholder: String::new(),
        label: "LTR".to_owned(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, ltr);

    DatePickerValue {
        value: DATE_NONE,
        min: DATE_NONE,
        max: DATE_NONE,
        disabled: false,
        placeholder: String::new(),
        label: "ExplicitLTR".to_owned(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, explicit_ltr);
    tx.edit::<Layout>(explicit_ltr).direction(Direction::Ltr);

    DatePickerValue {
        value: DATE_NONE,
        min: DATE_NONE,
        max: DATE_NONE,
        disabled: false,
        placeholder: String::new(),
        label: "RTL".to_owned(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, rtl);
    tx.edit::<Layout>(rtl).direction(Direction::Rtl);

    DatePickerValue {
        value: DATE_NONE,
        min: DATE_NONE,
        max: DATE_NONE,
        disabled: false,
        placeholder: String::new(),
        label: String::new(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, square);
    tx.edit::<Visual>(square).border_radius(0.0);

    DatePickerValue {
        value: DATE_NONE,
        min: DATE_NONE,
        max: DATE_NONE,
        disabled: true,
        placeholder: String::new(),
        label: String::new(),
        tint: Some(Rgba::rgb(0, 200, 0)),
    }
    .write(&mut tx, disabled_node);

    DatePickerValue {
        value: DATE_NONE,
        min: DATE_NONE,
        max: DATE_NONE,
        disabled: true,
        placeholder: String::new(),
        label: String::new(),
        tint: Some(Rgba::rgb(0, 200, 0)),
    }
    .write(&mut tx, explicit_op);
    tx.edit::<Visual>(explicit_op).opacity(0.6);

    tx.edit::<DatePicker>(with_child).value(20261207);
    tx.set_children(with_child, &[child]);

    tx.edit::<DatePicker>(with_hidden).value(DATE_NONE);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.set_children(
        NodeId::ROOT,
        &[ltr, explicit_ltr, rtl, square, disabled_node, explicit_op, with_child, with_hidden],
    );
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(160, 36, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(160, 36);

    // Defer on visual children (0 alloc).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 36.0, Rgba::WHITE);
    let (drew_child, allocs) = nativeview_test_support::count_allocs(|| {
        DatePickerSkiaSystem.paint(&store, with_child, &target)
    });
    assert!(!drew_child);
    assert_eq!(allocs, 0);

    // Display::None child still paints (0 alloc in steady state: the first paint initializes the
    // process-wide shared text engine `PluginCanvas` measures with when it has no text driver).
    let _ = DatePickerSkiaSystem.paint(&store, with_hidden, &target);
    let (drew_hid, allocs) = nativeview_test_support::count_allocs(|| {
        DatePickerSkiaSystem.paint(&store, with_hidden, &target)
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

    // LTR: white trigger, rounded corner clear, green calendar icon on right (x ~ 142), 0 alloc.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 36.0, Rgba::WHITE);
    let (drew_ltr, ltr_allocs) =
        nativeview_test_support::count_allocs(|| DatePickerSkiaSystem.paint(&store, ltr, &target));
    assert!(drew_ltr);
    assert_eq!(ltr_allocs, 0, "DatePickerSkiaSystem::paint must be 0-alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(buf.get_rgb(0, 0).unwrap(), (0, 0, 0), "rounded corner clear");
    assert!(has_green_in(&buf, 132..154), "LTR calendar glyph on trailing right edge");
    assert!(!has_green_in(&buf, 8..30), "LTR leading left edge free of calendar glyph");

    // RTL: calendar icon mirrored to left edge (x ~ 18), 0 alloc.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 36.0, Rgba::WHITE);
    let (drew_rtl, rtl_allocs) =
        nativeview_test_support::count_allocs(|| DatePickerSkiaSystem.paint(&store, rtl, &target));
    assert!(drew_rtl);
    assert_eq!(rtl_allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(has_green_in(&buf, 8..30), "RTL calendar glyph mirrored to left edge");
    assert!(!has_green_in(&buf, 132..154), "RTL right edge free of calendar glyph");

    // Inherited `target.with_rtl(true)` mirrors calendar glyph when `Layout::direction` is unset.
    surf.canvas().clear(Color::BLACK);
    let rtl_target = PluginCanvas::new(surf.canvas(), 160.0, 36.0, Rgba::WHITE).with_rtl(true);
    let (drew_inherited_rtl, inherited_allocs) = nativeview_test_support::count_allocs(|| {
        DatePickerSkiaSystem.paint(&store, ltr, &rtl_target)
    });
    assert!(drew_inherited_rtl);
    assert_eq!(inherited_allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(has_green_in(&buf, 8..30), "target.is_rtl() mirrors calendar glyph to left edge");
    assert!(!has_green_in(&buf, 132..154), "target.is_rtl() right edge free of calendar glyph");

    // Explicit `Direction::Ltr` overrides inherited `target.with_rtl(true)`.
    surf.canvas().clear(Color::BLACK);
    let rtl_target = PluginCanvas::new(surf.canvas(), 160.0, 36.0, Rgba::WHITE).with_rtl(true);
    let (drew_exp_ltr, exp_ltr_allocs) = nativeview_test_support::count_allocs(|| {
        DatePickerSkiaSystem.paint(&store, explicit_ltr, &rtl_target)
    });
    assert!(drew_exp_ltr);
    assert_eq!(exp_ltr_allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(has_green_in(&buf, 132..154), "explicit Direction::Ltr overrides target.is_rtl()");
    assert!(!has_green_in(&buf, 8..30), "explicit Direction::Ltr left edge free of calendar glyph");

    // Explicit border_radius(0.0) fills corner pixel (0, 0).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 36.0, Rgba::WHITE);
    assert!(DatePickerSkiaSystem.paint(&store, square, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let sq_corner = buf.get_rgb(0, 0).unwrap();
    assert!(sq_corner.1 > 100, "explicit border_radius(0.0) fills corner: {sq_corner:?}");

    // Disabled save_layer_alpha_f stays 0-alloc and dims ~50%.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 36.0, Rgba::WHITE);
    let (drew_dis, dis_allocs) = nativeview_test_support::count_allocs(|| {
        DatePickerSkiaSystem.paint(&store, disabled_node, &target)
    });
    assert!(drew_dis);
    assert_eq!(dis_allocs, 0, "disabled save_layer_alpha_f must be 0-alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let dis_center = buf.get_rgb(80, 18).unwrap();
    assert!(
        dis_center.0 > 100 && dis_center.0 < 150,
        "disabled white trigger dimmed ~50%: {dis_center:?}"
    );

    // Explicit Visual::opacity prevents double-dimming.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 160.0, 36.0, Rgba::WHITE);
    assert!(DatePickerSkiaSystem.paint(&store, explicit_op, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(buf.get_rgb(80, 18).unwrap().0 > 240);
}

#[test]
fn date_picker_skia_full_scene_draws_iso_date_and_replays_zero_alloc_warm() {
    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let dp = tx.create();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(160.0))
        .height(Length::points(36.0));
    tx.edit::<Layout>(dp)
        .width(Length::points(160.0))
        .height(Length::points(36.0));
    DatePickerValue {
        value: 20261207,
        min: DATE_NONE,
        max: DATE_NONE,
        disabled: false,
        placeholder: "YYYY-MM-DD".to_owned(),
        label: "Date".to_owned(),
        tint: Some(Rgba::rgb(37, 99, 235)),
    }
    .write(&mut tx, dp);
    tx.edit::<TextContent>(dp).text("SUPPRESSED");
    tx.set_children(NodeId::ROOT, &[dp]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut backend = SkiaBackend::new();
    register(backend.table_registry_mut());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 160.0,
            height: 36.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");

    let mut surface = CpuSkiaSurface::new_with_scale(160, 36, 1.0).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();

    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
        .expect("cold render");

    let mut buf = PixelBuffer::new(160, 36);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    let mut dark_ink = 0usize;
    for y in 6..30 {
        for x in 10..120 {
            let (r, g, b) = buf.get_rgb(x, y).unwrap();
            if r < 150 && g < 150 && b < 150 {
                dark_ink += 1;
            }
        }
    }
    assert!(dark_ink > 15, "expected visible ISO date glyph ink, found {dark_ink} pixels");

    let (warm_res, warm_allocs) = nativeview_test_support::count_allocs(|| {
        surface.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
    });
    warm_res.expect("warm render");
    assert_eq!(warm_allocs, 0, "warm cached replay of date picker must allocate 0 bytes");

    // Verify `DatePicker::min` and `DatePicker::max` carry paint effects and Skia clamps `value`
    // identically to Web (tightening `min` above `value` invalidates paint and renders clamped date).
    let effects = DatePicker::DESC.word_effects;
    assert_ne!(
        effects[DatePicker::MIN.word() as usize] & nativeview_store::effect::PAINT,
        0,
        "min must trigger paint"
    );
    assert_ne!(
        effects[DatePicker::MAX.word() as usize] & nativeview_store::effect::PAINT,
        0,
        "max must trigger paint"
    );

    let mut tx2 = store.tx();
    tx2.edit::<DatePicker>(dp).min(20261225).max(20261231);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    backend.commit(&store, &changes2).expect("clamped commit");
    let (scene2, registry2) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene2, 1.0, ColorRgba::BLACK, Some((&store, registry2)))
        .expect("clamped render");
    let mut buf2 = PixelBuffer::new(160, 36);
    surface.copy_to_pixel_buffer(&mut buf2).expect("clamped readback");
    assert_ne!(buf.pixels(), buf2.pixels(), "tightening min must re-render clamped date pixels");

    // Flipping ancestor `Visual::color_scheme` to Dark invalidates cache and paints dark chrome + light date glyphs.
    let mut tx_dark = store.tx();
    tx_dark
        .edit::<Visual>(NodeId::ROOT)
        .color_scheme(nativeview_tables::tables::ColorSchemeHint::Dark);
    let mut changes_dark = ChangeSet::default();
    tx_dark.commit_into(&mut changes_dark);
    backend.commit(&store, &changes_dark).expect("dark commit");
    let (scene_dark, registry_dark) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene_dark, 1.0, ColorRgba::BLACK, Some((&store, registry_dark)))
        .expect("dark render");
    let mut buf_dark = PixelBuffer::new(160, 36);
    surface.copy_to_pixel_buffer(&mut buf_dark).expect("dark readback");
    let dark_bg = buf_dark.get_rgb(120, 6).unwrap();
    assert!(
        dark_bg.0 < 60 && dark_bg.1 < 60 && dark_bg.2 < 80,
        "dark mode date picker must paint dark surface, got {dark_bg:?}"
    );
    let light_ink = (6..30)
        .flat_map(|y| (10..120).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (r, g, b) = buf_dark.get_rgb(x, y).unwrap();
            r > 180 && g > 180 && b > 180
        })
        .count();
    assert!(light_ink > 15, "dark mode date picker must paint light ISO glyphs, found {light_ink}");
}
