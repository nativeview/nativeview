//! Criterion latency benchmarks for streaming PNG downscale vs full-res decode, quantized
//! `ImageCache` warm hits, lock-free handle checks, `trim_memory`, and `ImageSkiaSystem` warm
//! direct-paint draws independent of URI length (16 B vs 16 KiB).

use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, MemoryPressureLevel, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_image::{
    decode_image_uri, decode_png, decode_png_scaled, encode_rgb_png, DecodeMode, Image,
    ImageCache, ImageFit, ImageLookup, ImageSrc,
};
use nativeview_image_skia::{ImagePresenterCache, ImageSkiaSystem};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::Layout;

const SAMPLE_PNG_DATA_URI: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAJElEQVR42mOQ07T+jw8zgAgerzysGEWBxd4fKHggFOB1JD4MAKjRfBnTmv6zAAAAAElFTkSuQmCC";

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
                    let img =
                        decode_png_scaled(black_box(&png_4k), Some(edge)).expect("scaled decode");
                    black_box(img.byte_len())
                });
            },
        );
    }
    group.finish();

    c.bench_function("image_decode_png_data_uri", |b| {
        b.iter(|| {
            let img =
                decode_image_uri(black_box(SAMPLE_PNG_DATA_URI)).expect("valid bench PNG data URI");
            black_box(img.rgba().len())
        });
    });
}

fn bench_quantized_cache_and_skia_draw(c: &mut Criterion) {
    let png_small = make_gradient_rgb_png(256, 256);
    let cache = Arc::new(ImageCache::new(128, 32 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);
    let warm_handle = match cache.lookup_or_enqueue_for_draw(
        "bench://avatar",
        128.0,
        128.0,
        ImageFit::Contain,
        || Some(&png_small),
    ) {
        ImageLookup::Hit { handle, .. } => handle,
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

    // Warm ImageSkiaSystem draw cost (16 B vs 16 KiB URI): both hit lock-free fast path.
    let short_uri = "nv-b://short16!".to_owned();
    let long_uri = format!("nv-b://{}", "x".repeat(16 * 1024));
    cache
        .insert_raw_rgba(&short_uri, 16, 16, vec![180u8; 16 * 16 * 4])
        .expect("insert short uri");
    cache
        .insert_raw_rgba(&long_uri, 16, 16, vec![180u8; 16 * 16 * 4])
        .expect("insert long uri");

    let make_scene = |uri: String| {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(64.0))
                .height(Length::points(64.0));
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(32.0))
                .height(Length::points(32.0));
            tx.edit::<Image>(n)
                .src(Some(&ImageSrc::Url(uri)))
                .fit(ImageFit::Fill);
            tx.set_children(NodeId::ROOT, &[n]);
            tx.commit_into(&mut changes);
        }
        let mut backend = SkiaBackend::new();
        backend.register_table_system(ImageSkiaSystem::with_cache(Arc::clone(&cache)));
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 64.0,
                height: 64.0,
                scale_factor: 1.0,
            },
        );
        backend.commit(&store, &changes).expect("commit scene");
        (store, backend)
    };

    let (short_store, short_be) = make_scene(short_uri);
    let (long_store, long_be) = make_scene(long_uri);
    let mut cpu = CpuSkiaSurface::new(64, 64).expect("cpu surface");
    let (s_scene, s_reg) = short_be.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(s_scene, 1.0, ColorRgba::BLACK, Some((&short_store, s_reg)))
        .expect("warm short scene");
    let (l_scene, l_reg) = long_be.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(l_scene, 1.0, ColorRgba::BLACK, Some((&long_store, l_reg)))
        .expect("warm long scene");

    group.bench_function("skia_draw_image_warm_16b_uri", |b| {
        b.iter(|| {
            cpu.render_scene_cached_with_plugins(
                black_box(s_scene),
                1.0,
                ColorRgba::BLACK,
                Some((&short_store, s_reg)),
            )
            .expect("render short scene");
            black_box(
                cpu.renderer()
                    .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| {
                        c.stats().image_fast_hits
                    }),
            )
        });
    });

    group.bench_function("skia_draw_image_warm_16kb_uri", |b| {
        b.iter(|| {
            cpu.render_scene_cached_with_plugins(
                black_box(l_scene),
                1.0,
                ColorRgba::BLACK,
                Some((&long_store, l_reg)),
            )
            .expect("render long scene");
            black_box(
                cpu.renderer()
                    .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| {
                        c.stats().image_fast_hits
                    }),
            )
        });
    });

    group.finish();
}

criterion_group!(benches, bench_streaming_png_downscale, bench_quantized_cache_and_skia_draw);
criterion_main!(benches);
