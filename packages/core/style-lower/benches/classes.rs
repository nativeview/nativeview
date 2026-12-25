//! Benchmarks lowering utility class strings to `TypedStyle` builder tokens.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_style_lower::{class_statements, compile_tw_lit};

fn bench_style_lower(c: &mut Criterion) {
    let classes = "flex-row items-center gap-3 px-4 py-2 rounded-lg bg-primary text-primary-foreground hover:opacity-90";
    let lit: syn::LitStr = syn::parse_str(&format!("\"{classes}\"")).expect("valid lit");

    let mut group = c.benchmark_group("style_lower");
    group.bench_function("class_statements", |b| {
        b.iter(|| black_box(class_statements(black_box(classes)).expect("lower")));
    });
    group.bench_function("compile_tw_lit", |b| {
        b.iter(|| black_box(compile_tw_lit(black_box(&lit), false).expect("compile")));
    });
    group.finish();
}

criterion_group!(benches, bench_style_lower);
criterion_main!(benches);
