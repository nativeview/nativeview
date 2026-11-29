//! Criterion latency benchmarks for Slice 1B streaming PNG downscale vs full-res decode,
//! quantized `ImageCache` warm hits, lock-free handle checks, and `trim_memory`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use nve_backend_skia::gpu::MemoryPressureLevel;
use nve_backend_skia::image_cache::{
    decode_png, decode_png_scaled, encode_rgb_png, DecodeMode, ImageCache,
};
use nve_tables::tables::ImageFit;

fn make_gradient_rgb_png(width: u32, height: u32) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let mut rgb = vec![0u8; w * h * 3];
    for y in 0..h {
        let row = &mut rgb[y * w * 3..(y + 1) * w * 3];
        let g = ((y * 255) / h.max(1)) as u8;
        for x in 0..w {
            let base = x * 3;
            row[base] = ((x * 255) / w.max(1)) as u8;
            row[base + 1] = g;
            row[base + 2] = ((x ^ y) & 0xFF) as u8;
        }
    }
    encode_rgb_png(width, height, &rgb).expect("encode gradient PNG")
}

fn bench_streaming_png_downscale(c: &mut Criterion) {
    let png_4k = make_gradient_rgb_png(4000, 3000);
    let mut group = c.benchmark_group("png_4000x3000_decode");

    group.bench_function("full_res_4000x3000", |b| {
        b.iter(|| {
            let img = decode_png(black_box(&png_4k)).expect("full decode");
            black_box(img.byte_len())
        });
    });

    for bucket in [128u32, 512, 1024] {
        group.bench_with_input(
            BenchmarkId::new("streaming_downscale", bucket),
            &bucket,
            |b, &edge| {
                b.iter(|| {
                    let img = decode_png_scaled(black_box(&png_4k), Some(edge)).expect("scaled decode");
                    black_box(img.byte_len())
                });
            },
        );
    }
    group.finish();
}

fn bench_quantized_cache_and_trim(c: &mut Criterion) {
    let png_small = make_gradient_rgb_png(256, 256);
    let cache = ImageCache::new(128, 32 * 1024 * 1024);
    cache.set_decode_mode(DecodeMode::Sync);
    let warm_handle = match cache.lookup_or_enqueue_for_draw(
        "bench://avatar",
        128.0,
        128.0,
        ImageFit::Contain,
        || Some(&png_small),
    ) {
        nve_backend_skia::image_cache::ImageLookup::Hit { handle, .. } => handle,
        _ => None,
    }
    .expect("expected warm slot handle");

    let mut group = c.benchmark_group("image_cache_hot_path");
    group.bench_function("lock_free_handle_live_and_satisfies", |b| {
        b.iter(|| {
            black_box(cache.is_handle_live(black_box(warm_handle)) && warm_handle.satisfies(128))
        });
    });

    group.bench_function("warm_quantized_lookup_hit", |b| {
        b.iter(|| {
            let res = cache.lookup_or_enqueue_for_draw(
                black_box("bench://avatar"),
                110.0,
                110.0,
                ImageFit::Contain,
                || None,
            );
            black_box(res)
        });
    });

    group.bench_function("trim_memory_moderate_64_entries", |b| {
        let trim_cache = ImageCache::new(128, 16 * 1024 * 1024);
        trim_cache.set_decode_mode(DecodeMode::Sync);
        b.iter(|| {
            for i in 0..16 {
                let key = format!("bench://entry/{i}");
                let _ = trim_cache.insert_raw_rgba(key, 64, 64, vec![255u8; 64 * 64 * 4]);
            }
            trim_cache.trim_memory(MemoryPressureLevel::Moderate);
            black_box(trim_cache.total_bytes())
        });
    });
    group.finish();
}

criterion_group!(benches, bench_streaming_png_downscale, bench_quantized_cache_and_trim);
criterion_main!(benches);
