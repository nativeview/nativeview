//! Criterion benchmarks for the Tier-1 Core Controls hot paths (pure, zero-allocation):
//!
//! - `core_controls/slider_quantize_10k`: 10k `SliderRange::quantize` ticks (`step=0.1`).
//! - `core_controls/slider_value_from_norm_10k`: 10k captured-drag samples (`step=3`, `0..10`).
//! - `core_controls/typeahead_match_1k_unicode`: Unicode-folded prefix search over 1k labels.
//! - `core_controls/radio_nav_1k`: wrapping `radio_nav_index` across 1k options (½ disabled).
//!
//! Allocation counts for the same paths are asserted in `tests/core_controls_alloc_tests.rs`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::Criterion;
    use nativeview_ui::{radio_nav_index, ListOption, SliderRange, TypeaheadBuffer};

    /// 1k labels mixing Latin, Greek, Cyrillic and CJK so case folding is exercised.
    pub fn unicode_options(n: usize) -> Vec<ListOption> {
        const STEMS: [&str; 6] = ["Ελληνικά", "Русский", "Übung", "東京", "Rust", "Émile"];
        (0..n)
            .map(|i| {
                let label = format!("{} {i}", STEMS[i % STEMS.len()]);
                ListOption::new(format!("v{i}"), label).disabled(i % 2 == 1)
            })
            .collect()
    }

    pub fn bench(c: &mut Criterion) {
        let mut g = c.benchmark_group("core_controls");
        g.bench_function("slider_quantize_10k", |b| {
            b.iter(|| {
                let mut acc = 0.0;
                for i in 0..10_000 {
                    let raw = f64::from(i) * 0.000_137;
                    acc += SliderRange::new(0.0, 1.0, black_box(0.1)).quantize(black_box(raw));
                }
                acc
            })
        });
        g.bench_function("slider_value_from_norm_10k", |b| {
            b.iter(|| {
                let mut acc = 0.0;
                for i in 0..10_000 {
                    let norm = (i as f32) * 0.000_13 - 0.15;
                    acc += SliderRange::new(0.0, 10.0, black_box(3.0)).value_from_norm(black_box(norm), false);
                }
                acc
            })
        });
        let opts = unicode_options(1_000);
        let mut buf = TypeaheadBuffer::new();
        for k in ["ε", "λ", "λ"] {
            buf.push_key(k, 0);
        }
        g.bench_function("typeahead_match_1k_unicode", |b| {
            b.iter(|| {
                black_box(&buf).match_option(
                    black_box(&opts),
                    Some(998),
                    |o| o.label.as_str(),
                    |o| o.disabled,
                )
            })
        });
        g.bench_function("radio_nav_1k", |b| {
            b.iter(|| radio_nav_index(black_box(&opts), Some(998), black_box("ArrowDown"), false))
        });
        g.finish();
    }
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_group!(benches, native::bench);
#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(benches);
