//! `CountingAlloc` guard: steady-state `nve_image_cache_lookup`, `nve_image_cache_lookup_retained`,
//! and `nve_image_cache_peek_retained` C ABI hits allocate 0 times.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use nve_image::c_api::{
    nve_image_cache_create, nve_image_cache_deliver, nve_image_cache_destroy,
    nve_image_cache_lookup, nve_image_cache_lookup_retained, nve_image_cache_peek_retained,
    NveImageLookupResult, NVE_IMAGE_LOOKUP_HIT,
};
use nve_test_support::count_allocs;

nve_test_support::install_counting_allocator!();

unsafe extern "C" fn count_retain(_handle: usize, ctx: *mut c_void) {
    // SAFETY: `ctx` points to a stack `AtomicUsize` valid for the call duration.
    let counter = unsafe { &*(ctx as *const AtomicUsize) };
    counter.fetch_add(1, Ordering::Relaxed);
}

#[test]
fn c_abi_lookup_hit_allocates_zero_times() {
    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u8>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc must observe allocations");

    // SAFETY: `evict_cb` is `None`.
    let cache = unsafe { nve_image_cache_create(64, 16 * 1024 * 1024, None, std::ptr::null_mut()) };
    let url_a = b"https://cdn.example.com/hero_a.webp";
    let url_b = b"https://cdn.example.com/hero_b.webp";
    let mut out = NveImageLookupResult::default();
    // SAFETY: `cache` and URLs are valid.
    unsafe {
        for (url, handle) in [(url_a.as_slice(), 42usize), (url_b.as_slice(), 43usize)] {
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
                    handle,
                    0,
                ),
                1
            );
        }
    }

    let retained = AtomicUsize::new(0);
    let (hits, allocs) = count_allocs(|| {
        let mut hits = 0usize;
        for i in 0..500 {
            let (url, expected) = if i % 2 == 0 {
                (url_a.as_slice(), 42)
            } else {
                (url_b.as_slice(), 43)
            };
            // SAFETY: `cache`, `url`, and `retained` are valid.
            let status = unsafe {
                nve_image_cache_lookup(cache, url.as_ptr(), url.len(), 200.0, 200.0, 1000, &mut out)
            };
            if status == NVE_IMAGE_LOOKUP_HIT && out.user_handle == expected {
                hits += 1;
            }
            // SAFETY: `cache`, `url`, and `retained` are valid.
            let r_status = unsafe {
                nve_image_cache_lookup_retained(
                    cache,
                    url.as_ptr(),
                    url.len(),
                    200.0,
                    200.0,
                    1000,
                    Some(count_retain),
                    std::ptr::from_ref(&retained) as *mut c_void,
                    &mut out,
                )
            };
            assert_eq!(r_status, NVE_IMAGE_LOOKUP_HIT);
            // SAFETY: `cache`, `url`, and `retained` are valid.
            let p_status = unsafe {
                nve_image_cache_peek_retained(
                    cache,
                    url.as_ptr(),
                    url.len(),
                    200.0,
                    200.0,
                    Some(count_retain),
                    std::ptr::from_ref(&retained) as *mut c_void,
                    &mut out,
                )
            };
            assert_eq!(p_status, NVE_IMAGE_LOOKUP_HIT);
        }
        hits
    });
    assert_eq!(hits, 500);
    assert_eq!(retained.load(Ordering::Relaxed), 1000);
    assert_eq!(allocs, 0, "steady-state C ABI lookup hits must perform 0 heap allocations");

    // SAFETY: created by `nve_image_cache_create`.
    unsafe { nve_image_cache_destroy(cache) };
}
