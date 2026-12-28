use std::hint::black_box;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_select::{SelectIndex, SelectOptionItem, SelectOptions, SelectValue};
use nativeview_store::{ChangeSet, Length};
use nativeview_tables::tables::{Direction, Display, Layout, TextContent};
use skia_safe::Color;

use super::*;

nativeview_test_support::install_counting_allocator!();

#[test]
fn select_skia_paints_ltr_rtl_square_disabled_zero_alloc_and_defers_on_children() {
    let (_, probe) = nativeview_test_support::count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control");

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let ltr = tx.create();
    let explicit_ltr = tx.create();
    let rtl = tx.create();
    let rtl_overflow = tx.create();
    let square = tx.create();
    let disabled_node = tx.create();
    let explicit_op = tx.create();
    let with_child = tx.create();
    let child = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();

    let opts = SelectOptions::new(vec![
        SelectOptionItem::new("a", "Alpha"),
        SelectOptionItem::new("b", "Beta"),
    ]);

    SelectValue {
        options: Some(opts.clone()),
        selected_index: SelectIndex::NONE,
        placeholder: String::new(),
        sizing_labels: String::new(),
        disabled: false,
        label: "LTR".to_owned(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, ltr);

    SelectValue {
        options: Some(opts.clone()),
        selected_index: SelectIndex::NONE,
        placeholder: String::new(),
        sizing_labels: String::new(),
        disabled: false,
        label: "ExplicitLTR".to_owned(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, explicit_ltr);
    tx.edit::<Layout>(explicit_ltr).direction(Direction::Ltr);

    SelectValue {
        options: Some(opts.clone()),
        selected_index: SelectIndex::NONE,
        placeholder: String::new(),
        sizing_labels: String::new(),
        disabled: false,
        label: "RTL".to_owned(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, rtl);
    tx.edit::<Layout>(rtl).direction(Direction::Rtl);

    SelectValue {
        options: Some(SelectOptions::new(vec![SelectOptionItem::new(
            "long",
            "                                        WWWW",
        )])),
        selected_index: SelectIndex(0),
        placeholder: String::new(),
        sizing_labels: String::new(),
        disabled: false,
        label: "RTLOverflow".to_owned(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, rtl_overflow);
    tx.edit::<Layout>(rtl_overflow).direction(Direction::Rtl);

    SelectValue {
        options: Some(opts.clone()),
        selected_index: SelectIndex::NONE,
        placeholder: String::new(),
        sizing_labels: String::new(),
        disabled: false,
        label: String::new(),
        tint: Some(Rgba::rgb(0, 180, 0)),
    }
    .write(&mut tx, square);
    tx.edit::<Visual>(square).border_radius(0.0);

    SelectValue {
        options: Some(opts.clone()),
        selected_index: SelectIndex::NONE,
        placeholder: String::new(),
        sizing_labels: String::new(),
        disabled: true,
        label: String::new(),
        tint: Some(Rgba::rgb(0, 200, 0)),
    }
    .write(&mut tx, disabled_node);

    SelectValue {
        options: Some(opts.clone()),
        selected_index: SelectIndex::NONE,
        placeholder: String::new(),
        sizing_labels: String::new(),
        disabled: true,
        label: String::new(),
        tint: Some(Rgba::rgb(0, 200, 0)),
    }
    .write(&mut tx, explicit_op);
    tx.edit::<Visual>(explicit_op).opacity(0.6);

    SelectValue {
        options: Some(opts.clone()),
        selected_index: SelectIndex(0),
        placeholder: String::new(),
        sizing_labels: String::new(),
        disabled: false,
        label: String::new(),
        tint: None,
    }
    .write(&mut tx, with_child);
    tx.set_children(with_child, &[child]);

    SelectValue {
        options: Some(opts),
        selected_index: SelectIndex::NONE,
        placeholder: String::new(),
        sizing_labels: String::new(),
        disabled: false,
        label: String::new(),
        tint: None,
    }
    .write(&mut tx, with_hidden);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.set_children(
        NodeId::ROOT,
        &[
            ltr,
            explicit_ltr,
            rtl,
            rtl_overflow,
            square,
            disabled_node,
            explicit_op,
            with_child,
            with_hidden,
        ],
    );
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(180, 36, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(180, 36);

    // Defer on visual children (0 alloc).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 180.0, 36.0, Rgba::WHITE);
    let (drew_child, allocs) = nativeview_test_support::count_allocs(|| {
        SelectSkiaSystem.paint(&store, with_child, &target)
    });
    assert!(!drew_child);
    assert_eq!(allocs, 0);

    // Display::None child still paints (0 alloc in steady state: the first paint initializes the
    // process-wide shared text engine `PluginCanvas` measures with when it has no text driver).
    let _ = SelectSkiaSystem.paint(&store, with_hidden, &target);
    let (drew_hid, allocs) = nativeview_test_support::count_allocs(|| {
        SelectSkiaSystem.paint(&store, with_hidden, &target)
    });
    assert!(drew_hid);
    assert_eq!(allocs, 0);

    // LTR paints white trigger box, rounded corner untouched, green chevron on right (x ~ 163), 0 alloc.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 180.0, 36.0, Rgba::WHITE);
    let (drew_ltr, ltr_allocs) =
        nativeview_test_support::count_allocs(|| SelectSkiaSystem.paint(&store, ltr, &target));
    assert!(drew_ltr);
    assert_eq!(ltr_allocs, 0, "SelectSkiaSystem::paint must be 0-alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(buf.get_rgb(0, 0).unwrap(), (0, 0, 0), "rounded corner stays clear");
    let center = buf.get_rgb(90, 18).unwrap();
    assert!(center.0 > 240 && center.1 > 240 && center.2 > 240, "white fill: {center:?}");
    let has_green_in = |buf: &PixelBuffer, xs: std::ops::Range<u32>| {
        (10..26).any(|y| {
            xs.clone().any(|x| {
                let (r, g, b) = buf.get_rgb(x, y).unwrap();
                g > r.saturating_add(40) && g > b.saturating_add(40)
            })
        })
    };
    assert!(has_green_in(&buf, 154..174), "LTR chevron must draw on trailing right edge");
    assert!(!has_green_in(&buf, 8..28), "LTR leading left edge must not have chevron");

    // RTL mirrors chevron to left edge (x ~ 17), 0 alloc.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 180.0, 36.0, Rgba::WHITE);
    let (drew_rtl, rtl_allocs) =
        nativeview_test_support::count_allocs(|| SelectSkiaSystem.paint(&store, rtl, &target));
    assert!(drew_rtl);
    assert_eq!(rtl_allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(has_green_in(&buf, 8..28), "RTL chevron must mirror to left edge");
    assert!(!has_green_in(&buf, 154..174), "RTL right edge must not have chevron");

    // Inherited `target.with_rtl(true)` mirrors chevron when `Layout::direction` is unset/Inherit.
    surf.canvas().clear(Color::BLACK);
    let rtl_target = PluginCanvas::new(surf.canvas(), 180.0, 36.0, Rgba::WHITE).with_rtl(true);
    let (drew_inherited_rtl, inherited_allocs) =
        nativeview_test_support::count_allocs(|| SelectSkiaSystem.paint(&store, ltr, &rtl_target));
    assert!(drew_inherited_rtl);
    assert_eq!(inherited_allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(has_green_in(&buf, 8..28), "target.is_rtl() must mirror chevron to left edge");
    assert!(!has_green_in(&buf, 154..174), "target.is_rtl() right edge must not have chevron");

    // Explicit `Direction::Ltr` overrides inherited `target.with_rtl(true)`.
    surf.canvas().clear(Color::BLACK);
    let rtl_target = PluginCanvas::new(surf.canvas(), 180.0, 36.0, Rgba::WHITE).with_rtl(true);
    let (drew_exp_ltr, exp_ltr_allocs) = nativeview_test_support::count_allocs(|| {
        SelectSkiaSystem.paint(&store, explicit_ltr, &rtl_target)
    });
    assert!(drew_exp_ltr);
    assert_eq!(exp_ltr_allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert!(has_green_in(&buf, 154..174), "explicit Direction::Ltr must override target.is_rtl()");
    assert!(!has_green_in(&buf, 8..28), "explicit Direction::Ltr left edge must not have chevron");

    // Overflowing RTL label anchors its trailing/right edge (`tx = text_right - tw`) instead of
    // snapping to `text_left` and clipping the RTL start off the right edge.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 180.0, 36.0, Rgba::WHITE);
    assert!(SelectSkiaSystem.paint(&store, rtl_overflow, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let right_ink = (6..30)
        .flat_map(|y| (120..170).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (r, g, b) = buf.get_rgb(x, y).unwrap();
            r < 150 && g < 150 && b < 150
        })
        .count();
    assert!(
        right_ink > 10,
        "overflowing RTL text must anchor at right edge (found {right_ink} dark pixels)"
    );

    // Explicit border_radius(0.0) fills corner pixel (0, 0).
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 180.0, 36.0, Rgba::WHITE);
    assert!(SelectSkiaSystem.paint(&store, square, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let sq_corner = buf.get_rgb(0, 0).unwrap();
    assert!(sq_corner.1 > 100, "explicit border_radius(0.0) fills corner: {sq_corner:?}");

    // Disabled save_layer_alpha_f stays 0-alloc and dims ~50% uniformly.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 180.0, 36.0, Rgba::WHITE);
    let (drew_dis, dis_allocs) = nativeview_test_support::count_allocs(|| {
        SelectSkiaSystem.paint(&store, disabled_node, &target)
    });
    assert!(drew_dis);
    assert_eq!(dis_allocs, 0, "disabled save_layer_alpha_f must be 0-alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let dis_center = buf.get_rgb(90, 18).unwrap();
    assert!(
        dis_center.0 > 100 && dis_center.0 < 150,
        "disabled white trigger dimmed to ~50%: {dis_center:?}"
    );

    // Explicit Visual::opacity prevents double-dimming.
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 180.0, 36.0, Rgba::WHITE);
    assert!(SelectSkiaSystem.paint(&store, explicit_op, &target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let op_center = buf.get_rgb(90, 18).unwrap();
    assert!(op_center.0 > 240, "explicit Visual::opacity must not double-dim: {op_center:?}");
}

#[test]
fn select_skia_full_scene_draws_selected_label_and_replays_zero_alloc_warm() {
    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let sel = tx.create();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(180.0))
        .height(Length::points(36.0));
    tx.edit::<Layout>(sel)
        .width(Length::points(180.0))
        .height(Length::points(36.0));
    SelectValue {
        options: Some(SelectOptions::new(vec![
            SelectOptionItem::new("us", "United States"),
            SelectOptionItem::new("de", "Germany"),
        ])),
        selected_index: SelectIndex(0),
        placeholder: "Choose".to_owned(),
        sizing_labels: String::new(),
        disabled: false,
        label: "Country".to_owned(),
        tint: Some(Rgba::rgb(37, 99, 235)),
    }
    .write(&mut tx, sel);
    tx.edit::<TextContent>(sel).text("SUPPRESSED");
    tx.set_children(NodeId::ROOT, &[sel]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut backend = SkiaBackend::new();
    register(backend.table_registry_mut());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 180.0,
            height: 36.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");

    let mut surface = CpuSkiaSurface::new_with_scale(180, 36, 1.0).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();

    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
        .expect("cold render");

    let mut buf = PixelBuffer::new(180, 36);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    let mut dark_ink = 0usize;
    for y in 6..30 {
        for x in 10..140 {
            let (r, g, b) = buf.get_rgb(x, y).unwrap();
            if r < 150 && g < 150 && b < 150 {
                dark_ink += 1;
            }
        }
    }
    assert!(dark_ink > 15, "expected visible label glyph ink, found {dark_ink} pixels");

    let (warm_res, warm_allocs) = nativeview_test_support::count_allocs(|| {
        surface.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
    });
    warm_res.expect("warm render");
    assert_eq!(warm_allocs, 0, "warm cached replay of select must allocate 0 bytes");

    // Flipping ancestor `Visual::color_scheme` to Dark invalidates cache and paints dark chrome + light text.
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
    let mut buf_dark = PixelBuffer::new(180, 36);
    surface.copy_to_pixel_buffer(&mut buf_dark).expect("dark readback");
    let dark_bg = buf_dark.get_rgb(140, 6).unwrap();
    assert!(
        dark_bg.0 < 60 && dark_bg.1 < 60 && dark_bg.2 < 80,
        "dark mode select must paint dark surface, got {dark_bg:?}"
    );
    let light_ink = (6..30)
        .flat_map(|y| (10..140).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (r, g, b) = buf_dark.get_rgb(x, y).unwrap();
            r > 180 && g > 180 && b > 180
        })
        .count();
    assert!(light_ink > 15, "dark mode select must paint light label glyphs, found {light_ink}");
}
