//! Per-thread `CountingAlloc` zero-allocation guard for `nativeview-clipboard` across
//! `ServiceSlots`, Direct C-ABI (`DirectClipboardClient`), and Zero-Waste Wire dispatch.

use std::hint::black_box;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_clipboard::spec::wire::{dispatch_clipboard_wire, WireClipboardClient};
use nativeview_clipboard::{
    box_clipboard_host_ops, ClipboardAsyncBackend, ClipboardBackend, ClipboardService,
    DirectClipboardClient,
};
use nativeview_host_services::ServiceSlotsBuilder;

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[derive(Default)]
struct NoAllocClipboard {
    has: AtomicBool,
}

impl ClipboardBackend for NoAllocClipboard {
    fn read_text(&self) -> Result<Option<String>, NvModStatus> {
        Ok(None)
    }

    fn write_text(&self, text: &str) -> Result<(), NvModStatus> {
        self.has.store(!text.is_empty(), Ordering::Relaxed);
        Ok(())
    }

    fn has_text(&self) -> Result<bool, NvModStatus> {
        Ok(self.has.load(Ordering::Relaxed))
    }

    fn clear(&self) -> Result<(), NvModStatus> {
        self.has.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn read_rich(&self) -> Result<Option<nativeview_clipboard::RichClipboardPayload>, NvModStatus> {
        Ok(None)
    }

    fn write_rich(&self, payload: nativeview_clipboard::RichClipboardPayload) -> Result<(), NvModStatus> {
        self.has.store(
            payload.plain_text.as_deref().is_some_and(|s| !s.is_empty()),
            Ordering::Relaxed,
        );
        Ok(())
    }

    fn has_format(&self, _format: nativeview_clipboard::ClipboardFormat) -> Result<bool, NvModStatus> {
        Ok(self.has.load(Ordering::Relaxed))
    }

    fn read_image_png(&self) -> Result<Option<Vec<u8>>, NvModStatus> {
        Ok(None)
    }

    fn write_image_png(&self, png: &[u8]) -> Result<(), NvModStatus> {
        self.has.store(!png.is_empty(), Ordering::Relaxed);
        Ok(())
    }

    fn read_files(&self) -> Result<Option<Vec<String>>, NvModStatus> {
        Ok(None)
    }

    fn write_files(&self, paths: Vec<String>) -> Result<(), NvModStatus> {
        self.has.store(!paths.is_empty(), Ordering::Relaxed);
        Ok(())
    }
}

impl ClipboardAsyncBackend for NoAllocClipboard {}

struct InlineWireTransport(Arc<NoAllocClipboard>);

impl ByteTransport for InlineWireTransport {
    fn call_sync(
        &self,
        _service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        dispatch_clipboard_wire(&*self.0, method_id, req, on_reply)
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
fn clipboard_service_slots_direct_c_abi_and_wire_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let backend = Arc::new(NoAllocClipboard::default());
    let slots = ServiceSlotsBuilder::new()
        .set_value(ClipboardService::new(backend.clone()))
        .build();
    let owned_ops = box_clipboard_host_ops(backend.clone());
    let direct = DirectClipboardClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireClipboardClient::new(InlineWireTransport(backend));

    let (_, allocs) = count_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<ClipboardService>().unwrap();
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
        }
    });
    assert_eq!(
        allocs, 0,
        "clipboard steady-state ServiceSlots/Direct/Wire dispatch must do 0 heap allocations"
    );
}
