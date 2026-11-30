//! Relayout frames at ~10k nodes (100 columns x 99 leaves), toggling the viewport between two
//! widths: without `Responsive` rows, with rows whose results stay put, and with rows flipping
//! every leaf's `box_kinds`. `frame` times resize + tick (layout + publish); `publish` sums the
//! runtime's own `publish_us` metric per frame, the cost `SceneDelta::record` lives in.

use std::hint::black_box;
use std::time::Duration;

use criterion::{criterion_group, criterion_main, Criterion};

#[path = "../tests/box_kinds_tree/mod.rs"]
mod box_kinds_tree;
use box_kinds_tree::{build, relayout, Gate, NARROW, WIDE};

fn bench_box_kinds(c: &mut Criterion) {
    let mut group = c.benchmark_group("box_kinds_relayout_10k");
    for (name, gate) in [("plain", Gate::None), ("responsive_stable", Gate::Stable), ("responsive_flip", Gate::Flip)] {
        let (mut rt, _) = build(100, 99, gate);
        let mut wide = false;
        group.bench_function(format!("frame/{name}"), |b| {
            b.iter(|| {
                wide = !wide;
                relayout(&mut rt, if wide { WIDE } else { NARROW });
                black_box(&rt);
            });
        });
        group.bench_function(format!("publish/{name}"), |b| {
            b.iter_custom(|iters| {
                let mut total = Duration::ZERO;
                for _ in 0..iters {
                    wide = !wide;
                    relayout(&mut rt, if wide { WIDE } else { NARROW });
                    total += Duration::from_micros(rt.metrics().expect("metrics").publish_us);
                }
                total
            });
        });
    }
    group.finish();
}

criterion_group!(benches, bench_box_kinds);
criterion_main!(benches);
