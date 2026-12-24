//! Automated hardware GPU Skia benchmark driver (`[INV:bench-and-alloc-guards]`): measures
//! end-to-end `SyncCpu::Yes` GPU frame latency and Rust heap `allocs/frame` across retained UI
//! cards, `nv.canvas` recorded `DrawList`s, and `nv.svg` scenes on Metal (`--features skia-metal`),
//! Vulkan (`--features skia-vulkan`), or D3D12 (`--features skia-d3d`).
//!
//! When compiled with a hardware GPU feature, `allow_cpu_fallback` is strictly `false` so GPU
//! measurements never silently degrade to CPU rasterization.

#[path = "scenes.rs"]
mod scenes;

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_skia::gpu::{GpuBackendKind, GpuSurface, GpuSurfaceConfig};
use nativeview_backend_skia::GpuSurfaceBackend;
use nativeview_svg::SvgPicture;
use scenes::{
    bench_case, canvas_fixture, complex_picture, record_chart, record_stress, svg_fixture,
    ui_cards_fixture, HIDPI, STAR,
};

nativeview_test_support::install_counting_allocator!();

fn target_backend() -> (GpuBackendKind, bool) {
    #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
    {
        return (GpuBackendKind::Metal, false);
    }
    #[cfg(feature = "skia-vulkan")]
    {
        return (GpuBackendKind::Vulkan, false);
    }
    #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
    {
        return (GpuBackendKind::Direct3D12, false);
    }
    #[allow(unreachable_code)]
    (GpuBackendKind::CpuRaster, true)
}

fn make_gpu_surface(w: u32, h: u32) -> GpuSurface {
    let (preferred_backend, allow_cpu_fallback) = target_backend();
    let surface = GpuSurface::new(GpuSurfaceConfig {
        width: w,
        height: h,
        scale_factor: HIDPI,
        preferred_backend,
        allow_cpu_fallback,
        vsync: false,
        swapchain_image_count: 2,
    })
    .expect("initialize Skia GPU benchmark surface");
    assert_eq!(
        surface.kind(),
        preferred_backend,
        "GPU benchmark driver must run on requested backend {preferred_backend:?}, got {:?}",
        surface.kind()
    );
    surface
}

fn bench_gpu_ui_and_plugins(c: &mut Criterion) {
    let (kind, _) = target_backend();
    eprintln!("skia_gpu backend={kind:?}");

    bench_case(
        c,
        "skia_gpu/ui_cards",
        "1k_cards",
        ui_cards_fixture(1_000, make_gpu_surface),
    );
    bench_case(
        c,
        "skia_gpu/canvas_recorded",
        "chart_256",
        canvas_fixture(256.0, record_chart, false, make_gpu_surface),
    );
    bench_case(
        c,
        "skia_gpu/canvas_recorded",
        "stress5k_1024",
        canvas_fixture(1024.0, record_stress, false, make_gpu_surface),
    );
    let icon = SvgPicture::from_paths(24.0, 24.0, &[STAR]);
    bench_case(
        c,
        "skia_gpu/svg_icons64",
        "24",
        svg_fixture(black_box(&icon), 64, 24.0, make_gpu_surface),
    );
    let complex = complex_picture();
    bench_case(
        c,
        "skia_gpu/svg_complex",
        "1024",
        svg_fixture(black_box(&complex), 1, 1024.0, make_gpu_surface),
    );
}

criterion_group!(benches, bench_gpu_ui_and_plugins);
criterion_main!(benches);
