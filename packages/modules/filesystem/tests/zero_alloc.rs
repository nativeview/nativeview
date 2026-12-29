//! Per-thread `CountingAlloc` zero-allocation guard for `nativeview-filesystem` across
//! `ServiceSlots`, Direct C-ABI (`DirectFilesystemClient`), and Zero-Waste Wire dispatch.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_filesystem::spec::wire::{dispatch_filesystem_wire, WireFilesystemClient};
use nativeview_filesystem::{
    box_filesystem_host_ops, AccessMode, DirectFilesystemClient, DroppedFile, FilePickerOptions,
    FilesystemAsyncBackend, FilesystemBackend, FilesystemCapabilities, FilesystemService,
    GrantState, SaveFileOptions, StandardPathKind,
};
use nativeview_host_services::ServiceSlotsBuilder;

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

struct NoAllocFilesystem;

impl FilesystemBackend for NoAllocFilesystem {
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

    fn standard_path(&self, _kind: StandardPathKind) -> Result<String, NvModStatus> {
        Err(NvModStatus::NotFound)
    }
}

impl FilesystemAsyncBackend for NoAllocFilesystem {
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
        on_done(Err(NvModStatus::NotFound));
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
        _uri: &str,
        _mode: AccessMode,
        on_done: Box<dyn FnOnce(Result<String, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }

    fn resolve_grant(
        &self,
        _token: &str,
        on_done: Box<dyn FnOnce(Result<String, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }

    fn check_grant(
        &self,
        _uri: &str,
        _mode: AccessMode,
        on_done: Box<dyn FnOnce(Result<GrantState, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Ok(GrantState::Unsupported));
        None
    }

    fn request_grant(
        &self,
        _uri: &str,
        _mode: AccessMode,
        on_done: Box<dyn FnOnce(Result<GrantState, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Ok(GrantState::Unsupported));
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

struct InlineWireTransport(Arc<NoAllocFilesystem>);

impl ByteTransport for InlineWireTransport {
    fn call_sync(
        &self,
        _service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        dispatch_filesystem_wire(&*self.0, method_id, req, on_reply)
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

#[test]
fn filesystem_service_slots_direct_c_abi_and_wire_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let backend = Arc::new(NoAllocFilesystem);
    let slots = ServiceSlotsBuilder::new()
        .set::<FilesystemService>(Arc::new(FilesystemService::new(backend.clone())))
        .build();
    let owned_ops = box_filesystem_host_ops(backend.clone());
    let direct = DirectFilesystemClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireFilesystemClient::new(InlineWireTransport(backend));

    let (_, allocs) = count_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<FilesystemService>().unwrap();
            assert!(svc.capabilities().unwrap().supports_file_io);
            assert!(direct.capabilities().unwrap().supports_file_io);
            assert!(wire.capabilities().unwrap().supports_file_io);

            assert_eq!(
                svc.standard_path(black_box(StandardPathKind::Cache)),
                Err(NvModStatus::NotFound)
            );

            assert_eq!(
                direct.standard_path(black_box(StandardPathKind::Cache)),
                Err(NvModStatus::NotFound)
            );
            assert_eq!(
                wire.standard_path(black_box(StandardPathKind::Cache)),
                Err(NvModStatus::NotFound)
            );
        }
    });
    assert_eq!(
        allocs, 0,
        "filesystem steady-state ServiceSlots/Direct/Wire dispatch must do 0 heap allocations"
    );
}

#[test]
fn dropped_file_stream_steady_state_chunks_are_zero_alloc() {
    let data = vec![0xABu8; 4096];
    let mut stream = DroppedFile::from_bytes(data, 4096).unwrap().into_stream(256);

    let (total_bytes, allocs) = count_allocs(|| {
        let mut total = 0usize;
        while let Some(chunk) = stream.next_chunk_sync().unwrap() {
            total += black_box(chunk).len();
        }
        total
    });

    assert_eq!(total_bytes, 4096);
    assert_eq!(
        allocs, 0,
        "DroppedFileStream::next_chunk_sync must do 0 heap allocations per chunk"
    );
}
