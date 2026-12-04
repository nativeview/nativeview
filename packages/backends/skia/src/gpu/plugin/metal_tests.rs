//! Plugin picture cache on a live Metal (Ganesh) presenter [INV:plugins-native-skia]
//! [INV:gpu-context-loss-drop-order]: pictures are CPU command lists, so GPU cache eviction keeps
//! them warm, a lost context refuses to render, and a rebuilt presenter records once and matches
//! the CPU pixels.

use std::sync::atomic::Ordering;

use nativeview_abi::ColorRgba;

use super::super::{
    GpuBackendKind, GpuContextLossReason, GpuSurface, GpuSurfaceBackend, GpuSurfaceConfig,
    MemoryPressureLevel, RendererCacheStats,
};
use super::plugin_pictures_tests::Fixture;
use crate::PixelBuffer;

fn metal_surface() -> GpuSurface {
    let surface = GpuSurface::new(GpuSurfaceConfig {
        width: 160,
        height: 160,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Metal,
        allow_cpu_fallback: false,
        ..Default::default()
    })
    .expect("live Metal offscreen surface");
    assert_eq!(surface.kind(), GpuBackendKind::Metal);
    surface
}

fn render(fx: &Fixture, surface: &mut GpuSurface, scale: f32) -> RendererCacheStats {
    surface.reset_cache_stats();
    let (scene, registry) = fx.backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, scale, ColorRgba::BLACK, Some((&fx.store, registry)))
        .expect("Metal render");
    surface.cache_stats()
}

fn pixel(surface: &mut GpuSurface, x: u32, y: u32) -> Option<(u8, u8, u8)> {
    let mut buf = PixelBuffer::new(160, 160);
    surface.copy_to_pixel_buffer(&mut buf).expect("Metal readback");
    buf.get_rgb(x, y)
}

#[test]
fn metal_presenter_replays_plugin_pictures_across_gpu_eviction_and_rebuilds_after_loss() {
    let mut fx = Fixture::new();
    let mut gpu = metal_surface();

    let cold = render(&fx, &mut gpu, 1.0);
    assert_eq!((cold.plugin_recordings, cold.plugin_entries), (1, 1));
    let warm = render(&fx, &mut gpu, 1.0);
    assert_eq!((warm.plugin_recordings, warm.plugin_hits), (0, 1));
    assert_eq!(pixel(&mut gpu, 20, 20), Some((220, 40, 40)));

    // GPU-only eviction (what a loss evicts first) keeps the CPU-side pictures.
    gpu.evict_gpu_caches();
    let st = render(&fx, &mut gpu, 2.0);
    assert_eq!((st.plugin_recordings, st.plugin_hits), (0, 1), "zoom replays the picture");
    assert_eq!(pixel(&mut gpu, 40, 40), Some((220, 40, 40)));

    // Background pressure drops pictures with the GPU textures; the next frame records once.
    gpu.trim_gpu_memory(MemoryPressureLevel::Background);
    assert_eq!(gpu.cache_stats().plugin_entries, 0);
    assert_eq!(render(&fx, &mut gpu, 1.0).plugin_recordings, 1);

    // A lost context refuses to render; a rebuilt presenter records once and matches the CPU.
    gpu.evict_and_abandon_for_loss(GpuContextLossReason::DeviceRemoved);
    assert!(gpu.is_context_lost());
    let (scene, registry) = fx.backend.scene_paint_parts();
    assert!(
        gpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&fx.store, registry)))
            .is_err_and(|e| e.is_context_lost())
    );
    drop(gpu);
    let mut rebuilt = metal_surface();
    let st = render(&fx, &mut rebuilt, 1.0);
    assert_eq!((st.plugin_recordings, st.plugin_entries), (1, 1));
    assert_eq!(render(&fx, &mut rebuilt, 1.0).plugin_hits, 1);
    fx.render(1.0);
    for (x, y) in [(20, 20), (60, 60), (39, 39), (40, 40)] {
        assert_eq!(pixel(&mut rebuilt, x, y), fx.pixel(x, y), "Metal vs CPU at ({x}, {y})");
    }
    assert_eq!(fx.calls.load(Ordering::Relaxed), 4, "one paint per recording");
}
