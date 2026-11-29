//! Per-thread `CountingAlloc` zero-allocation guard for `nve-haptics` across
//! `ServiceSlots`, Direct C-ABI (`DirectHapticsClient`), and Zero-Waste Wire dispatch.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{BatchError, NveModStatus, SurfaceToken};
use nve_haptics::generated::wire::{dispatch_haptics_wire, WireHapticsClient};
use nve_haptics::generated::HapticsBackend as GeneratedHapticsBackend;
use nve_haptics::{
    box_haptics_backend_host_ops, DirectHapticsClient, HapticsBackend, HapticsBatch, ImpactStyle,
    NotificationHaptic,
};
use nve_host_services::{ServiceError, ServiceSlotsBuilder};

struct CountingAlloc;

thread_local! {
    static TRACK_THREAD: Cell<bool> = const { Cell::new(false) };
    static THREAD_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: Delegates directly to `System` while counting all allocation entrypoints on the tracked thread.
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

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let _ = TRACK_THREAD.try_with(|flag| {
            if flag.get() {
                let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get() + 1));
            }
        });
        // SAFETY: Forwarded unchanged to `System`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = TRACK_THREAD.try_with(|flag| {
            if flag.get() {
                let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get() + 1));
            }
        });
        // SAFETY: Forwarded unchanged to `System`.
        unsafe { System.realloc(ptr, layout, new_size) }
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
    fn execute_batch(&self, cmds: &[u8]) -> Result<(), BatchError<NveModStatus>> {
        self.0
            .execute_batch(cmds)
            .map_err(|e| e.map_op_err(NveModStatus::from))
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
    let wire = WireHapticsClient::new(InlineWireTransport(GenAdapter(backend)));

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
        }
    });
    assert_eq!(
        allocs, 0,
        "haptics steady-state ServiceSlots/Direct/Wire dispatch must do 0 heap allocations"
    );

    // 2. 64-op void-only stack batch (16 + 64 * 3 = 208 B <= 256 B) across Direct & Wire: 0 allocs
    let (_, batch_stack_allocs) = count_thread_allocs(|| {
        direct
            .batch(|b| {
                for _ in 0..64 {
                    b.impact(black_box(ImpactStyle::Medium));
                }
            })
            .unwrap();
        wire.batch(|b| {
            for _ in 0..64 {
                b.impact(black_box(ImpactStyle::Medium));
            }
        })
        .unwrap();
    });
    assert_eq!(
        batch_stack_allocs, 0,
        "64-op stack HapticsBatch across Direct & Wire must perform 0 heap allocations"
    );

    // 3. 256-op reusable batch after 1 warmup + reset_batch(): 0 allocs across Direct & Wire
    let mut reusable = HapticsBatch::with_capacity(1024);
    for _ in 0..256 {
        reusable.impact(ImpactStyle::Heavy);
    }
    direct.submit_batch(&reusable).unwrap();
    let (_, reuse_allocs) = count_thread_allocs(|| {
        reusable.reset_batch();
        for _ in 0..256 {
            reusable.impact(black_box(ImpactStyle::Soft));
        }
        direct.submit_batch(&reusable).unwrap();
        wire.submit_batch(&reusable).unwrap();
    });
    assert_eq!(
        reuse_allocs, 0,
        "256-op reusable HapticsBatch::reset_batch + submit_batch must perform 0 heap allocations"
    );

    // 4. Spill proof: 1-shot stack batch > 256 B spills with exact 1 heap allocation
    let (_, spill_allocs) = count_thread_allocs(|| {
        direct
            .batch(|b| {
                for _ in 0..128 {
                    b.impact(black_box(ImpactStyle::Rigid));
                }
            })
            .unwrap();
    });
    assert_eq!(
        spill_allocs, 1,
        "128-op 1-shot stack batch (> 256 B) must spill with exact 1 heap allocation"
    );
}
