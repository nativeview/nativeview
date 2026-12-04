//! Criterion micro-benchmark comparing cached/lookup `ServiceSlots`, Direct C-ABI
//! (`DirectFilesystemClient`), and fenced Zero-Waste Wire (`WireFilesystemClient` +
//! `dispatch_filesystem_wire`) for `nativeview-filesystem`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
    use nativeview_abi::{NvModStatus, SurfaceToken};
    use nativeview_filesystem::spec::wire::{dispatch_filesystem_wire, WireFilesystemClient};
    use nativeview_filesystem::spec::FilesystemBackend as GeneratedFilesystemBackend;
    use nativeview_filesystem::{
        box_filesystem_backend_host_ops, DirectFilesystemClient, FilePickerOptions,
        FilesystemBackend, SaveFileOptions, StandardPathKind,
    };
    use nativeview_host_services::{ServiceError, ServiceSlotsBuilder};

    #[derive(Default)]
    struct BenchFilesystem;

    impl FilesystemBackend for BenchFilesystem {
        #[inline(never)]
        fn standard_path(&self, kind: StandardPathKind) -> Result<String, ServiceError> {
            Ok(match kind {
                StandardPathKind::Data => "/nv/data".to_owned(),
                StandardPathKind::Cache => "/nv/cache".to_owned(),
                StandardPathKind::Config => "/nv/config".to_owned(),
                StandardPathKind::Temp => "/nv/tmp".to_owned(),
                StandardPathKind::Documents => "/nv/docs".to_owned(),
                StandardPathKind::Downloads => "/nv/downloads".to_owned(),
            })
        }

        #[inline(never)]
        fn pick_files(&self, _opts: &FilePickerOptions) -> Result<Vec<String>, ServiceError> {
            Ok(Vec::new())
        }

        #[inline(never)]
        fn save_file(&self, _opts: &SaveFileOptions) -> Result<Option<String>, ServiceError> {
            Ok(None)
        }
    }

    struct GenAdapter(Arc<BenchFilesystem>);

    impl GeneratedFilesystemBackend for GenAdapter {
        fn standard_path(&self, kind: StandardPathKind) -> Result<String, NvModStatus> {
            self.0.standard_path(kind).map_err(NvModStatus::from)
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
            dispatch_filesystem_wire(&self.0, black_box(method_id), black_box(req), |reply| {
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

    fn bench_filesystem(c: &mut Criterion) {
        let backend = Arc::new(BenchFilesystem);
        let slots = ServiceSlotsBuilder::new()
            .set::<dyn FilesystemBackend>(backend.clone())
            .build();
        let cached = slots.get::<dyn FilesystemBackend>().expect("slot");
        let owned_ops = box_filesystem_backend_host_ops(backend.clone());
        let direct = DirectFilesystemClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
            .expect("valid host ops");
        let wire = WireFilesystemClient::new(FencedWireTransport(GenAdapter(backend)));

        let mut g = c.benchmark_group("filesystem_standard_path");
        g.bench_function("service_slots_cached", |b| {
            b.iter(|| {
                black_box(
                    cached
                        .standard_path(black_box(StandardPathKind::Cache))
                        .expect("standard_path"),
                )
            });
        });
        g.bench_function("service_slots_lookup", |b| {
            b.iter(|| {
                let svc = slots.get::<dyn FilesystemBackend>().expect("slot");
                black_box(
                    svc.standard_path(black_box(StandardPathKind::Cache))
                        .expect("standard_path"),
                )
            });
        });
        g.bench_function("direct_c_abi", |b| {
            b.iter(|| {
                black_box(
                    direct
                        .standard_path(black_box(StandardPathKind::Cache))
                        .expect("standard_path"),
                )
            });
        });
        g.bench_function("zero_waste_wire", |b| {
            b.iter(|| {
                black_box(
                    wire.standard_path(black_box(StandardPathKind::Cache))
                        .expect("standard_path"),
                )
            });
        });
        g.finish();
    }

    criterion_group!(benches, bench_filesystem);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
