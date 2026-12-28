//! Latency benchmarks for `nativeview-icons-lucide`: typed `IconId` resolution, `StaticIconPack`
//! lookup, and `IconId::by_name`.

#[cfg(not(target_arch = "wasm32"))]
use std::hint::black_box;

#[cfg(not(target_arch = "wasm32"))]
use criterion::{criterion_group, criterion_main, Criterion};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_icons_lucide::{get, lookup, IconId, SEARCH};

#[cfg(not(target_arch = "wasm32"))]
fn bench_lucide(c: &mut Criterion) {
    c.bench_function("icons_lucide_get_typed_id", |b| {
        b.iter(|| black_box(get(black_box(SEARCH))));
    });

    c.bench_function("icons_lucide_lookup_short_name", |b| {
        b.iter(|| black_box(lookup(black_box("search"))));
    });

    c.bench_function("icons_lucide_by_name_binary_search", |b| {
        b.iter(|| black_box(IconId::by_name(black_box("lucide:chevron-down"))));
    });
}

#[cfg(not(target_arch = "wasm32"))]
criterion_group!(benches, bench_lucide);
#[cfg(not(target_arch = "wasm32"))]
criterion_main!(benches);

#[cfg(target_arch = "wasm32")]
fn main() {}
