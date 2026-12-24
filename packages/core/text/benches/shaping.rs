//! Criterion benchmarks for `CosmicTextEngine` warm-cache and cold text measurement.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_text::CosmicTextEngine;

fn bench_text_measure(c: &mut Criterion) {
    let engine = CosmicTextEngine::new_without_system_fonts();
    let sample = "Native View Engine shapes and caches paragraphs deterministically.";

    // Prewarm the measure cache once for the steady-state hit benchmark.
    let _ = engine.measure_text(sample, 15.0, Some(320.0));

    c.bench_function("text/measure_cache_hit", |b| {
        b.iter(|| {
            black_box(engine.measure_text(
                black_box(sample),
                black_box(15.0),
                black_box(Some(320.0)),
            ))
        });
    });

    c.bench_function("text/measure_uncached_bitmap", |b| {
        b.iter(|| {
            black_box(engine.measure_text_uncached(
                black_box(sample),
                black_box(15.0),
                black_box(400),
                black_box(Some(320.0)),
            ))
        });
    });
}

criterion_group!(benches, bench_text_measure);
criterion_main!(benches);
