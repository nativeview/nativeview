//! Criterion micro-benchmark comparing cached/lookup `ServiceSlots`, Direct C-ABI
//! (`DirectHapticsClient`), and fenced Zero-Waste Wire (`WireHapticsClient` +
//! `dispatch_haptics_wire`) for `nativeview-haptics`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use criterion::{criterion_group, BenchmarkId, Criterion};
    use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
    use nativeview_abi::{
        EventBatchBuf, EventFlags, InteractionEvent, NodeId, NvModStatus, SurfaceId, SurfaceToken,
        TimestampUs, NV_POINTER_TYPE_TOUCH,
    };
    use nativeview_haptics::spec::wire::{dispatch_haptics_wire, WireHapticsClient};
    use nativeview_haptics::{
        box_haptics_host_ops, dispatch_haptic_event, pack_haptic_trigger, DirectHapticsClient,
        Haptic, HapticStyle, HapticTrigger, HapticsBackend, HapticsBatch, HapticsService,
        ImpactStyle,
        InteractionHaptic, MemoryHaptics, NotificationHaptic, PressHaptic,
    };
    use nativeview_host_services::ServiceSlotsBuilder;
    use nativeview_store::{ChangeSet, NodeStore};
    use nativeview_tables::tables::Interaction;

    #[derive(Default)]
    struct BenchHaptics {
        pulses: AtomicUsize,
    }

    impl HapticsBackend for BenchHaptics {
        #[inline(never)]
        fn impact(&self, style: ImpactStyle) -> Result<(), NvModStatus> {
            self.pulses.fetch_add(style as usize, Ordering::Relaxed);
            Ok(())
        }

        #[inline(never)]
        fn notification(&self, kind: NotificationHaptic) -> Result<(), NvModStatus> {
            self.pulses.fetch_add(kind as usize, Ordering::Relaxed);
            Ok(())
        }

        #[inline(never)]
        fn selection(&self) -> Result<(), NvModStatus> {
            self.pulses.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }

        #[inline(never)]
        fn interaction(&self, kind: InteractionHaptic) -> Result<(), NvModStatus> {
            self.pulses.fetch_add(kind as usize, Ordering::Relaxed);
            Ok(())
        }

        #[inline(never)]
        fn prepare(&self, style: HapticStyle) -> Result<(), NvModStatus> {
            self.pulses.fetch_add(style as usize, Ordering::Relaxed);
            Ok(())
        }
    }

    struct FencedWireTransport(Arc<BenchHaptics>);

    impl ByteTransport for FencedWireTransport {
        #[inline(never)]
        fn call_sync(
            &self,
            service_id: u32,
            method_id: u32,
            req: &[u8],
            on_reply: &mut dyn FnMut(&[u8]),
        ) -> Result<(), TransportError> {
            let _ = black_box(service_id);
            dispatch_haptics_wire(&self.0, black_box(method_id), black_box(req), |reply| {
                on_reply(black_box(reply));
            })
        }

        fn call_async(
            &self,
            _service_id: u32,
            _method_id: u32,
            _req: &[u8],
            on_done: TransportDoneFn,
        ) {
            on_done(Err(TransportError::Unsupported));
        }
    }

    fn bench_haptics(c: &mut Criterion) {
        let backend = Arc::new(BenchHaptics::default());
        let slots = ServiceSlotsBuilder::new()
            .set::<HapticsService>(Arc::new(HapticsService::new(backend.clone())))
            .build();
        let cached = slots.get::<HapticsService>().expect("slot");
        let owned_ops = box_haptics_host_ops(backend.clone());
        let direct = DirectHapticsClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
            .expect("valid host ops");
        let wire = WireHapticsClient::new(FencedWireTransport(backend.clone()));

        let mut g = c.benchmark_group("haptics_impact");
        g.bench_function("service_slots_cached", |b| {
            b.iter(|| {
                cached.impact(black_box(ImpactStyle::Medium)).expect("impact");
                black_box(backend.pulses.load(Ordering::Relaxed))
            });
        });
        g.bench_function("service_slots_lookup", |b| {
            b.iter(|| {
                let svc = slots.get::<HapticsService>().expect("slot");
                svc.impact(black_box(ImpactStyle::Medium)).expect("impact");
                black_box(backend.pulses.load(Ordering::Relaxed))
            });
        });
        g.bench_function("direct_c_abi", |b| {
            b.iter(|| {
                direct.impact(black_box(ImpactStyle::Medium)).expect("impact");
                black_box(backend.pulses.load(Ordering::Relaxed))
            });
        });
        g.bench_function("zero_waste_wire", |b| {
            b.iter(|| {
                wire.impact(black_box(ImpactStyle::Medium)).expect("impact");
                black_box(backend.pulses.load(Ordering::Relaxed))
            });
        });
        g.finish();

        let mut g2 = c.benchmark_group("haptics_selection");
        g2.bench_function("service_slots_cached", |b| {
            b.iter(|| {
                cached.selection().expect("selection");
                black_box(backend.pulses.load(Ordering::Relaxed))
            });
        });
        g2.bench_function("service_slots_lookup", |b| {
            b.iter(|| {
                let svc = slots.get::<HapticsService>().expect("slot");
                svc.selection().expect("selection");
                black_box(backend.pulses.load(Ordering::Relaxed))
            });
        });
        g2.bench_function("direct_c_abi", |b| {
            b.iter(|| {
                direct.selection().expect("selection");
                black_box(backend.pulses.load(Ordering::Relaxed))
            });
        });
        g2.bench_function("zero_waste_wire", |b| {
            b.iter(|| {
                wire.selection().expect("selection");
                black_box(backend.pulses.load(Ordering::Relaxed))
            });
        });
        g2.finish();

        // Batch burst sweep N in {1, 16, 64, 256} (lock-free & mutex-backed single-lock)
        let mut gb = c.benchmark_group("haptics_batch_burst");
        let styles: Vec<ImpactStyle> = (0..=255u8)
            .map(|i| match i % 5 {
                0 => ImpactStyle::Light,
                1 => ImpactStyle::Medium,
                2 => ImpactStyle::Heavy,
                3 => ImpactStyle::Soft,
                _ => ImpactStyle::Rigid,
            })
            .collect();
        let mut reusable = HapticsBatch::with_capacity(1024);
        for n in [1usize, 16, 64, 256] {
            let slice = &styles[..n];
            gb.bench_with_input(BenchmarkId::new("direct_loop", n), &slice, |b, ops| {
                b.iter(|| {
                    for &s in black_box(*ops) {
                        direct.impact(s).expect("impact");
                    }
                    black_box(backend.pulses.load(Ordering::Relaxed))
                });
            });
            gb.bench_with_input(BenchmarkId::new("batch_stack", n), &slice, |b, ops| {
                b.iter(|| {
                    direct
                        .batch(|batch| {
                            for &s in black_box(*ops) {
                                batch.impact(s);
                            }
                        })
                        .expect("batch");
                    black_box(backend.pulses.load(Ordering::Relaxed))
                });
            });
            gb.bench_with_input(BenchmarkId::new("batch_reusable", n), &slice, |b, ops| {
                b.iter(|| {
                    reusable.reset_batch();
                    for &s in black_box(*ops) {
                        reusable.impact(s);
                    }
                    direct.submit_batch(&reusable).expect("submit");
                    black_box(backend.pulses.load(Ordering::Relaxed))
                });
            });
            gb.bench_with_input(BenchmarkId::new("wire_loop", n), &slice, |b, ops| {
                b.iter(|| {
                    for &s in black_box(*ops) {
                        wire.impact(s).expect("impact");
                    }
                    black_box(backend.pulses.load(Ordering::Relaxed))
                });
            });
            gb.bench_with_input(BenchmarkId::new("wire_batch", n), &slice, |b, ops| {
                b.iter(|| {
                    reusable.reset_batch();
                    for &s in black_box(*ops) {
                        reusable.impact(s);
                    }
                    wire.submit_batch(&reusable).expect("wire submit");
                    black_box(backend.pulses.load(Ordering::Relaxed))
                });
            });
        }
        // Single-lock vs per-op Mutex comparison at N = 64
        let mem = Arc::new(MemoryHaptics::new());
        let mem_ops = box_haptics_host_ops(mem);
        let mem_direct = DirectHapticsClient::from_owned_ops(&mem_ops, SurfaceToken::NULL)
            .expect("mem host ops");
        let s64 = &styles[..64];
        gb.bench_function("mutex_direct_loop_64", |b| {
            b.iter(|| {
                for &s in black_box(s64) {
                    mem_direct.impact(s).expect("impact");
                }
            });
        });
        gb.bench_function("mutex_batch_single_lock_64", |b| {
            b.iter(|| {
                mem_direct
                    .batch(|batch| {
                        for &s in black_box(s64) {
                            batch.impact(s);
                        }
                    })
                    .expect("batch");
            });
        });
        gb.finish();

        // Declarative press -> host op latency (sparse `nv.haptic` probe + disabled check + host op).
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let btn = tx.create();
        tx.edit::<Interaction>(btn).listeners(InteractionEvent::Press.into());
        tx.edit::<Haptic>(btn).packed(pack_haptic_trigger(
            0,
            HapticTrigger::PressActivate,
            Some(PressHaptic::Selection),
        ));
        tx.set_children(NodeId::ROOT, &[btn]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        let mut press_batch = EventBatchBuf::with_capacity(1, 0);
        press_batch.push_press(SurfaceId::ROOT, btn, TimestampUs(1), 1.0, 1.0);
        let press_ev = press_batch.as_validated().iter().next().expect("press");
        let mut down_batch = EventBatchBuf::with_capacity(1, 0);
        down_batch.push_pointer_ex(
            SurfaceId::ROOT,
            btn,
            TimestampUs(1),
            InteractionEvent::PointerDown,
            1.0,
            1.0,
            1,
            1,
            NV_POINTER_TYPE_TOUCH,
            EventFlags::EMPTY,
        );
        let down_ev = down_batch.as_validated().iter().next().expect("down");

        let mut gp = c.benchmark_group("haptics_press_interceptor");
        gp.bench_function("press_to_backend", |b| {
            b.iter(|| {
                black_box(dispatch_haptic_event(
                    black_box(&store),
                    black_box(&press_ev),
                    backend.as_ref(),
                ));
            });
        });
        gp.bench_function("press_to_direct_c_abi", |b| {
            b.iter(|| {
                black_box(dispatch_haptic_event(
                    black_box(&store),
                    black_box(&press_ev),
                    &direct,
                ));
            });
        });
        gp.bench_function("pointer_down_prepare_direct_c_abi", |b| {
            b.iter(|| {
                black_box(dispatch_haptic_event(
                    black_box(&store),
                    black_box(&down_ev),
                    &direct,
                ));
            });
        });
        gp.finish();
    }

    criterion_group!(benches, bench_haptics);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
