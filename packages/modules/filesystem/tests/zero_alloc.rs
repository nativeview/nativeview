//! Per-thread `CountingAlloc` zero-allocation guard for `nativeview-filesystem` across
//! `ServiceSlots`, Direct C-ABI (`DirectFilesystemClient`), and Zero-Waste Wire dispatch.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_filesystem::spec::wire::{dispatch_filesystem_wire, WireFilesystemClient};
use nativeview_filesystem::spec::FilesystemBackend as GeneratedFilesystemBackend;
use nativeview_filesystem::{
    box_filesystem_backend_host_ops, DirectFilesystemClient, FilePickerOptions, FilesystemBackend,
    SaveFileOptions, StandardPathKind,
};
use nativeview_host_services::{ServiceError, ServiceSlotsBuilder};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

struct NoAllocFilesystem;

impl FilesystemBackend for NoAllocFilesystem {
    fn standard_path(&self, _kind: StandardPathKind) -> Result<String, ServiceError> {
        Err(ServiceError::NotFound)
    }

    fn pick_files(&self, _opts: &FilePickerOptions) -> Result<Vec<String>, ServiceError> {
        Ok(Vec::new())
    }

    fn save_file(&self, _opts: &SaveFileOptions) -> Result<Option<String>, ServiceError> {
        Ok(None)
    }
}

struct GenAdapter(Arc<NoAllocFilesystem>);

impl GeneratedFilesystemBackend for GenAdapter {
    fn standard_path(&self, kind: StandardPathKind) -> Result<String, NvModStatus> {
        self.0.standard_path(kind).map_err(NvModStatus::from)
    }
}

struct InlineWireTransport(GenAdapter);

impl ByteTransport for InlineWireTransport {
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

#[test]
fn filesystem_service_slots_direct_c_abi_and_wire_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let backend = Arc::new(NoAllocFilesystem);
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn FilesystemBackend>(backend.clone())
        .build();
    let owned_ops = box_filesystem_backend_host_ops(backend.clone());
    let direct = DirectFilesystemClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireFilesystemClient::new(InlineWireTransport(GenAdapter(backend)));

    let (_, allocs) = count_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<dyn FilesystemBackend>().unwrap();
            assert_eq!(
                svc.standard_path(black_box(StandardPathKind::Cache)),
                Err(ServiceError::NotFound)
            );
            assert_eq!(svc.save_file(&SaveFileOptions::default()).unwrap(), None);
            assert!(svc.pick_files(&FilePickerOptions::default()).unwrap().is_empty());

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
