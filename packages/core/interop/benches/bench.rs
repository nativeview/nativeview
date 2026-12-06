//! Criterion micro-benchmarks for `nativeview-interop`: `SurfaceOrchestrator` lookup/churn and
//! `NvChannelBus` dispatch.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::SurfaceId;
    use nativeview_interop::{
        ChannelPayload, FrameworkKind, NvChannelBus, SurfaceEnvironment, SurfaceOrchestrator,
    };

    fn bench_surface_orchestrator(c: &mut Criterion) {
        let mut orch = SurfaceOrchestrator::new();
        let mut ids = Vec::with_capacity(1_000);
        for i in 0..1_000 {
            let id = orch
                .register_root(FrameworkKind::Nv, format!("S{i}"), SurfaceEnvironment::default())
                .expect("register bench root surface");
            ids.push(id);
        }
        c.bench_function("interop_surface_orchestrator_get_1000", |b| {
            b.iter(|| {
                let mut sum = 0usize;
                for &sid in &ids {
                    if let Some(rec) = orch.get(black_box(sid)) {
                        sum += rec.component_name.len();
                    }
                }
                black_box(sum)
            });
        });

        let env = SurfaceEnvironment::default();
        {
            let mut group = c.benchmark_group("interop_surface_orchestrator_churn");
            group.throughput(criterion::Throughput::Elements(64));
            group.bench_function("register_destroy_64_cycles", |b| {
                b.iter_batched(
                    || {
                        let mut churn_orch = SurfaceOrchestrator::new();
                        // Warm 1 cycle in setup so `slots` and `free` buffers are hot (`drain_events` takes the event Vec).
                        let warm_id = churn_orch
                            .register_root(FrameworkKind::Nv, "Warm", env.clone())
                            .expect("register warm churn surface");
                        let _ = churn_orch
                            .destroy_surface(warm_id)
                            .expect("destroy warm churn surface");
                        let _ = churn_orch.drain_events();
                        churn_orch
                    },
                    |mut churn_orch| {
                        let mut total = 0usize;
                        // Stay strictly below the 255-generation slot retirement ceiling so the
                        // benchmark measures steady-state O(1) recycle without Vec growth skew.
                        for _ in 0..64 {
                            let id = churn_orch
                                .register_root(FrameworkKind::Nv, "Churn", black_box(env.clone()))
                                .expect("register churn surface");
                            let torn = churn_orch
                                .destroy_surface(black_box(id))
                                .expect("destroy churn surface");
                            total += torn.len() + churn_orch.drain_events().len();
                        }
                        // Return `churn_orch` so its `Drop` is excluded from the timed measurement.
                        (churn_orch, black_box(total))
                    },
                    criterion::BatchSize::SmallInput,
                );
            });
            group.finish();
        }
    }

    fn bench_channel_bus(c: &mut Criterion) {
        let mut bus = NvChannelBus::new();
        let received = Arc::new(AtomicUsize::new(0));
        let received_cb = Arc::clone(&received);
        let _sub = bus
            .subscribe("bench.theme", Some(SurfaceId::ROOT), false, move |msg| {
                received_cb.fetch_add(msg.payload.as_bytes().len(), Ordering::Relaxed);
            })
            .expect("valid bench channel subscription");
        let payload = ChannelPayload::from_slice(&[1u8, 2, 3, 4, 5, 6, 7, 8]);

        c.bench_function("interop_channel_bus_publish_bytes", |b| {
            b.iter(|| {
                let delivered = bus
                    .publish_bytes("bench.theme", None, black_box(payload.clone()), false)
                    .expect("valid bench publish");
                black_box((delivered, received.load(Ordering::Relaxed)))
            });
        });
    }

    criterion_group!(
        benches,
        bench_surface_orchestrator,
        bench_channel_bus
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
