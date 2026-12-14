//! Zero-allocation guard (`CountingAlloc`) for `libnv_companion_android` steady-state runtime
//! lookup and JNI lock-free guest-active checks.

use nativeview_abi::{NvStrSlice, NV_RUNTIME_ABI_VERSION};
use nativeview_test_support::measure_allocs;
use nv_companion_android::bridge::Java_io_github_nativeview_companion_NvCompanionBridge_nativeIsGuestActive;
use nv_companion_android::jni_sys::{JLong, JNI_FALSE};
use nv_companion_android::{
    nv_companion_create, nv_companion_destroy, nv_runtime_get_interface,
};

nativeview_test_support::install_counting_allocator!();

#[test]
fn android_companion_jni_guest_active_and_runtime_lookup_are_zero_alloc() {
    let ((), ctrl) = measure_allocs(|| {
        let b = std::hint::black_box(Box::new([7u64; 4]));
        drop(b);
    });
    assert!(ctrl.allocs >= 1, "positive control must record >= 1 alloc");

    // SAFETY: Empty UTF-8 slice creates an in-memory Companion handle.
    let handle = unsafe { nv_companion_create(NvStrSlice::from_str(""), 0) };
    assert!(!handle.is_null());
    let jhandle = handle as usize as JLong;

    let ((), stats) = measure_allocs(|| {
        for _ in 0..100 {
            let api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
            assert!(!api.is_null());
            // SAFETY: `jhandle` is live; `nativeIsGuestActive` does not dereference `env`/`cls`.
            let active = unsafe {
                Java_io_github_nativeview_companion_NvCompanionBridge_nativeIsGuestActive(
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    jhandle,
                )
            };
            assert_eq!(active, JNI_FALSE);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "nv_runtime_get_interface + nativeIsGuestActive must allocate 0 times (got {stats:?})"
    );

    // SAFETY: `handle` created above, freed once.
    unsafe { nv_companion_destroy(handle) };
}
