//! Criterion micro-benchmark comparing cached/lookup `ServiceSlots`, Direct C-ABI
//! (`DirectSecureStoreClient`), and fenced Zero-Waste Wire (`WireSecureStoreClient` +
//! `dispatch_secure_store_wire`) for `nativeview-secure-store`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
    use nativeview_abi::{NvModStatus, SurfaceToken};
    use nativeview_host_services::{ServiceError, ServiceSlotsBuilder};
    use nativeview_secure_store::spec::wire::{dispatch_secure_store_wire, WireSecureStoreClient};
    use nativeview_secure_store::spec::SecureStoreBackend as GeneratedSecureStoreBackend;
    use nativeview_secure_store::{
        box_secure_store_backend_host_ops, validate_key, DirectSecureStoreClient,
        SecureStoreBackend,
    };

    #[derive(Default)]
    struct BenchSecureStore {
        ops: AtomicUsize,
    }

    impl SecureStoreBackend for BenchSecureStore {
        #[inline(never)]
        fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, ServiceError> {
            validate_key(service, account)?;
            self.ops.fetch_add(1, Ordering::Relaxed);
            Ok(None)
        }

        #[inline(never)]
        fn set(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), ServiceError> {
            validate_key(service, account)?;
            self.ops.fetch_add(secret.len(), Ordering::Relaxed);
            Ok(())
        }

        #[inline(never)]
        fn delete(&self, service: &str, account: &str) -> Result<bool, ServiceError> {
            validate_key(service, account)?;
            self.ops.fetch_add(1, Ordering::Relaxed);
            Ok(true)
        }
    }

    struct GenAdapter(Arc<BenchSecureStore>);

    impl GeneratedSecureStoreBackend for GenAdapter {
        #[inline]
        fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, NvModStatus> {
            validate_key(service, account).map_err(NvModStatus::from)?;
            self.0.get(service, account).map_err(NvModStatus::from)
        }
        #[inline]
        fn set(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), NvModStatus> {
            validate_key(service, account).map_err(NvModStatus::from)?;
            self.0
                .set(service, account, secret)
                .map_err(NvModStatus::from)
        }
        #[inline]
        fn delete(&self, service: &str, account: &str) -> Result<bool, NvModStatus> {
            validate_key(service, account).map_err(NvModStatus::from)?;
            self.0.delete(service, account).map_err(NvModStatus::from)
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
            dispatch_secure_store_wire(&self.0, black_box(method_id), black_box(req), |reply| {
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

    fn bench_secure_store(c: &mut Criterion) {
        let backend = Arc::new(BenchSecureStore::default());
        let slots = ServiceSlotsBuilder::new()
            .set::<dyn SecureStoreBackend>(backend.clone())
            .build();
        let cached = slots.get::<dyn SecureStoreBackend>().expect("slot");
        let owned_ops = box_secure_store_backend_host_ops(backend.clone());
        let direct = DirectSecureStoreClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
            .expect("valid host ops");
        let wire = WireSecureStoreClient::new(FencedWireTransport(GenAdapter(backend.clone())));

        let mut g = c.benchmark_group("secure_store_delete");
        g.bench_function("service_slots_cached", |b| {
            b.iter(|| {
                black_box(
                    cached
                        .delete(black_box("app.nv"), black_box("token"))
                        .expect("delete"),
                )
            });
        });
        g.bench_function("service_slots_lookup", |b| {
            b.iter(|| {
                let svc = slots.get::<dyn SecureStoreBackend>().expect("slot");
                black_box(svc.delete(black_box("app.nv"), black_box("token")).expect("delete"))
            });
        });
        g.bench_function("direct_c_abi", |b| {
            b.iter(|| {
                black_box(
                    direct
                        .delete(black_box("app.nv"), black_box("token"))
                        .expect("delete"),
                )
            });
        });
        g.bench_function("zero_waste_wire", |b| {
            b.iter(|| {
                black_box(
                    wire.delete(black_box("app.nv"), black_box("token"))
                        .expect("delete"),
                )
            });
        });
        g.finish();

        let mut g2 = c.benchmark_group("secure_store_set");
        g2.bench_function("service_slots_cached", |b| {
            b.iter(|| {
                cached
                    .set(
                        black_box("app.nv"),
                        black_box("token"),
                        black_box(b"s3cr3t-jwt"),
                    )
                    .expect("set");
                black_box(backend.ops.load(Ordering::Relaxed))
            });
        });
        g2.bench_function("service_slots_lookup", |b| {
            b.iter(|| {
                let svc = slots.get::<dyn SecureStoreBackend>().expect("slot");
                svc.set(
                    black_box("app.nv"),
                    black_box("token"),
                    black_box(b"s3cr3t-jwt"),
                )
                .expect("set");
                black_box(backend.ops.load(Ordering::Relaxed))
            });
        });
        g2.bench_function("direct_c_abi", |b| {
            b.iter(|| {
                direct
                    .set(
                        black_box("app.nv"),
                        black_box("token"),
                        black_box(b"s3cr3t-jwt"),
                    )
                    .expect("set");
                black_box(backend.ops.load(Ordering::Relaxed))
            });
        });
        g2.bench_function("zero_waste_wire", |b| {
            b.iter(|| {
                wire.set(
                    black_box("app.nv"),
                    black_box("token"),
                    black_box(b"s3cr3t-jwt"),
                )
                .expect("set");
                black_box(backend.ops.load(Ordering::Relaxed))
            });
        });
        g2.finish();
    }

    criterion_group!(benches, bench_secure_store);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
