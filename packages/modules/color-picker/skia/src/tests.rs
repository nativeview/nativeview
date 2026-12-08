use std::hint::black_box;

use nativeview_abi::{ColorRgba, EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_color_picker::{ColorPickerEvent, ColorPickerValue, color_picker_event};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length};
use nativeview_tables::tables::{Display, Layout, TextContent};

use super::*;

nativeview_test_support::install_counting_allocator!();

#[test]
fn color_picker_skia_paints_swatch_checkerboard_hex_disabled_zero_alloc_and_dispatches() {
    nativeview_tables::tables::register_core_tables();
    let (_, probe) = nativeview_test_support::count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control");

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let opaque = tx.create();
    let translucent = tx.create();
    let disabled_node = tx.create();
    let with_child = tx.create();
    let child = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();

    ColorPickerValue {
        value: Rgba::rgb(0x20, 0xC0, 0x30),
        supports_alpha: false,
        disabled: false,
        label: "Green".to_owned(),
        tint: None,
    }
    .write(&mut tx, opaque);

    ColorPickerValue {
        value: Rgba::new(0xFF, 0x00, 0x00, 0x80),
        supports_alpha: true,
        disabled: false,
        label: "Translucent red".to_owned(),
        tint: None,
    }
    .write(&mut tx, translucent);

    ColorPickerValue {
        value: Rgba::rgb(0x00, 0xDC, 0x00),
        supports_alpha: false,
        disabled: true,
        label: "Disabled".to_owned(),
        tint: None,
    }
    .write(&mut tx, disabled_node);

    ColorPickerValue {
        value: Rgba::rgb(0x25, 0x63, 0xEB),
        supports_alpha: false,
        disabled: false,
        label: String::new(),
        tint: None,
    }
    .write(&mut tx, with_child);
    tx.set_children(with_child, &[child]);

    ColorPickerValue {
        value: Rgba::rgb(0x25, 0x63, 0xEB),
        supports_alpha: false,
        disabled: false,
        label: String::new(),
        tint: None,
    }
    .write(&mut tx, with_hidden);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.set_children(
        NodeId::ROOT,
        &[opaque, translucent, disabled_node, with_child, with_hidden],
    );
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(44, 32, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(44, 32);

    // Visual child defers with 0 alloc.
    let target = PluginCanvas::new(surf.canvas(), 44.0, 32.0, Rgba::BLACK);
    let (drew_child, allocs_child) =
        nativeview_test_support::count_allocs(|| ColorPickerSkiaSystem.paint(&store, with_child, &target));
    assert!(!drew_child);
    assert_eq!(allocs_child, 0);

    // Compact opaque swatch paints solid green with 0 allocations.
    surf.canvas().clear(Color::BLACK);
    let opaque_target = PluginCanvas::new(surf.canvas(), 44.0, 32.0, Rgba::BLACK);
    let (drew_opaque, allocs_opaque) = nativeview_test_support::count_allocs(|| {
        ColorPickerSkiaSystem.paint(&store, opaque, &opaque_target)
    });
    assert!(drew_opaque);
    assert_eq!(allocs_opaque, 0, "compact opaque swatch paint must be 0 alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback opaque");
    let center = buf.get_rgb(22, 16).expect("center");
    assert!(center.1 > 170 && center.0 < 50, "expected green swatch: {center:?}");

    // Translucent swatch paints alternating checkerboard pixels beneath alpha fill with 0 allocs
    // in both light and dark color schemes.
    surf.canvas().clear(Color::BLACK);
    let alpha_target = PluginCanvas::new(surf.canvas(), 44.0, 32.0, Rgba::BLACK);
    let (drew_alpha, allocs_alpha) = nativeview_test_support::count_allocs(|| {
        ColorPickerSkiaSystem.paint(&store, translucent, &alpha_target)
    });
    assert!(drew_alpha);
    assert_eq!(allocs_alpha, 0, "checkerboard alpha swatch paint must be 0 alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback alpha");
    let p_a = buf.get_rgb(10, 10).expect("tile a");
    let p_b = buf.get_rgb(14, 10).expect("tile b");
    assert_ne!(p_a, p_b, "checkerboard tiles must alternate beneath translucent color");

    surf.canvas().clear(Color::BLACK);
    let dark_alpha_target = PluginCanvas::new(surf.canvas(), 44.0, 32.0, Rgba::WHITE)
        .with_dark_color_scheme(true);
    let (drew_dark, allocs_dark) = nativeview_test_support::count_allocs(|| {
        ColorPickerSkiaSystem.paint(&store, translucent, &dark_alpha_target)
    });
    assert!(drew_dark);
    assert_eq!(allocs_dark, 0, "dark-mode checkerboard swatch paint must be 0 alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback dark alpha");
    let dark_frame = buf.get_rgb(2, 16).expect("dark frame");
    assert!(dark_frame.0 < 80, "dark color scheme paints dark surface frame: {dark_frame:?}");

    // Huge translucent swatch scales checkerboard tile size to stay bounded and 0-alloc.
    let huge_target = PluginCanvas::new(surf.canvas(), 4000.0, 4000.0, Rgba::BLACK);
    let (drew_huge, huge_allocs) = nativeview_test_support::count_allocs(|| {
        draw_checkerboard(
            huge_target.canvas(),
            Rect::from_xywh(0.0, 0.0, 4000.0, 4000.0),
            6.0,
            4.0,
            Rgba::WHITE,
            Rgba::rgb(0xCB, 0xD5, 0xE1),
        );
        true
    });
    assert!(drew_huge);
    assert_eq!(huge_allocs, 0);

    // Disabled swatch dims green channel via single alpha layer.
    surf.canvas().clear(Color::BLACK);
    let dis_target = PluginCanvas::new(surf.canvas(), 44.0, 32.0, Rgba::BLACK);
    assert!(ColorPickerSkiaSystem.paint(&store, disabled_node, &dis_target));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback disabled");
    let dis_center = buf.get_rgb(22, 16).expect("disabled center");
    assert!(dis_center.1 > 80 && dis_center.1 < 140, "disabled swatch dimmed: {dis_center:?}");

    // Zero-alloc keyboard and pointer dispatch emit Change + Commit and guard disabled nodes.
    let mut batch = EventBatchBuf::with_capacity(8, 0);
    let (_, dispatch_allocs) = nativeview_test_support::count_allocs(|| {
        assert!(dispatch_key_down(
            &store,
            opaque,
            SurfaceId::ROOT,
            TimestampUs(1),
            "ArrowRight",
            &mut batch
        ));
        assert!(dispatch_pointer_click(
            &store,
            translucent,
            SurfaceId::ROOT,
            TimestampUs(2),
            &mut batch
        ));
        assert!(!dispatch_key_down(
            &store,
            disabled_node,
            SurfaceId::ROOT,
            TimestampUs(3),
            "Enter",
            &mut batch
        ));
        assert!(!dispatch_pointer_click(
            &store,
            disabled_node,
            SurfaceId::ROOT,
            TimestampUs(4),
            &mut batch
        ));
    });
    assert_eq!(dispatch_allocs, 0, "keyboard/pointer dispatch must be 0 alloc");
    let validated = batch.as_validated();
    assert_eq!(validated.len(), 4);
    let (k0, c0) = color_picker_event(&validated.get(0).unwrap()).unwrap();
    let (k1, c1) = color_picker_event(&validated.get(1).unwrap()).unwrap();
    assert_eq!(k0, ColorPickerEvent::Change);
    assert_eq!(k1, ColorPickerEvent::Commit);
    assert_eq!(c0, c1);
    assert_eq!(c0.a(), 0xFF);
    let (k2, c2) = color_picker_event(&validated.get(2).unwrap()).unwrap();
    let (k3, c3) = color_picker_event(&validated.get(3).unwrap()).unwrap();
    assert_eq!(k2, ColorPickerEvent::Change);
    assert_eq!(k3, ColorPickerEvent::Commit);
    assert_eq!(c2, c3);
    assert_eq!(c2.a(), 0x80, "supports_alpha preserves alpha on pointer nudge");

    // Wide color picker (>= 100px) renders inline hex label and hits picture cache with 0 allocs.
    let mut wide_store = NodeStore::new();
    let mut wtx = wide_store.tx();
    let wn = wtx.create();
    ColorPickerValue {
        value: Rgba::rgb(0x25, 0x63, 0xEB),
        supports_alpha: false,
        disabled: false,
        label: "Accent".to_owned(),
        tint: None,
    }
    .write(&mut wtx, wn);
    wtx.edit::<Layout>(wn)
        .width(Length::points(128.0))
        .height(Length::points(32.0));
    wtx.edit::<TextContent>(wn).text("suppressed");
    wtx.set_children(NodeId::ROOT, &[wn]);
    let mut ch = ChangeSet::default();
    wtx.commit_into(&mut ch);

    let mut wide_surf = CpuSkiaSurface::new_with_scale(128, 32, 1.0).expect("wide surface");
    let mut skia = SkiaBackend::new();
    register(skia.table_registry_mut());
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 128.0,
            height: 32.0,
            scale_factor: 1.0,
        },
    );
    skia.commit(&wide_store, &ch).expect("commit");
    let (scene, registry) = skia.scene_paint_parts();
    wide_surf
        .render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::WHITE,
            Some((&wide_store, registry)),
        )
        .expect("cold render");
    let (warm_res, warm_allocs) = nativeview_test_support::count_allocs(|| {
        wide_surf.render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::WHITE,
            Some((&wide_store, registry)),
        )
    });
    warm_res.expect("warm render");
    assert_eq!(warm_allocs, 0, "warm cached Skia replay must make 0 allocations");
}
