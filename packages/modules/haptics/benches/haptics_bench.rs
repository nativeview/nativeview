//! Criterion micro-benchmark comparing ServiceSlots, Direct C-ABI (`DirectHapticsClient`),
//! and Zero-Waste Wire (`WireHapticsClient` + `dispatch_haptics_wire`) for `nve-haptics`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
    use nve_abi::{NveModStatus, SurfaceToken};
    use nve_haptics::generated::wire::{dispatch_haptics_wire, WireHapticsClient};
    use nve_haptics::generated::HapticsBackend as GeneratedHapticsBackend;
    use nve_haptics::{
        box_haptics_backend_host_ops, DirectHapticsClient, HapticsBackend, ImpactStyle,
        NotificationHaptic,
    };
    use nve_host_services::{ServiceError, ServiceSlotsBuilder};

    #[derive(Default)]
    struct BenchHaptics {
        pulses: AtomicUsize,
    }

    impl HapticsBackend for BenchHaptics {
        #[inline]
        fn impact(&self, style: ImpactStyle) -> Result<(), ServiceError> {
            self.pulses.fetch_add(style as usize, Ordering::Relaxed);
            Ok(())
        }

        #[inline]
        fn notification(&self, kind: NotificationHaptic) -> Result<(), ServiceError> {
            self.pulses.fetch_add(kind as usize, Ordering::Relaxed);
            Ok(())
        }

        #[inline]
        fn selection(&self) -> Result<(), ServiceError> {
            self.pulses.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }

    struct GenAdapter(Arc<BenchHaptics>);

    impl GeneratedHapticsBackend for GenAdapter {
        #[inline]
        fn impact(&self, style: ImpactStyle) -> Result<(), NveModStatus> {
            self.0.impact(style).map_err(NveModStatus::from)
        }
        #[inline]
        fn notification(&self, kind: NotificationHaptic) -> Result<(), NveModStatus> {
            self.0.notification(kind).map_err(NveModStatus::from)
        }
        #[inline]
        fn selection(&self) -> Result<(), NveModStatus> {
            self.0.selection().map_err(NveModStatus::from)
        }
    }

    struct InlineWireTransport(GenAdapter);

    impl ByteTransport for InlineWireTransport {
        #[inline]
        fn call_sync(
            &self,
            _service_id: u32,
            method_id: u32,
            req: &[u8],
            on_reply: &mut dyn FnMut(&[u8]),
        ) -> Result<(), TransportError> {
            dispatch_haptics_wire(&self.0, method_id, req, on_reply)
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
            .set::<dyn HapticsBackend>(backend.clone())
            .build();
        let owned_ops = box_haptics_backend_host_ops(backend.clone());
        let direct = DirectHapticsClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
            .expect("valid host ops");
        let wire = WireHapticsClient::new(InlineWireTransport(GenAdapter(backend)));

        let mut g = c.benchmark_group("haptics_impact");
        g.bench_function("service_slots", |b| {
            b.iter(|| {
                let svc = slots.get::<dyn HapticsBackend>().expect("slot");
                svc.impact(black_box(ImpactStyle::Medium)).expect("impact")
            });
        });
        g.bench_function("direct_c_abi", |b| {
            b.iter(|| direct.impact(black_box(ImpactStyle::Medium)).expect("impact"));
        });
        g.bench_function("zero_waste_wire", |b| {
            b.iter(|| wire.impact(black_box(ImpactStyle::Medium)).expect("impact"));
        });
        g.finish();

        let mut g2 = c.benchmark_group("haptics_selection");
        g2.bench_function("service_slots", |b| {
            b.iter(|| {
                let svc = slots.get::<dyn HapticsBackend>().expect("slot");
                svc.selection().expect("selection")
            });
        });
        g2.bench_function("direct_c_abi", |b| {
            b.iter(|| direct.selection().expect("selection"));
        });
        g2.bench_function("zero_waste_wire", |b| {
            b.iter(|| wire.selection().expect("selection"));
        });
        g2.finish();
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
