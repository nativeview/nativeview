//! Criterion benchmarks for zero-allocation `MemoryPressureHub::notify` across 0, 8, and 64
//! registered participants.

use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_resources::{
    MemoryPressureHub, MemoryPressureLevel, MemoryTrimOutcome, MemoryTrimParticipant,
};

struct NoopParticipant;

impl MemoryTrimParticipant for NoopParticipant {
    fn name(&self) -> &'static str {
        "noop"
    }

    fn trim_memory(&self, _level: MemoryPressureLevel) -> MemoryTrimOutcome {
        MemoryTrimOutcome {
            bytes_freed: 128,
            entries_evicted: 1,
        }
    }
}

fn hub_with(n: usize) -> Arc<MemoryPressureHub> {
    let hub = MemoryPressureHub::new();
    for _ in 0..n {
        hub.register(Arc::new(NoopParticipant));
    }
    hub
}

fn bench_memory_pressure_notify(c: &mut Criterion) {
    let hub0 = hub_with(0);
    let hub8 = hub_with(8);
    let hub64 = hub_with(64);

    c.bench_function("memory_pressure_notify_0_participants", |b| {
        b.iter(|| black_box(hub0.notify(black_box(MemoryPressureLevel::Moderate))));
    });

    c.bench_function("memory_pressure_notify_8_participants", |b| {
        b.iter(|| black_box(hub8.notify(black_box(MemoryPressureLevel::Background))));
    });

    c.bench_function("memory_pressure_notify_64_participants", |b| {
        b.iter(|| black_box(hub64.notify(black_box(MemoryPressureLevel::Critical))));
    });
}

criterion_group!(benches, bench_memory_pressure_notify);
criterion_main!(benches);
