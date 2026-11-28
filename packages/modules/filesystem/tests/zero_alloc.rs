//! Per-thread `CountingAlloc` zero-allocation guard for `nve-filesystem` across
//! `ServiceSlots`, Direct C-ABI (`DirectFilesystemClient`), and Zero-Waste Wire dispatch.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::Arc;

use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{NveModStatus, SurfaceToken};
use nve_filesystem::generated::wire::{dispatch_filesystem_wire, WireFilesystemClient};
use nve_filesystem::generated::FilesystemBackend as GeneratedFilesystemBackend;
use nve_filesystem::{
    box_filesystem_backend_host_ops, dispatch_host_service, DirectFilesystemClient,
    FilePickerOptions, FilesystemBackend, FilesystemClient, SaveFileOptions, StandardPathKind,
    METHOD_SAVE_FILE, SERVICE_FILESYSTEM,
};
use nve_host_services::{
    HandlerReply, HostEvent, HostServiceProvider, InvokeResult, ServiceError, ServiceSlotsBuilder,
};

struct CountingAlloc;

thread_local! {
    static TRACK_THREAD: Cell<bool> = const { Cell::new(false) };
    static THREAD_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: Delegates directly to `System` while counting heap allocations on the tracked thread.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = TRACK_THREAD.try_with(|flag| {
            if flag.get() {
                let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get() + 1));
            }
        });
        // SAFETY: Forwarded unchanged to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` and `layout` came from `System::alloc`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn count_thread_allocs<F: FnOnce() -> R, R>(f: F) -> (R, usize) {
    THREAD_ALLOCS.with(|c| c.set(0));
    TRACK_THREAD.with(|flag| flag.set(true));
    let out = f();
    TRACK_THREAD.with(|flag| flag.set(false));
    (out, THREAD_ALLOCS.with(|c| c.get()))
}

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
    fn standard_path(&self, kind: StandardPathKind) -> Result<String, NveModStatus> {
        self.0.standard_path(kind).map_err(NveModStatus::from)
    }
    fn pick_files(&self, opts: FilePickerOptions) -> Result<Vec<String>, NveModStatus> {
        self.0.pick_files(&opts).map_err(NveModStatus::from)
    }
    fn save_file(&self, opts: SaveFileOptions) -> Result<Option<String>, NveModStatus> {
        self.0.save_file(&opts).map_err(NveModStatus::from)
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

struct WireOnlyProvider(Arc<NoAllocFilesystem>);

impl HostServiceProvider for WireOnlyProvider {
    fn invoke_raw_with_id(
        &self,
        service_id: u32,
        method_id: u32,
        _request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        if service_id != SERVICE_FILESYSTEM {
            return Err(ServiceError::Unsupported);
        }
        match dispatch_host_service(self.0.as_ref(), method_id, request)? {
            HandlerReply::Ready(buf) => Ok(InvokeResult::Ready(buf)),
            HandlerReply::Pending => Err(ServiceError::Unsupported),
        }
    }

    fn channel_publish(&self, _: u32, _: bool, _: &[u8]) -> Result<(), ServiceError> {
        Ok(())
    }

    fn poll_host_events(&self) -> Vec<HostEvent> {
        Vec::new()
    }
}

#[test]
fn filesystem_service_slots_direct_c_abi_and_wire_are_zero_alloc() {
    let (_, probe) = count_thread_allocs(|| black_box(Box::new(1u8)));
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
    let wire = WireFilesystemClient::new(InlineWireTransport(GenAdapter(backend.clone())));
    let wire_provider = WireOnlyProvider(backend.clone());
    let client = FilesystemClient::new(&wire_provider);

    let empty_save_wire = nve_abi::codec::with_stack_writer::<64, _>(
        |w| SaveFileOptions::default().encode_wire(w),
        |b| b.to_vec(),
    )
    .unwrap();

    let (_, allocs) = count_thread_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<dyn FilesystemBackend>().unwrap();
            assert_eq!(svc.save_file(&SaveFileOptions::default()).unwrap(), None);
            assert!(svc.pick_files(&FilePickerOptions::default()).unwrap().is_empty());

            assert_eq!(direct.save_file(SaveFileOptions::default()).unwrap(), None);
            assert!(direct.pick_files(FilePickerOptions::default()).unwrap().is_empty());

            assert_eq!(wire.save_file(SaveFileOptions::default()).unwrap(), None);
            assert!(wire.pick_files(FilePickerOptions::default()).unwrap().is_empty());

            assert_eq!(client.save_file(&SaveFileOptions::default()).unwrap(), None);
            assert!(client.pick_files(&FilePickerOptions::default()).unwrap().is_empty());

            let HandlerReply::Ready(buf) = dispatch_host_service(
                backend.as_ref(),
                METHOD_SAVE_FILE,
                black_box(&empty_save_wire),
            )
            .unwrap() else {
                panic!("expected Ready");
            };
            assert!(buf.is_inline());
            assert_eq!(buf.as_slice(), &[0u8]);
        }
    });
    assert_eq!(
        allocs, 0,
        "filesystem steady-state ServiceSlots/Direct/Wire/HostServiceByteTransport dispatch must do 0 heap allocations"
    );
}
