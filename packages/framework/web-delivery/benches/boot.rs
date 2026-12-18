//! Server-side boot markup per HTML response: RFC 8288 Early Hints `Link` header, `<head>` boot
//! tags, and the `Available-Dictionary` lookup for `.wasm` delta delivery.

#[path = "../tests/common/mod.rs"]
mod common;

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_web_delivery::boot_plan::WebBootPlan;

fn bench_boot_plan(c: &mut Criterion) {
    let manifest = common::bundle();
    let plan = WebBootPlan::from_manifest(&manifest, "/docs/")
        .with_preconnect_url("https://api.example.com/v1", Some("https://example.com"))
        .with_favicon("/favicon.svg");
    c.bench_function("early_hints_link_header/2_chunks_wasm_preconnect", |b| {
        b.iter(|| black_box(plan.early_hints_link_header()));
    });
    c.bench_function("head_html/2_chunks_wasm_preconnect", |b| {
        b.iter(|| black_box(plan.head_html()));
    });
    let wanted = "3".repeat(64);
    c.bench_function("find_dictionary/4_dictionaries", |b| {
        b.iter(|| black_box(manifest.find_dictionary(black_box(&wanted))));
    });
}

criterion_group!(benches, bench_boot_plan);
criterion_main!(benches);
