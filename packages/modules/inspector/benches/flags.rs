use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_inspector::{InspectorFlags, InspectorHeatTracker};

fn bench_inspector_flags(c: &mut Criterion) {
    let mut group = c.benchmark_group("inspector_spec");
    group.bench_function("flags_toggle", |b| {
        let mut f = InspectorFlags::ALL;
        b.iter(|| {
            f = f.toggle(InspectorFlags::PICKER_MODE);
            black_box(f.bits())
        });
    });
    group.bench_function("heat_decay_idle", |b| {
        let mut heat = InspectorHeatTracker::default();
        b.iter(|| black_box(heat.decay_frame()));
    });
    group.finish();
}

criterion_group!(benches, bench_inspector_flags);
criterion_main!(benches);
