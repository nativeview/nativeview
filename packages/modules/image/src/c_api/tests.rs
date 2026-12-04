use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use nve_resources::MemoryPressureLevel;

use crate::policy::FAILED_DECODE_RETRY_MS;

use super::*;

unsafe extern "C" fn count_evict(_handle: usize, ctx: *mut c_void) {
    // SAFETY: `ctx` points to an `AtomicUsize` for the test's lifetime.
    let counter = unsafe { &*(ctx as *const AtomicUsize) };
    counter.fetch_add(1, Ordering::Relaxed);
}

#[test]
fn c_abi_lifecycle_max_entries_evict_cancel_ttl_and_ownership() {
    let evicted = AtomicUsize::new(0);
    // SAFETY: `evicted` outlives `cache`.
    let cache = unsafe {
        nve_image_cache_create(
            2,
            64 * 1024,
            Some(count_evict),
            std::ptr::from_ref(&evicted) as *mut c_void,
        )
    };
    assert!(!cache.is_null());
    // SAFETY: `cache` and URLs are valid.
    unsafe {
        let mut out = NveImageLookupResult {
            status: NVE_IMAGE_LOOKUP_HIT,
            _pad0: 7,
            bucket: 128,
            generation: 99,
            width: 10,
            height: 20,
            user_handle: 0xDEAD,
        };
        assert_eq!(
            nve_image_cache_lookup(cache, b"".as_ptr(), 0, 100.0, 100.0, 0, &mut out),
            NVE_IMAGE_LOOKUP_INVALID
        );
        assert_eq!(out.bucket, 0);
        assert_eq!(out.generation, 0);
        assert_eq!(out.user_handle, 0);
        assert_eq!(
            nve_image_cache_lookup(std::ptr::null_mut(), b"a".as_ptr(), 1, 100.0, 100.0, 0, &mut out),
            NVE_IMAGE_LOOKUP_INVALID
        );
        assert_eq!(
            nve_image_cache_lookup(cache, b"a".as_ptr(), 1, 100.0, 100.0, 0, std::ptr::null_mut()),
            NVE_IMAGE_LOOKUP_INVALID
        );
        assert_eq!(
            nve_image_cache_lookup(cache, b"a".as_ptr(), usize::MAX, 100.0, 100.0, 0, &mut out),
            NVE_IMAGE_LOOKUP_INVALID
        );

        let u1 = b"https://example.com/1.png";
        assert_eq!(
            nve_image_cache_lookup(cache, u1.as_ptr(), u1.len(), 200.0, 200.0, 100, &mut out),
            NVE_IMAGE_LOOKUP_MISS
        );
        let gen1 = out.generation;
        let bucket = out.bucket;
        assert_eq!(
            nve_image_cache_lookup(cache, u1.as_ptr(), u1.len(), 200.0, 200.0, 100, &mut out),
            NVE_IMAGE_LOOKUP_IN_FLIGHT
        );
        assert_eq!(
            nve_image_cache_lookup(
                cache,
                u1.as_ptr(),
                u1.len(),
                200.0,
                200.0,
                100 + IN_FLIGHT_TTL_MS,
                &mut out,
            ),
            NVE_IMAGE_LOOKUP_MISS
        );
        nve_image_cache_cancel(cache, u1.as_ptr(), u1.len(), bucket, gen1);
        assert_eq!(
            nve_image_cache_lookup(cache, u1.as_ptr(), u1.len(), 200.0, 200.0, 100, &mut out),
            NVE_IMAGE_LOOKUP_MISS
        );

        assert_eq!(
            nve_image_cache_deliver(cache, u1.as_ptr(), u1.len(), 777, gen1, 64, 64, 1024, 55, 100),
            0
        );
        assert_eq!(evicted.load(Ordering::Relaxed), 0);

        nve_image_cache_fail(cache, u1.as_ptr(), u1.len(), bucket, gen1, 100);
        assert_eq!(
            nve_image_cache_lookup(cache, u1.as_ptr(), u1.len(), 200.0, 200.0, 150, &mut out),
            NVE_IMAGE_LOOKUP_FAILED_BACKOFF
        );
        assert_eq!(
            nve_image_cache_lookup(
                cache,
                u1.as_ptr(),
                u1.len(),
                200.0,
                200.0,
                100 + u64::from(FAILED_DECODE_RETRY_MS),
                &mut out,
            ),
            NVE_IMAGE_LOOKUP_MISS
        );

        assert_eq!(
            nve_image_cache_deliver(cache, u1.as_ptr(), u1.len(), bucket, gen1, 100, 100, 999_999, 99, 100),
            0
        );
        assert_eq!(evicted.load(Ordering::Relaxed), 0);
        assert_eq!(
            nve_image_cache_lookup(cache, u1.as_ptr(), u1.len(), 200.0, 200.0, 200, &mut out),
            NVE_IMAGE_LOOKUP_FAILED_BACKOFF
        );

        let u2 = b"https://example.com/2.png";
        let u3 = b"https://example.com/3.png";
        assert_eq!(nve_image_cache_deliver(cache, u1.as_ptr(), u1.len(), bucket, gen1, 64, 64, 1024, 1, 300), 1);
        assert_eq!(nve_image_cache_deliver(cache, u2.as_ptr(), u2.len(), bucket, gen1, 64, 64, 1024, 2, 300), 1);
        assert_eq!(evicted.load(Ordering::Relaxed), 0);
        assert_eq!(
            nve_image_cache_lookup(cache, u2.as_ptr(), u2.len(), 200.0, 200.0, 300, &mut out),
            NVE_IMAGE_LOOKUP_HIT
        );
        assert_eq!(out.user_handle, 2);
        assert_eq!(nve_image_cache_deliver(cache, u3.as_ptr(), u3.len(), bucket, gen1, 64, 64, 1024, 3, 300), 1);
        assert_eq!(evicted.load(Ordering::Relaxed), 1, "max_entries eviction must invoke evict_cb");

        assert_eq!(nve_image_cache_trim(cache, 99), 0);
        assert_eq!(nve_image_cache_trim(cache, MemoryPressureLevel::Critical as u8), 1);
        assert_eq!(evicted.load(Ordering::Relaxed), 3);
        assert_eq!(
            nve_image_cache_deliver(cache, u1.as_ptr(), u1.len(), bucket, gen1, 64, 64, 1024, 10, 400),
            0
        );
        nve_image_cache_fail(cache, u1.as_ptr(), u1.len(), bucket, gen1, 400);
        nve_image_cache_cancel(cache, u1.as_ptr(), u1.len(), bucket, gen1);
        assert_eq!(
            nve_image_cache_lookup(cache, u1.as_ptr(), u1.len(), 200.0, 200.0, 400, &mut out),
            NVE_IMAGE_LOOKUP_MISS
        );
        assert_ne!(out.generation, gen1);

        nve_image_cache_destroy(cache);
        assert_eq!(evicted.load(Ordering::Relaxed), 3);
    }
}
