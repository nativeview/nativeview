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
    use nativeview_filesystem::{
        box_filesystem_host_ops, AccessMode, DirectFilesystemClient, FilePickerOptions,
        FilesystemAsyncBackend, FilesystemBackend, FilesystemCapabilities, FilesystemService,
        GrantState, SaveFileOptions, StandardPathKind,
    };
    use nativeview_host_services::ServiceSlotsBuilder;

    #[derive(Default)]
    struct BenchFilesystem;

    impl FilesystemBackend for BenchFilesystem {
        #[inline(never)]
        fn capabilities(&self) -> Result<FilesystemCapabilities, NvModStatus> {
            Ok(FilesystemCapabilities {
                supports_app_storage: true,
                supports_user_dirs: true,
                supports_pick_files: true,
                supports_pick_directories: true,
                supports_save_in_place: true,
                supports_file_io: true,
                supports_persistable_grants: true,
                supports_raw_paths: true,
            })
        }

        #[inline(never)]
        fn standard_path(&self, kind: StandardPathKind) -> Result<String, NvModStatus> {
            Ok(match kind {
                StandardPathKind::Data => "/nv/data".to_owned(),
                StandardPathKind::Cache => "/nv/cache".to_owned(),
                StandardPathKind::Config => "/nv/config".to_owned(),
                StandardPathKind::Temp => "/nv/tmp".to_owned(),
                StandardPathKind::Documents => "/nv/docs".to_owned(),
                StandardPathKind::Downloads => "/nv/downloads".to_owned(),
            })
        }
    }

    impl FilesystemAsyncBackend for BenchFilesystem {
        fn pick_files(
            &self,
            _opts: FilePickerOptions,
            on_done: Box<dyn FnOnce(Result<Vec<String>, NvModStatus>) + Send>,
        ) -> Option<u64> {
            on_done(Ok(Vec::new()));
            None
        }

        fn save_file(
            &self,
            _opts: SaveFileOptions,
            on_done: Box<dyn FnOnce(Result<Option<String>, NvModStatus>) + Send>,
        ) -> Option<u64> {
            on_done(Ok(None));
            None
        }

        fn read_file(
            &self,
            _uri: &str,
            on_done: Box<dyn FnOnce(Result<Vec<u8>, NvModStatus>) + Send>,
        ) -> Option<u64> {
            on_done(Ok(Vec::new()));
            None
        }

        fn write_file(
            &self,
            _uri: &str,
            _data: &[u8],
            on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
        ) -> Option<u64> {
            on_done(Ok(()));
            None
        }

        fn delete_file(
            &self,
            _uri: &str,
            on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
        ) -> Option<u64> {
            on_done(Ok(()));
            None
        }

        fn persist_grant(
            &self,
            uri: &str,
            _mode: AccessMode,
            on_done: Box<dyn FnOnce(Result<String, NvModStatus>) + Send>,
        ) -> Option<u64> {
            on_done(Ok(uri.to_owned()));
            None
        }

        fn resolve_grant(
            &self,
            token: &str,
            on_done: Box<dyn FnOnce(Result<String, NvModStatus>) + Send>,
        ) -> Option<u64> {
            on_done(Ok(token.to_owned()));
            None
        }

        fn check_grant(
            &self,
            _uri: &str,
            _mode: AccessMode,
            on_done: Box<dyn FnOnce(Result<GrantState, NvModStatus>) + Send>,
        ) -> Option<u64> {
            on_done(Ok(GrantState::Granted));
            None
        }

        fn request_grant(
            &self,
            _uri: &str,
            _mode: AccessMode,
            on_done: Box<dyn FnOnce(Result<GrantState, NvModStatus>) + Send>,
        ) -> Option<u64> {
            on_done(Ok(GrantState::Granted));
            None
        }

        fn release_grant(
            &self,
            _token: &str,
            on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
        ) -> Option<u64> {
            on_done(Ok(()));
            None
        }
    }

    struct FencedWireTransport(Arc<BenchFilesystem>);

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
            dispatch_filesystem_wire(&*self.0, black_box(method_id), black_box(req), |reply| {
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
            .set::<FilesystemService>(Arc::new(FilesystemService::new(backend.clone())))
            .build();
        let cached = slots.get::<FilesystemService>().expect("slot");
        let owned_ops = box_filesystem_host_ops(backend.clone());
        let direct = DirectFilesystemClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
            .expect("valid host ops");
        let wire = WireFilesystemClient::new(FencedWireTransport(backend));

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
                let svc = slots.get::<FilesystemService>().expect("slot");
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

        let mut cg = c.benchmark_group("filesystem_capabilities");
        cg.bench_function("service_slots_cached", |b| {
            b.iter(|| black_box(cached.capabilities().expect("capabilities")));
        });
        cg.bench_function("direct_c_abi", |b| {
            b.iter(|| black_box(direct.capabilities().expect("capabilities")));
        });
        cg.bench_function("zero_waste_wire", |b| {
            b.iter(|| black_box(wire.capabilities().expect("capabilities")));
        });
        cg.finish();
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
