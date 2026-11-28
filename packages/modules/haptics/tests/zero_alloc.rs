//! Per-thread `CountingAlloc` zero-allocation guard for `nve-haptics` across
//! `ServiceSlots`, Direct C-ABI (`DirectHapticsClient`), and Zero-Waste Wire dispatch.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{NveModStatus, SurfaceToken};
use nve_haptics::generated::wire::{dispatch_haptics_wire, WireHapticsClient};
use nve_haptics::generated::HapticsBackend as GeneratedHapticsBackend;
use nve_haptics::{
    box_haptics_backend_host_ops, dispatch_host_service, DirectHapticsClient, HapticsBackend,
    HapticsClient, ImpactStyle, NotificationHaptic, METHOD_IMPACT, METHOD_NOTIFICATION,
    METHOD_SELECTION, SERVICE_HAPTICS,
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
struct NoAllocHaptics {
    pulses: AtomicUsize,
}

impl HapticsBackend for NoAllocHaptics {
    fn impact(&self, style: ImpactStyle) -> Result<(), ServiceError> {
        self.pulses.fetch_add(style as usize, Ordering::Relaxed);
        Ok(())
    }

    fn notification(&self, kind: NotificationHaptic) -> Result<(), ServiceError> {
        self.pulses.fetch_add(kind as usize, Ordering::Relaxed);
        Ok(())
    }

    fn selection(&self) -> Result<(), ServiceError> {
        self.pulses.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

struct GenAdapter(Arc<NoAllocHaptics>);

impl GeneratedHapticsBackend for GenAdapter {
    fn impact(&self, style: ImpactStyle) -> Result<(), NveModStatus> {
        self.0.impact(style).map_err(NveModStatus::from)
    }
    fn notification(&self, kind: NotificationHaptic) -> Result<(), NveModStatus> {
        self.0.notification(kind).map_err(NveModStatus::from)
    }
    fn selection(&self) -> Result<(), NveModStatus> {
        self.0.selection().map_err(NveModStatus::from)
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
        dispatch_haptics_wire(&self.0, method_id, req, on_reply)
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

struct WireOnlyProvider(Arc<NoAllocHaptics>);

impl HostServiceProvider for WireOnlyProvider {
    fn invoke_raw_with_id(
        &self,
        service_id: u32,
        method_id: u32,
        _request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        if service_id != SERVICE_HAPTICS {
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
fn haptics_service_slots_direct_c_abi_and_wire_are_zero_alloc() {
    let (_, probe) = count_thread_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let backend = Arc::new(NoAllocHaptics::default());
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn HapticsBackend>(backend.clone())
        .build();
    let owned_ops = box_haptics_backend_host_ops(backend.clone());
    let direct = DirectHapticsClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireHapticsClient::new(InlineWireTransport(GenAdapter(backend.clone())));
    let wire_provider = WireOnlyProvider(backend.clone());
    let client = HapticsClient::new(&wire_provider);

    let impact_req = [ImpactStyle::Medium as u8];
    let notif_req = [NotificationHaptic::Success as u8];

    let (_, allocs) = count_thread_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<dyn HapticsBackend>().unwrap();
            svc.impact(black_box(ImpactStyle::Medium)).unwrap();
            svc.notification(black_box(NotificationHaptic::Success))
                .unwrap();
            svc.selection().unwrap();

            direct.impact(black_box(ImpactStyle::Medium)).unwrap();
            direct
                .notification(black_box(NotificationHaptic::Success))
                .unwrap();
            direct.selection().unwrap();

            wire.impact(black_box(ImpactStyle::Medium)).unwrap();
            wire.notification(black_box(NotificationHaptic::Success))
                .unwrap();
            wire.selection().unwrap();

            client.impact(black_box(ImpactStyle::Medium)).unwrap();
            client
                .notification(black_box(NotificationHaptic::Success))
                .unwrap();
            client.selection().unwrap();

            assert_eq!(
                dispatch_host_service(backend.as_ref(), METHOD_IMPACT, black_box(&impact_req))
                    .unwrap(),
                HandlerReply::empty()
            );
            assert_eq!(
                dispatch_host_service(backend.as_ref(), METHOD_NOTIFICATION, black_box(&notif_req))
                    .unwrap(),
                HandlerReply::empty()
            );
            assert_eq!(
                dispatch_host_service(backend.as_ref(), METHOD_SELECTION, &[]).unwrap(),
                HandlerReply::empty()
            );
        }
    });
    assert_eq!(
        allocs, 0,
        "haptics steady-state ServiceSlots/Direct/Wire/HostServiceByteTransport dispatch must do 0 heap allocations"
    );
}
