//! Zero-allocation guard (`CountingAlloc`) for unified `nv_companion_runtime` C ABI lookup and
//! lock-free guest-active checks.

use nativeview_abi::{NvStrSlice, NV_RUNTIME_ABI_VERSION};
use nativeview_test_support::measure_allocs;
use nv_companion_runtime::{
    nv_companion_create, nv_companion_destroy, nv_companion_is_guest_active,
    nv_runtime_get_interface,
};

nativeview_test_support::install_counting_allocator!();

#[test]
fn unified_runtime_and_companion_c_api_queries_are_zero_alloc() {
    let ((), ctrl) = measure_allocs(|| {
        let b = std::hint::black_box(Box::new([3u64; 4]));
        drop(b);
    });
    assert!(ctrl.allocs >= 1, "positive control must record >= 1 alloc");

    // SAFETY: Empty UTF-8 slice creates an in-memory Companion handle.
    let handle = unsafe { nv_companion_create(NvStrSlice::from_str(""), 0) };
    assert!(!handle.is_null());

    let ((), stats) = measure_allocs(|| {
        for _ in 0..100 {
            let api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
            assert!(!api.is_null());
            // SAFETY: `handle` is live for this loop.
            assert_eq!(unsafe { nv_companion_is_guest_active(handle) }, 0);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "nv_runtime_get_interface + nv_companion_is_guest_active must allocate 0 times (got {stats:?})"
    );

    // SAFETY: `handle` created above, destroyed once.
    unsafe { nv_companion_destroy(handle) };
}
