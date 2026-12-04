//! Q1 500-image/frame FFI benchmark gate (`docs/design/backend-slimming.md` §7 Q1):
//! 500 `nve_image_cache_lookup` C ABI calls per frame must complete in <= 0.1 ms (100 us).

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nve_image::c_api::{
    nve_image_cache_create, nve_image_cache_deliver, nve_image_cache_destroy,
    nve_image_cache_lookup, NveImageLookupResult, NVE_IMAGE_LOOKUP_HIT,
};

fn bench_image_cache_ffi_500(c: &mut Criterion) {
    let urls: Vec<String> = (0..500)
        .map(|i| format!("https://cdn.example.com/assets/photo_{i:04}.webp"))
        .collect();
    // SAFETY: `evict_cb` is `None`.
    let cache =
        unsafe { nve_image_cache_create(1024, 256 * 1024 * 1024, None, std::ptr::null_mut()) };
    let mut out = NveImageLookupResult::default();
    for (i, u) in urls.iter().enumerate() {
        let b = u.as_bytes();
        // SAFETY: `cache` and `b` are valid.
        unsafe {
            nve_image_cache_lookup(cache, b.as_ptr(), b.len(), 200.0, 200.0, 0, &mut out);
            nve_image_cache_deliver(
                cache,
                b.as_ptr(),
                b.len(),
                out.bucket,
                out.generation,
                256,
                256,
                256 * 256 * 4,
                i + 1,
                0,
            );
        }
    }

    c.bench_function("q1_image_cache_ffi_500_hits_per_frame", |b| {
        b.iter(|| {
            let mut hits = 0usize;
            for u in &urls {
                let bytes = u.as_bytes();
                // SAFETY: `cache` and `bytes` are valid.
                let status = unsafe {
                    nve_image_cache_lookup(
                        cache,
                        bytes.as_ptr(),
                        bytes.len(),
                        200.0,
                        200.0,
                        1_000,
                        &mut out,
                    )
                };
                if status == NVE_IMAGE_LOOKUP_HIT {
                    hits += 1;
                }
            }
            black_box(hits)
        });
    });

    // SAFETY: created by `nve_image_cache_create`.
    unsafe { nve_image_cache_destroy(cache) };
}

criterion_group!(benches, bench_image_cache_ffi_500);
criterion_main!(benches);
