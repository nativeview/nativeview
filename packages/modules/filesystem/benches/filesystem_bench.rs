//! Criterion micro-benchmark comparing ServiceSlots, Direct C-ABI (`DirectFilesystemClient`),
//! and Zero-Waste Wire (`WireFilesystemClient` + `dispatch_filesystem_wire`) for `nve-filesystem`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
    use nve_abi::{NveModStatus, SurfaceToken};
    use nve_filesystem::generated::wire::{dispatch_filesystem_wire, WireFilesystemClient};
    use nve_filesystem::generated::FilesystemBackend as GeneratedFilesystemBackend;
    use nve_filesystem::{
        box_filesystem_backend_host_ops, DirectFilesystemClient, FilePickerOptions,
        FilesystemBackend, SaveFileOptions, StandardPathKind,
    };
    use nve_host_services::{ServiceError, ServiceSlotsBuilder};

    #[derive(Default)]
    struct BenchFilesystem;

    impl FilesystemBackend for BenchFilesystem {
        #[inline]
        fn standard_path(&self, kind: StandardPathKind) -> Result<String, ServiceError> {
            Ok(match kind {
                StandardPathKind::Data => "/nve/data".to_owned(),
                StandardPathKind::Cache => "/nve/cache".to_owned(),
                StandardPathKind::Config => "/nve/config".to_owned(),
                StandardPathKind::Temp => "/nve/tmp".to_owned(),
                StandardPathKind::Documents => "/nve/docs".to_owned(),
                StandardPathKind::Downloads => "/nve/downloads".to_owned(),
            })
        }

        #[inline]
        fn pick_files(&self, _opts: &FilePickerOptions) -> Result<Vec<String>, ServiceError> {
            Ok(Vec::new())
        }

        #[inline]
        fn save_file(&self, _opts: &SaveFileOptions) -> Result<Option<String>, ServiceError> {
            Ok(None)
        }
    }

    struct GenAdapter(Arc<BenchFilesystem>);

    impl GeneratedFilesystemBackend for GenAdapter {
        #[inline]
        fn standard_path(&self, kind: StandardPathKind) -> Result<String, NveModStatus> {
            self.0.standard_path(kind).map_err(NveModStatus::from)
        }
        #[inline]
        fn pick_files(&self, opts: FilePickerOptions) -> Result<Vec<String>, NveModStatus> {
            self.0.pick_files(&opts).map_err(NveModStatus::from)
        }
        #[inline]
        fn save_file(&self, opts: SaveFileOptions) -> Result<Option<String>, NveModStatus> {
            self.0.save_file(&opts).map_err(NveModStatus::from)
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
            dispatch_filesystem_wire(&self.0, method_id, req, on_reply)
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
        let owned_ops = box_filesystem_backend_host_ops(backend.clone());
        let direct = DirectFilesystemClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
            .expect("valid host ops");
        let wire = WireFilesystemClient::new(InlineWireTransport(GenAdapter(backend)));

        let mut g = c.benchmark_group("filesystem_save_file_empty");
        g.bench_function("service_slots", |b| {
            let opts = SaveFileOptions::default();
            b.iter(|| {
                let svc = slots.get::<dyn FilesystemBackend>().expect("slot");
                black_box(svc.save_file(black_box(&opts)).expect("save_file"))
            });
        });
        g.bench_function("direct_c_abi", |b| {
            b.iter(|| {
                black_box(
                    direct
                        .save_file(black_box(SaveFileOptions::default()))
                        .expect("save_file"),
                )
            });
        });
        g.bench_function("zero_waste_wire", |b| {
            b.iter(|| {
                black_box(
                    wire.save_file(black_box(SaveFileOptions::default()))
                        .expect("save_file"),
                )
            });
        });
        g.finish();

        let mut g2 = c.benchmark_group("filesystem_standard_path");
        g2.bench_function("service_slots", |b| {
            b.iter(|| {
                let svc = slots.get::<dyn FilesystemBackend>().expect("slot");
                black_box(
                    svc.standard_path(black_box(StandardPathKind::Cache))
                        .expect("standard_path"),
                )
            });
        });
        g2.bench_function("direct_c_abi", |b| {
            b.iter(|| {
                black_box(
                    direct
                        .standard_path(black_box(StandardPathKind::Cache))
                        .expect("standard_path"),
                )
            });
        });
        g2.bench_function("zero_waste_wire", |b| {
            b.iter(|| {
                black_box(
                    wire.standard_path(black_box(StandardPathKind::Cache))
                        .expect("standard_path"),
                )
            });
        });
        g2.finish();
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
