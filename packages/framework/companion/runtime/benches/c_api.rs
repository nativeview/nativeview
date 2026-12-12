//! Criterion benchmark exercising the unified `nv_companion_runtime` C ABI exports
//! (`nv_runtime_get_interface` + `nv_companion_is_guest_active`).

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{NvStrSlice, NV_RUNTIME_ABI_VERSION};
use nv_companion_runtime::{
    nv_companion_create, nv_companion_destroy, nv_companion_is_guest_active,
    nv_runtime_get_interface,
};

fn bench_unified_c_api(c: &mut Criterion) {
    // SAFETY: Empty UTF-8 slice creates an in-memory Companion handle.
    let handle = unsafe { nv_companion_create(NvStrSlice::from_str(""), 0) };
    assert!(!handle.is_null());

    c.bench_function("companion_runtime/get_interface_and_is_guest_active", |b| {
        b.iter(|| {
            let api = nv_runtime_get_interface(black_box(NV_RUNTIME_ABI_VERSION));
            // SAFETY: `handle` remains live for the duration of the benchmark group.
            let active = unsafe { nv_companion_is_guest_active(black_box(handle)) };
            black_box((!api.is_null(), active));
        });
    });

    // SAFETY: `handle` created above, freed once.
    unsafe { nv_companion_destroy(handle) };
}

criterion_group!(benches, bench_unified_c_api);
criterion_main!(benches);
