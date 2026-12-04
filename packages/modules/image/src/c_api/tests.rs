use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use nve_abi::MemoryPressureLevel;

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

unsafe extern "C" fn record_retain(handle: usize, ctx: *mut c_void) {
    // SAFETY: `ctx` points to a local `(AtomicUsize, AtomicUsize)` for the call duration.
    let (calls, last) = unsafe { &*(ctx as *const (AtomicUsize, AtomicUsize)) };
    calls.fetch_add(1, Ordering::Relaxed);
    last.store(handle, Ordering::Relaxed);
}

#[test]
fn c_abi_retained_lookup_peek_stats_and_moderate_background_trim() {
    let evicted = AtomicUsize::new(0);
    // 8 entries, 4096 bytes capacity so Moderate trims to 2048 and Background trims to 1024 (0 on iOS).
    // SAFETY: `evicted` outlives `cache`.
    let cache = unsafe {
        nve_image_cache_create(
            8,
            4096,
            Some(count_evict),
            std::ptr::from_ref(&evicted) as *mut c_void,
        )
    };
    assert!(!cache.is_null());

    // SAFETY: all pointers and slices are valid for the duration of this test.
    unsafe {
        let mut entries = 99usize;
        let mut bytes = 99usize;
        assert_eq!(nve_image_cache_stats(std::ptr::null(), &mut entries, &mut bytes), 0);
        assert_eq!(nve_image_cache_stats(cache, &mut entries, &mut bytes), 1);
        assert_eq!((entries, bytes), (0, 0));

        let u_peek = b"https://example.com/peek.png";
        let retain_state = (AtomicUsize::new(0), AtomicUsize::new(0));
        let retain_ctx = std::ptr::from_ref(&retain_state) as *mut c_void;
        let mut out = NveImageLookupResult::default();

        // Peek on cold miss must NOT mark the key in-flight.
        assert_eq!(
            nve_image_cache_peek_retained(
                cache,
                u_peek.as_ptr(),
                u_peek.len(),
                128.0,
                128.0,
                Some(record_retain),
                retain_ctx,
                &mut out,
            ),
            NVE_IMAGE_LOOKUP_MISS
        );
        assert_eq!(retain_state.0.load(Ordering::Relaxed), 0);
        assert_eq!(
            nve_image_cache_lookup(cache, u_peek.as_ptr(), u_peek.len(), 128.0, 128.0, 10, &mut out),
            NVE_IMAGE_LOOKUP_MISS,
            "peek_retained must not populate in_flight"
        );
        let gen1 = out.generation;
        let bucket = out.bucket;

        // Deliver a non-zero handle and verify lookup_retained + peek_retained both fire retain_cb.
        assert_eq!(
            nve_image_cache_deliver(cache, u_peek.as_ptr(), u_peek.len(), bucket, gen1, 64, 64, 1024, 0xCAFE, 20),
            1
        );
        assert_eq!(
            nve_image_cache_lookup_retained(
                cache,
                u_peek.as_ptr(),
                u_peek.len(),
                128.0,
                128.0,
                25,
                Some(record_retain),
                retain_ctx,
                &mut out,
            ),
            NVE_IMAGE_LOOKUP_HIT
        );
        assert_eq!(out.user_handle, 0xCAFE);
        assert_eq!(retain_state.0.load(Ordering::Relaxed), 1);
        assert_eq!(retain_state.1.load(Ordering::Relaxed), 0xCAFE);

        assert_eq!(
            nve_image_cache_peek_retained(
                cache,
                u_peek.as_ptr(),
                u_peek.len(),
                128.0,
                128.0,
                Some(record_retain),
                retain_ctx,
                &mut out,
            ),
            NVE_IMAGE_LOOKUP_HIT
        );
        assert_eq!(retain_state.0.load(Ordering::Relaxed), 2);

        // Zero user_handle must skip retain_cb on both lookup_retained and peek_retained.
        let u_zero = b"https://example.com/zero.png";
        assert_eq!(
            nve_image_cache_deliver(cache, u_zero.as_ptr(), u_zero.len(), bucket, gen1, 32, 32, 1024, 0, 30),
            1
        );
        assert_eq!(
            nve_image_cache_lookup_retained(
                cache,
                u_zero.as_ptr(),
                u_zero.len(),
                128.0,
                128.0,
                35,
                Some(record_retain),
                retain_ctx,
                &mut out,
            ),
            NVE_IMAGE_LOOKUP_HIT
        );
        assert_eq!(out.user_handle, 0);
        assert_eq!(
            nve_image_cache_peek_retained(
                cache,
                u_zero.as_ptr(),
                u_zero.len(),
                128.0,
                128.0,
                Some(record_retain),
                retain_ctx,
                &mut out,
            ),
            NVE_IMAGE_LOOKUP_HIT
        );
        assert_eq!(retain_state.0.load(Ordering::Relaxed), 2, "retain_cb skipped when user_handle == 0");

        // Fill to 4096 bytes (4 x 1024 B) and verify stats + Moderate + Background trim.
        let u3 = b"https://example.com/3.png";
        let u4 = b"https://example.com/4.png";
        assert_eq!(nve_image_cache_deliver(cache, u3.as_ptr(), u3.len(), bucket, gen1, 64, 64, 1024, 300, 40), 1);
        assert_eq!(nve_image_cache_deliver(cache, u4.as_ptr(), u4.len(), bucket, gen1, 64, 64, 1024, 400, 50), 1);
        assert_eq!(nve_image_cache_stats(cache, &mut entries, &mut bytes), 1);
        assert_eq!((entries, bytes), (4, 4096));

        // Moderate trims to <= 50% (2048 bytes).
        assert_eq!(nve_image_cache_trim(cache, MemoryPressureLevel::Moderate as u8), 1);
        assert_eq!(nve_image_cache_stats(cache, &mut entries, &mut bytes), 1);
        assert!(bytes <= 2048, "Moderate trim expected <= 2048 bytes, got {bytes}");
        assert_eq!(entries, 2);

        // Background trims to <= 25% (1024 bytes; 0 on iOS).
        assert_eq!(nve_image_cache_trim(cache, MemoryPressureLevel::Background as u8), 1);
        assert_eq!(nve_image_cache_stats(cache, &mut entries, &mut bytes), 1);
        let expected_bg = MemoryPressureLevel::Background.trim_target_bytes(4096);
        assert!(bytes <= expected_bg, "Background trim expected <= {expected_bg}, got {bytes}");

        nve_image_cache_destroy(cache);
    }
}
