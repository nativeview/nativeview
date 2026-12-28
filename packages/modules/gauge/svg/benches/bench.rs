//! Criterion benchmark for `nativeview-gauge-svg` registry setup and gauge export.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_backend_svg::SvgTableRegistry;
use nativeview_gauge_svg::register;

fn bench_gauge_svg(c: &mut Criterion) {
    c.bench_function("gauge_svg/register_registry", |b| {
        b.iter(|| {
            let mut reg = SvgTableRegistry::default();
            register(black_box(&mut reg));
            black_box(reg)
        })
    });
}

criterion_group!(benches, bench_gauge_svg);
criterion_main!(benches);
