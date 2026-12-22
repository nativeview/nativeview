//! Steady-state zero-allocation guard (`CountingAlloc`) for `Visual::mix_blend_mode` and
//! `Visual::mask_image` across `CompositorScene` sync + Skia raster replay.

use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{
    register_core_tables, BlendMode, Layout, MaskImage, MaskImageRes, MaskMode, Position,
    Transform, Visual,
};
use nativeview_test_support::count_allocs;

static SERIAL: Mutex<()> = Mutex::new(());

#[test]
fn blend_mode_and_mask_image_warm_replay_and_composite_zero_allocs() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let fg = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(120.0))
            .height(Length::points(120.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(128, 128, 128));

        let mask = MaskImageRes(
            MaskImage::linear(
                180.0,
                vec![
                    GradientStop::new(0.0, ColorRgba::WHITE),
                    GradientStop::new(1.0, ColorRgba::BLACK),
                ],
            )
            .with_mode(MaskMode::Luminance),
        );
        let fg = tx.create();
        tx.edit::<Layout>(fg)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(fg)
            .background(Rgba::rgb(255, 0, 0))
            .mix_blend_mode(BlendMode::Multiply)
            .mask_image(Some(&mask));
        tx.edit::<Transform>(fg).translate_x(0.0);
        tx.set_children(NodeId::ROOT, &[fg]);
        tx.commit_into(&mut changes);
        fg
    };

    let mut backend = SkiaBackend::with_layout_and_text_engine(
        nativeview_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 120.0, height: 120.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("initial commit");

    let mut surface = CpuSkiaSurface::new(120, 120).expect("cpu skia surface");
    let mut buf = PixelBuffer::new(120, 120);
    let render = |surface: &mut CpuSkiaSurface, backend: &mut SkiaBackend<_>, store: &NodeStore, buf: &mut PixelBuffer| {
        let (scene, registry) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((store, registry)))
            .expect("render scene");
        surface.copy_to_pixel_buffer(buf).expect("readback");
    };
    // Warm up caches, MaskSlotPool, and GradientScratch on frame 1.
    render(&mut surface, &mut backend, &store, &mut buf);
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(fg).translate_x(2.0);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("warmup composite commit");
    }
    render(&mut surface, &mut backend, &store, &mut buf);

    let ((), allocs) = count_allocs(|| {
        for step in 1..=5u32 {
            let mut tx = store.tx();
            tx.edit::<Transform>(fg).translate_x((step as f32) * 2.0);
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("warm composite commit");
            render(&mut surface, &mut backend, &store, &mut buf);
        }
    });
    assert_eq!(
        allocs, 0,
        "warm composite + Skia rasterize with mix-blend-mode + luminance mask must perform 0 Rust allocs, got {allocs}"
    );
}
