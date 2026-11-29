//! Criterion micro-benchmark comparing cached/lookup `ServiceSlots`, Direct C-ABI
//! (`DirectLinkingClient`), and fenced Zero-Waste Wire (`WireLinkingClient` +
//! `dispatch_linking_wire`) for `nve-linking`.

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
    use nve_host_services::{ServiceError, ServiceSlotsBuilder};
    use nve_linking::generated::wire::{dispatch_linking_wire, WireLinkingClient};
    use nve_linking::generated::LinkingBackend as GeneratedLinkingBackend;
    use nve_linking::{
        box_linking_backend_host_ops, validate_url, DirectLinkingClient, LinkingBackend,
    };

    #[derive(Default)]
    struct BenchLinking {
        opened: AtomicUsize,
    }

    impl LinkingBackend for BenchLinking {
        #[inline(never)]
        fn open_url(&self, url: &str) -> Result<(), ServiceError> {
            validate_url(url)?;
            self.opened.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }

        #[inline(never)]
        fn can_open_url(&self, url: &str) -> Result<bool, ServiceError> {
            validate_url(url)?;
            Ok(url.starts_with("https:") || url.starts_with("http:"))
        }

        #[inline(never)]
        fn initial_url(&self) -> Result<Option<String>, ServiceError> {
            Ok(None)
        }

        #[inline(never)]
        fn take_pending_url(&self) -> Result<Option<String>, ServiceError> {
            Ok(None)
        }
    }

    struct GenAdapter(Arc<BenchLinking>);

    impl GeneratedLinkingBackend for GenAdapter {
        #[inline]
        fn open_url(&self, url: &str) -> Result<(), NveModStatus> {
            validate_url(url).map_err(NveModStatus::from)?;
            self.0.open_url(url).map_err(NveModStatus::from)
        }
        #[inline]
        fn can_open_url(&self, url: &str) -> Result<bool, NveModStatus> {
            validate_url(url).map_err(NveModStatus::from)?;
            self.0.can_open_url(url).map_err(NveModStatus::from)
        }
        #[inline]
        fn initial_url(&self) -> Result<Option<String>, NveModStatus> {
            self.0.initial_url().map_err(NveModStatus::from)
        }
        #[inline]
        fn take_pending_url(&self) -> Result<Option<String>, NveModStatus> {
            self.0.take_pending_url().map_err(NveModStatus::from)
        }
    }

    struct FencedWireTransport(GenAdapter);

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
            dispatch_linking_wire(&self.0, black_box(method_id), black_box(req), |reply| {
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

    fn bench_linking(c: &mut Criterion) {
        let backend = Arc::new(BenchLinking::default());
        let slots = ServiceSlotsBuilder::new()
            .set::<dyn LinkingBackend>(backend.clone())
            .build();
        let cached = slots.get::<dyn LinkingBackend>().expect("slot");
        let owned_ops = box_linking_backend_host_ops(backend.clone());
        let direct = DirectLinkingClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
            .expect("valid host ops");
        let wire = WireLinkingClient::new(FencedWireTransport(GenAdapter(backend.clone())));

        let mut g = c.benchmark_group("linking_can_open_url");
        g.bench_function("service_slots_cached", |b| {
            b.iter(|| {
                black_box(
                    cached
                        .can_open_url(black_box("https://nve.dev/docs"))
                        .expect("can_open_url"),
                )
            });
        });
        g.bench_function("service_slots_lookup", |b| {
            b.iter(|| {
                let svc = slots.get::<dyn LinkingBackend>().expect("slot");
                black_box(
                    svc.can_open_url(black_box("https://nve.dev/docs"))
                        .expect("can_open_url"),
                )
            });
        });
        g.bench_function("direct_c_abi", |b| {
            b.iter(|| {
                black_box(
                    direct
                        .can_open_url(black_box("https://nve.dev/docs"))
                        .expect("can_open_url"),
                )
            });
        });
        g.bench_function("zero_waste_wire", |b| {
            b.iter(|| {
                black_box(
                    wire.can_open_url(black_box("https://nve.dev/docs"))
                        .expect("can_open_url"),
                )
            });
        });
        g.finish();

        let mut g2 = c.benchmark_group("linking_open_url");
        g2.bench_function("service_slots_cached", |b| {
            b.iter(|| {
                cached
                    .open_url(black_box("https://nve.dev/docs"))
                    .expect("open_url");
                black_box(backend.opened.load(Ordering::Relaxed))
            });
        });
        g2.bench_function("service_slots_lookup", |b| {
            b.iter(|| {
                let svc = slots.get::<dyn LinkingBackend>().expect("slot");
                svc.open_url(black_box("https://nve.dev/docs"))
                    .expect("open_url");
                black_box(backend.opened.load(Ordering::Relaxed))
            });
        });
        g2.bench_function("direct_c_abi", |b| {
            b.iter(|| {
                direct
                    .open_url(black_box("https://nve.dev/docs"))
                    .expect("open_url");
                black_box(backend.opened.load(Ordering::Relaxed))
            });
        });
        g2.bench_function("zero_waste_wire", |b| {
            b.iter(|| {
                wire.open_url(black_box("https://nve.dev/docs"))
                    .expect("open_url");
                black_box(backend.opened.load(Ordering::Relaxed))
            });
        });
        g2.finish();
    }

    criterion_group!(benches, bench_linking);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
