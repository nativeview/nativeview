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

    #[cfg(target_os = "macos")]
    {
        use nativeview_text::{ShapedRuns, TextAlign};
        let mut db = cosmic_text::fontdb::Database::new();
        if db.load_font_file("/System/Library/Fonts/SFNS.ttf").is_err() {
            return;
        }
        let engine = CosmicTextEngine::with_locale_and_db("en-US", db);
        let mut runs = ShapedRuns::default();
        c.bench_function("text/shape_variable_size_pair", |b| {
            b.iter(|| {
                for size in [12.0, 48.0] {
                    engine.shape_runs(black_box(sample), size, 400, TextAlign::Left, Some(320.0), 0.0, &mut runs);
                    black_box(&runs);
                }
            });
        });
    }
}

criterion_group!(benches, bench_text_measure);
criterion_main!(benches);
