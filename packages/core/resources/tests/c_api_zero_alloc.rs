//! `CountingAlloc` guard: steady-state `nve_image_cache_lookup` C ABI hits allocate 0 times.

use nve_resources::c_api::{
    nve_image_cache_create, nve_image_cache_deliver, nve_image_cache_destroy,
    nve_image_cache_lookup, NveImageLookupResult, NVE_IMAGE_LOOKUP_HIT,
};
use nve_test_support::count_allocs;

nve_test_support::install_counting_allocator!();

#[test]
fn c_abi_lookup_hit_allocates_zero_times() {
    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u8>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc must observe allocations");

    let cache = nve_image_cache_create(64, 16 * 1024 * 1024, None, std::ptr::null_mut());
    let url = b"https://cdn.example.com/hero.webp";
    let mut out = NveImageLookupResult::default();
    // SAFETY: `cache` and `url` are valid.
    unsafe {
        nve_image_cache_lookup(cache, url.as_ptr(), url.len(), 200.0, 200.0, 0, &mut out);
        assert_eq!(
            nve_image_cache_deliver(
                cache,
                url.as_ptr(),
                url.len(),
                out.bucket,
                out.generation,
                256,
                256,
                256 * 256 * 4,
                42,
            ),
            1
        );
    }

    let (hits, allocs) = count_allocs(|| {
        let mut hits = 0usize;
        for _ in 0..500 {
            // SAFETY: `cache` and `url` are valid.
            let status = unsafe {
                nve_image_cache_lookup(cache, url.as_ptr(), url.len(), 200.0, 200.0, 1000, &mut out)
            };
            if status == NVE_IMAGE_LOOKUP_HIT && out.user_handle == 42 {
                hits += 1;
            }
        }
        hits
    });
    assert_eq!(hits, 500);
    assert_eq!(allocs, 0, "steady-state C ABI lookup hits must perform 0 heap allocations");

    // SAFETY: created by `nve_image_cache_create`.
    unsafe { nve_image_cache_destroy(cache) };
}
