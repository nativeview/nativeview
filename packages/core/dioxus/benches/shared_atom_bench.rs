use std::hint::black_box;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use nativeview_abi::SurfaceId;
use nativeview_dioxus::{SharedAtom, SharedAtomBridge};
use nativeview_engine::WakeBridge;

fn bench_shared_atom_wake(c: &mut Criterion) {
    let mut group = c.benchmark_group("shared_atom/cross_surface_wake");
    for subscribers in [1usize, 4, 16] {
        let atom = SharedAtom::from_value(0u64);
        let mut bridges = Vec::with_capacity(subscribers);
        let mut wakes = Vec::with_capacity(subscribers);
        for i in 1..=(subscribers as u32) {
            let hits = Arc::new(AtomicUsize::new(0));
            let wake = Arc::new(WakeBridge::new());
            let hits_c = hits.clone();
            wake.set_sink(Arc::new(move || {
                hits_c.fetch_add(1, Ordering::Relaxed);
            }));
            let bridge = SharedAtomBridge::new(SurfaceId::new(i, 0));
            bridge.set_wake_bridge(Some(wake.clone()));
            atom.subscribe_bridge(&bridge, Arc::new(AtomicU64::new(0)));
            wakes.push(wake);
            bridges.push(bridge);
        }
        let mut counter = 0u64;
        group.bench_with_input(
            BenchmarkId::from_parameter(subscribers),
            &subscribers,
            |b, _| {
                b.iter(|| {
                    counter = counter.wrapping_add(1);
                    atom.set(black_box(counter));
                    for wake in &wakes {
                        black_box(wake.take_pending());
                    }
                });
            },
        );
        drop(bridges);
    }
    group.finish();
}

criterion_group!(benches, bench_shared_atom_wake);
criterion_main!(benches);
