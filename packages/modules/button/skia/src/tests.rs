use std::hint::black_box;

use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer};
use nativeview_button::ButtonSize;
use nativeview_store::ChangeSet;
use nativeview_tables::tables::{Display, Layout};

use super::*;

nativeview_test_support::install_counting_allocator!();

#[test]
fn button_skia_paints_leaf_variants_and_defers_when_visual_children_exist() {
    nativeview_tables::tables::register_core_tables();
    let (_, probe) = nativeview_test_support::count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 allocation");

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let primary = tx.create();
    let outline = tx.create();
    let loading = tx.create();
    let styled = tx.create();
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
    tx.edit::<Button>(styled)
        .variant(ButtonVariant::Secondary)
        .label("OK");
    tx.edit::<Visual>(styled)
        .background(Rgba::rgb(120, 40, 200))
        .border_radius(12.0);
    tx.edit::<Typography>(styled)
        .color(Rgba::rgb(255, 255, 255))
        .font_size(16.0);

    tx.edit::<Button>(with_child).label("Parent");
    tx.set_children(with_child, &[child]);

    tx.edit::<Button>(with_hidden)
        .variant(ButtonVariant::Primary)
        .tint(Some(Rgba::rgb(20, 200, 80)));
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.set_children(
        NodeId::ROOT,
        &[primary, outline, loading, styled, with_child, with_hidden],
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
    let outline_center = buf.get_rgb(60, 20).expect("outline center");
    assert_eq!(outline_center, (0, 0, 0), "outline center stays transparent");
    let outline_edge = buf.get_rgb(60, 0).expect("outline top border");
    assert!(outline_edge.0 > 150, "outline border tinted red: {outline_edge:?}");

    // Display::None child still paints (0 allocs).
    surf.canvas().clear(Color::BLACK);
    let target_hidden = PluginCanvas::new(surf.canvas(), 120.0, 40.0, Rgba::WHITE);
    let (drew_hidden, hidden_allocs) = nativeview_test_support::count_allocs(|| {
        ButtonSkiaSystem.paint(&store, with_hidden, &target_hidden)
    });
    assert!(drew_hidden);
    assert_eq!(hidden_allocs, 0);

    // Visual background + Typography label override works cleanly.
    surf.canvas().clear(Color::BLACK);
    let target_styled = PluginCanvas::new(surf.canvas(), 120.0, 40.0, Rgba::WHITE);
    assert!(ButtonSkiaSystem.paint(&store, styled, &target_styled));
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let bg_sample = buf.get_rgb(16, 20).expect("custom bg pixel");
    assert!(bg_sample.0 > 100 && bg_sample.2 > 180, "Visual::background override: {bg_sample:?}");
}
