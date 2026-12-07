use std::hint::black_box;

use cosmic_text::SwashContent;
use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_gpu_canvas_skia::{cpu_rgba_lease, decode_swash_pixels, GpuSurfaceFrameHub};

fn bench_gpu_canvas_skia(c: &mut Criterion) {
    let hub = GpuSurfaceFrameHub::new();
    let sid = 7u32;
    let rgba = vec![0xCCu8; 64 * 64 * 4];
    let lease = cpu_rgba_lease(sid, 64, 64, 1, rgba.clone()).expect("valid 64x64 RGBA lease");
    hub.publish_surface(sid, lease);

    c.bench_function("gpu_surface_frame_hub_acquire_warm", |b| {
        b.iter(|| black_box(hub.acquire_latest_surface(black_box(sid))));
    });

    c.bench_function("gpu_surface_cpu_rgba_lease_64x64", |b| {
        b.iter(|| {
            let l = cpu_rgba_lease(black_box(sid), 64, 64, 2, rgba.clone()).expect("lease");
            black_box(l)
        });
    });

    let mask_rgba = vec![0x80u8; 32 * 32 * 4];
    c.bench_function("decode_swash_pixels_subpixel_32x32", |b| {
        b.iter(|| {
            black_box(decode_swash_pixels(
                black_box(SwashContent::SubpixelMask),
                black_box(&mask_rgba),
                32,
                32,
            ))
        });
    });
}

criterion_group!(benches, bench_gpu_canvas_skia);
criterion_main!(benches);
