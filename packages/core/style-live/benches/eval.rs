//! Benchmarks compiling and evaluating live style expressions (`nativeview-style-live`).

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_codec::{NvDecode, NvEncode};
use nativeview_style::{StyleEnv, ThemeValues, TypedStyle};
use nativeview_style_live::{class_program, Expr};

fn bench_style_live(c: &mut Criterion) {
    let classes = "flex-row items-center gap-3 px-4 py-2 rounded-lg bg-primary text-primary-foreground hover:opacity-90";
    let program = class_program(classes).expect("valid classes");
    let wire = program.encode_to_vec().expect("encode program");
    let theme = ThemeValues::default();
    let env = StyleEnv::default();

    let mut group = c.benchmark_group("style_live");
    group.bench_function("compile_classes", |b| {
        b.iter(|| black_box(class_program(black_box(classes)).expect("compile")));
    });
    group.bench_function("decode_and_apply", |b| {
        b.iter(|| {
            let decoded = Expr::decode_exact(black_box(&wire)).expect("decode");
            black_box(decoded.apply(TypedStyle::new(), &theme, &env).expect("apply"))
        });
    });
    group.bench_function("apply_program", |b| {
        b.iter(|| black_box(program.apply(TypedStyle::new(), &theme, &env).expect("apply")));
    });
    group.finish();
}

criterion_group!(benches, bench_style_live);
criterion_main!(benches);
