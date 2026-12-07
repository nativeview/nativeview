use std::hint::black_box;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_button::ButtonSize;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length};
use nativeview_tables::tables::{Display, Layout, TextContent};

use super::*;

nativeview_test_support::install_counting_allocator!();

#[test]
fn button_skia_paints_leaf_variants_respects_visual_ownership_and_zero_allocs_shapes() {
    nativeview_tables::tables::register_core_tables();
    let (_, probe) = nativeview_test_support::count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 allocation");
    assert!(ButtonSkiaSystem.suppresses_text_content());

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let primary = tx.create();
    let outline = tx.create();
    let loading = tx.create();
    let visual_owned = tx.create();
    let square = tx.create();
    let with_child = tx.create();
    let child = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();

    tx.edit::<Button>(primary)
        .variant(ButtonVariant::Primary)
        .size(ButtonSize::Md)
        .tint(Some(Rgba::rgb(0, 180, 0)));
    tx.edit::<Button>(outline)
        .variant(ButtonVariant::Outline)
        .size(ButtonSize::Sm)
        .tint(Some(Rgba::rgb(220, 40, 40)));
    tx.edit::<Button>(loading)
        .variant(ButtonVariant::Primary)
        .loading(true)
        .tint(Some(Rgba::rgb(0, 120, 255)));
    // When `Visual` already paints fill + border, `ButtonSkiaSystem` must NOT overpaint them.
    tx.edit::<Button>(visual_owned)
        .variant(ButtonVariant::Primary)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.edit::<Visual>(visual_owned)
        .background(Rgba::rgb(120, 40, 200))
        .border_width(2.0)
        .border_color(Rgba::rgb(255, 255, 0));
    // Explicit `Visual::border_radius(0.0)` keeps square corners (corner pixel filled).
    tx.edit::<Button>(square)
        .variant(ButtonVariant::Primary)
        .tint(Some(Rgba::rgb(0, 180, 0)));
    tx.edit::<Visual>(square).border_radius(0.0);

    tx.edit::<Button>(with_child).label("Parent");
    tx.set_children(with_child, &[child]);

    tx.edit::<Button>(with_hidden)
        .variant(ButtonVariant::Primary)
        .tint(Some(Rgba::rgb(20, 200, 80)));
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.set_children(
        NodeId::ROOT,
        &[primary, outline, loading, visual_owned, square, with_child, with_hidden],
    );
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(120, 40, 1.0).expect("cpu surface");
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 120.0, 40.0, Rgba::WHITE);

    // Defer when visual children exist (0 allocs).
    let (drew_parent, parent_allocs) =
        nativeview_test_support::count_allocs(|| ButtonSkiaSystem.paint(&store, with_child, &target));
    assert!(!drew_parent, "must defer when visual children exist");
    assert_eq!(parent_allocs, 0);

    // Primary fill with tint paints green with 0 allocs.
    let (drew_primary, primary_allocs) =
        nativeview_test_support::count_allocs(|| ButtonSkiaSystem.paint(&store, primary, &target));
    assert!(drew_primary);
    assert_eq!(primary_allocs, 0, "button shape paint must be 0-alloc");
    let mut buf = PixelBuffer::new(120, 40);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let center = buf.get_rgb(60, 20).expect("center pixel");
    assert!(center.1 > 160 && center.0 < 20, "primary tinted green fill: {center:?}");
    // Rounded corners leave (0, 0) untouched.
    assert_eq!(buf.get_rgb(0, 0).expect("rounded corner"), (0, 0, 0));

    // Explicit `Visual::border_radius(0.0)` fills corner (0, 0).
    surf.canvas().clear(Color::BLACK);
    let target_sq = PluginCanvas::new(surf.canvas(), 120.0, 40.0, Rgba::WHITE);
    assert!(ButtonSkiaSystem.paint(&store, square, &target_sq));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let corner_sq = buf.get_rgb(0, 0).expect("square corner");
    assert!(corner_sq.1 > 160, "explicit border_radius(0.0) must fill corner: {corner_sq:?}");

    // Explicit `Visual` background + border must NOT be double-painted by plugin.
    surf.canvas().clear(Color::BLACK);
    let target_vis = PluginCanvas::new(surf.canvas(), 120.0, 40.0, Rgba::WHITE);
    let (drew_vis, vis_allocs) = nativeview_test_support::count_allocs(|| {
        ButtonSkiaSystem.paint(&store, visual_owned, &target_vis)
    });
    assert!(drew_vis);
    assert_eq!(vis_allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(
        buf.get_rgb(60, 20).expect("visual-owned center"),
        (0, 0, 0),
        "plugin must not overpaint compositor-owned Visual background"
    );
    assert_eq!(
        buf.get_rgb(60, 0).expect("visual-owned edge"),
        (0, 0, 0),
        "plugin must not overpaint compositor-owned Visual border"
    );

    // Loading state paints fill + 3 centered dots with 0 allocs.
    surf.canvas().clear(Color::BLACK);
    let target_loading = PluginCanvas::new(surf.canvas(), 120.0, 40.0, Rgba::WHITE);
    let (drew_loading, loading_allocs) = nativeview_test_support::count_allocs(|| {
        ButtonSkiaSystem.paint(&store, loading, &target_loading)
    });
    assert!(drew_loading);
    assert_eq!(loading_allocs, 0, "loading dots paint must be 0-alloc");
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let dot_center = buf.get_rgb(60, 20).expect("center dot pixel");
    assert!(dot_center.0 > 80 && dot_center.1 > 100 && dot_center.2 > 140, "loading dot visible: {dot_center:?}");

    // Outline paints border without filling center (0 allocs).
    surf.canvas().clear(Color::BLACK);
    let target_outline = PluginCanvas::new(surf.canvas(), 120.0, 40.0, Rgba::WHITE);
    let (drew_outline, outline_allocs) = nativeview_test_support::count_allocs(|| {
        ButtonSkiaSystem.paint(&store, outline, &target_outline)
    });
    assert!(drew_outline);
    assert_eq!(outline_allocs, 0);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(buf.get_rgb(60, 20).expect("outline center"), (0, 0, 0));
    assert!(buf.get_rgb(60, 0).expect("outline top border").0 > 150);

    // Display::None child still paints (0 allocs).
    surf.canvas().clear(Color::BLACK);
    let target_hidden = PluginCanvas::new(surf.canvas(), 120.0, 40.0, Rgba::WHITE);
    let (drew_hidden, hidden_allocs) = nativeview_test_support::count_allocs(|| {
        ButtonSkiaSystem.paint(&store, with_hidden, &target_hidden)
    });
    assert!(drew_hidden);
    assert_eq!(hidden_allocs, 0);
}

#[test]
fn button_skia_full_scene_draws_label_ink_clips_to_padding_and_replays_zero_alloc_warm() {
    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let btn = tx.create();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(120.0))
        .height(Length::points(40.0));
    tx.edit::<Layout>(btn)
        .width(Length::points(120.0))
        .height(Length::points(40.0));
    // Long label with red fill + white text + redundant TextContent (suppressed by plugin).
    tx.edit::<Button>(btn)
        .label("WWWWWWWWWWWWWWWWWWWWWWWWWWWWWW")
        .variant(ButtonVariant::Primary)
        .size(ButtonSize::Md)
        .tint(Some(Rgba::rgb(20, 40, 180)));
    tx.edit::<TextContent>(btn).text("DUPLICATE");
    tx.edit::<Typography>(btn).color(Rgba::WHITE).font_size(14.0);
    tx.set_children(NodeId::ROOT, &[btn]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut backend = SkiaBackend::new();
    register(backend.table_registry_mut());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 120.0,
            height: 40.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");

    let mut surface = CpuSkiaSurface::new_with_scale(120, 40, 1.0).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();

    // Cold render shapes label through real `CosmicTextEngine` and caches the Picture.
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
        .expect("cold render");

    let mut buf = PixelBuffer::new(120, 40);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");

    // Verify white glyph ink actually drew inside the padded content box (x in 16..104).
    let mut ink_pixels = 0usize;
    for y in 8..32 {
        for x in 16..104 {
            let (r, g, b) = buf.get_rgb(x, y).expect("content px");
            if r > 150 && g > 150 && b > 190 {
                ink_pixels += 1;
            }
        }
    }
    assert!(
        ink_pixels > 20,
        "expected visible white label glyph ink over blue fill, found {ink_pixels} pixels"
    );

    // Verify horizontal padding clip (Md pad_x = 14px): no white glyph ink in x in 2..12 or 108..118.
    let mut bleed_pixels = 0usize;
    for y in 8..32 {
        for x in (2..12).chain(108..118) {
            let (r, g, _b) = buf.get_rgb(x, y).expect("pad px");
            if r > 120 && g > 120 {
                bleed_pixels += 1;
            }
        }
    }
    assert_eq!(
        bleed_pixels, 0,
        "long label must clip to horizontal padding (no ink bleeding into outer 14px padding)"
    );

    // Honest allocation measurement on warm cached replay of labeled button.
    let (warm_res, warm_allocs) = nativeview_test_support::count_allocs(|| {
        surface.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
    });
    warm_res.expect("warm render");
    assert_eq!(
        warm_allocs, 0,
        "warm cached replay of labeled button must allocate 0 bytes"
    );
}
