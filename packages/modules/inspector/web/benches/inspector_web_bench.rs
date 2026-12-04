use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_web::WebBackend;
use nativeview_inspector_web::{InspectorFlags, WebBackendInspectorExt};

fn bench_inspector_web_idle(c: &mut Criterion) {
    let mut group = c.benchmark_group("inspector_web");
    let mut backend = WebBackend::new();
    group.bench_function("flags_when_off", |b| {
        b.iter(|| black_box(backend.inspector_flags().bits()));
    });
    group.bench_function("toggle_on_off", |b| {
        b.iter(|| {
            backend.set_inspector_flags(InspectorFlags::ALL);
            backend.set_inspector_flags(InspectorFlags::NONE);
            black_box(backend.inspector_flags().bits())
        });
    });
    group.finish();
}

criterion_group!(benches, bench_inspector_web_idle);
criterion_main!(benches);
