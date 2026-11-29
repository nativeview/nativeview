//! Per-thread `CountingAlloc` zero-allocation guard for `nve-linking` across
//! `ServiceSlots`, Direct C-ABI (`DirectLinkingClient`), and Zero-Waste Wire dispatch.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::Arc;

use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{NveModStatus, SurfaceToken};
use nve_host_services::{ServiceError, ServiceSlotsBuilder};
use nve_linking::generated::wire::{dispatch_linking_wire, WireLinkingClient};
use nve_linking::generated::LinkingBackend as GeneratedLinkingBackend;
use nve_linking::{
    box_linking_backend_host_ops, validate_url, DirectLinkingClient, LinkingBackend,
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

struct NoAllocLinking;

impl LinkingBackend for NoAllocLinking {
    fn open_url(&self, url: &str) -> Result<(), ServiceError> {
        validate_url(url).map(drop)
    }

    fn can_open_url(&self, url: &str) -> Result<bool, ServiceError> {
        validate_url(url)?;
        Ok(url.starts_with("https:"))
    }

    fn initial_url(&self) -> Result<Option<String>, ServiceError> {
        Ok(None)
    }

    fn take_pending_url(&self) -> Result<Option<String>, ServiceError> {
        Ok(None)
    }
}

struct GenAdapter(Arc<NoAllocLinking>);

impl GeneratedLinkingBackend for GenAdapter {
    fn open_url(&self, url: &str) -> Result<(), NveModStatus> {
        self.0.open_url(url).map_err(NveModStatus::from)
    }
    fn can_open_url(&self, url: &str) -> Result<bool, NveModStatus> {
        self.0.can_open_url(url).map_err(NveModStatus::from)
    }
    fn initial_url(&self) -> Result<Option<String>, NveModStatus> {
        self.0.initial_url().map_err(NveModStatus::from)
    }
    fn take_pending_url(&self) -> Result<Option<String>, NveModStatus> {
        self.0.take_pending_url().map_err(NveModStatus::from)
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
        dispatch_linking_wire(&self.0, method_id, req, on_reply)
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
fn linking_service_slots_direct_c_abi_and_wire_are_zero_alloc() {
    let (_, probe) = count_thread_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let backend = Arc::new(NoAllocLinking);
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn LinkingBackend>(backend.clone())
        .build();
    let owned_ops = box_linking_backend_host_ops(backend.clone());
    let direct = DirectLinkingClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireLinkingClient::new(InlineWireTransport(GenAdapter(backend)));

    let (_, allocs) = count_thread_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<dyn LinkingBackend>().unwrap();
            assert!(svc.can_open_url(black_box("https://nve.dev/docs")).unwrap());
            svc.open_url(black_box("https://nve.dev/docs")).unwrap();
            assert_eq!(svc.initial_url().unwrap(), None);

            assert!(direct.can_open_url(black_box("https://nve.dev/docs")).unwrap());
            direct.open_url(black_box("https://nve.dev/docs")).unwrap();
            assert_eq!(direct.initial_url().unwrap(), None);

            assert!(wire.can_open_url(black_box("https://nve.dev/docs")).unwrap());
            wire.open_url(black_box("https://nve.dev/docs")).unwrap();
            assert_eq!(wire.initial_url().unwrap(), None);
        }
    });
    assert_eq!(
        allocs, 0,
        "linking steady-state ServiceSlots/Direct/Wire dispatch must do 0 heap allocations"
    );
}
