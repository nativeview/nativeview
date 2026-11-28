//! Per-thread `CountingAlloc` zero-allocation guard for `nve-clipboard` across
//! `ServiceSlots`, Direct C-ABI (`DirectClipboardClient`), and Zero-Waste Wire dispatch.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{NveModStatus, SurfaceToken};
use nve_clipboard::generated::wire::{dispatch_clipboard_wire, WireClipboardClient};
use nve_clipboard::generated::ClipboardBackend as GeneratedClipboardBackend;
use nve_clipboard::{
    box_clipboard_backend_host_ops, dispatch_host_service, ClipboardBackend, ClipboardClient,
    DirectClipboardClient, METHOD_CLEAR, METHOD_HAS_TEXT, METHOD_READ_TEXT, METHOD_WRITE_TEXT,
    SERVICE_CLIPBOARD,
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

#[derive(Default)]
struct NoAllocClipboard {
    has: AtomicBool,
}

impl ClipboardBackend for NoAllocClipboard {
    fn read_text(&self) -> Result<Option<String>, ServiceError> {
        Ok(None)
    }

    fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        self.has.store(!text.is_empty(), Ordering::Relaxed);
        Ok(())
    }

    fn has_text(&self) -> Result<bool, ServiceError> {
        Ok(self.has.load(Ordering::Relaxed))
    }

    fn clear(&self) -> Result<(), ServiceError> {
        self.has.store(false, Ordering::Relaxed);
        Ok(())
    }
}

struct GenAdapter(Arc<NoAllocClipboard>);

impl GeneratedClipboardBackend for GenAdapter {
    fn read_text(&self) -> Result<Option<String>, NveModStatus> {
        self.0.read_text().map_err(NveModStatus::from)
    }
    fn write_text(&self, text: &str) -> Result<(), NveModStatus> {
        self.0.write_text(text).map_err(NveModStatus::from)
    }
    fn has_text(&self) -> Result<bool, NveModStatus> {
        self.0.has_text().map_err(NveModStatus::from)
    }
    fn clear(&self) -> Result<(), NveModStatus> {
        self.0.clear().map_err(NveModStatus::from)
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
        dispatch_clipboard_wire(&self.0, method_id, req, on_reply)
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

struct WireOnlyProvider(Arc<NoAllocClipboard>);

impl HostServiceProvider for WireOnlyProvider {
    fn invoke_raw_with_id(
        &self,
        service_id: u32,
        method_id: u32,
        _request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        if service_id != SERVICE_CLIPBOARD {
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
fn clipboard_service_slots_direct_c_abi_and_wire_are_zero_alloc() {
    let (_, probe) = count_thread_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let backend = Arc::new(NoAllocClipboard::default());
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn ClipboardBackend>(backend.clone())
        .build();
    let owned_ops = box_clipboard_backend_host_ops(backend.clone());
    let direct = DirectClipboardClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireClipboardClient::new(InlineWireTransport(GenAdapter(backend.clone())));
    let wire_provider = WireOnlyProvider(backend.clone());
    let client = ClipboardClient::new(&wire_provider);

    let (_, allocs) = count_thread_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<dyn ClipboardBackend>().unwrap();
            svc.write_text(black_box("hello")).unwrap();
            assert!(svc.has_text().unwrap());
            assert_eq!(svc.read_text().unwrap(), None);
            svc.clear().unwrap();

            direct.write_text(black_box("hello")).unwrap();
            assert!(direct.has_text().unwrap());
            assert_eq!(direct.read_text().unwrap(), None);
            direct.clear().unwrap();

            wire.write_text(black_box("hello")).unwrap();
            assert!(wire.has_text().unwrap());
            assert_eq!(wire.read_text().unwrap(), None);
            wire.clear().unwrap();

            client.write_text(black_box("hello")).unwrap();
            assert!(client.has_text().unwrap());
            assert_eq!(client.read_text().unwrap(), None);
            client.clear().unwrap();

            assert_eq!(
                dispatch_host_service(backend.as_ref(), METHOD_WRITE_TEXT, b"hello").unwrap(),
                HandlerReply::empty()
            );
            let HandlerReply::Ready(has_buf) =
                dispatch_host_service(backend.as_ref(), METHOD_HAS_TEXT, &[]).unwrap()
            else {
                panic!("expected Ready");
            };
            assert!(has_buf.is_inline());
            assert_eq!(has_buf.as_slice(), &[1u8]);
            let HandlerReply::Ready(read_buf) =
                dispatch_host_service(backend.as_ref(), METHOD_READ_TEXT, &[]).unwrap()
            else {
                panic!("expected Ready");
            };
            assert!(read_buf.is_inline());
            assert_eq!(read_buf.as_slice(), &[0u8]);
            assert_eq!(
                dispatch_host_service(backend.as_ref(), METHOD_CLEAR, &[]).unwrap(),
                HandlerReply::empty()
            );
        }
    });
    assert_eq!(
        allocs, 0,
        "clipboard steady-state ServiceSlots/Direct/Wire/HostServiceByteTransport dispatch must do 0 heap allocations"
    );
}
