//! Criterion benchmark exercising the unified `libnv_companion_android` runtime + JNI fast path
//! (`nv_runtime_get_interface` and `NvCompanionBridge.nativeIsGuestActive`).

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{NvStrSlice, NV_RUNTIME_ABI_VERSION};
use nv_companion_android::bridge::Java_io_github_nativeview_companion_NvCompanionBridge_nativeIsGuestActive;
use nv_companion_android::jni_sys::JLong;
use nv_companion_android::{
    nv_companion_create, nv_companion_destroy, nv_runtime_get_interface,
};

fn bench_android_companion_jni(c: &mut Criterion) {
    // SAFETY: Empty UTF-8 slice creates an in-memory Companion handle.
    let handle = unsafe { nv_companion_create(NvStrSlice::from_str(""), 0) };
    assert!(!handle.is_null());
    let jhandle = handle as usize as JLong;

    c.bench_function("companion_android/get_interface_and_jni_is_guest_active", |b| {
        b.iter(|| {
            let api = nv_runtime_get_interface(black_box(NV_RUNTIME_ABI_VERSION));
            // SAFETY: `jhandle` is live; `nativeIsGuestActive` does not dereference `env`/`cls`.
            let active = unsafe {
                Java_io_github_nativeview_companion_NvCompanionBridge_nativeIsGuestActive(
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    black_box(jhandle),
                )
            };
            black_box((!api.is_null(), active));
        });
    });

    // SAFETY: `handle` created above, freed once.
    unsafe { nv_companion_destroy(handle) };
}

criterion_group!(benches, bench_android_companion_jni);
criterion_main!(benches);
