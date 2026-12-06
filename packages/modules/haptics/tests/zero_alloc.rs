//! Per-thread `CountingAlloc` zero-allocation guard for `nativeview-haptics` across
//! `ServiceSlots`, Direct C-ABI (`DirectHapticsClient`), and Zero-Waste Wire dispatch.

use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_haptics::spec::wire::{dispatch_haptics_wire, WireHapticsClient};
use nativeview_haptics::{
    box_haptics_host_ops, DirectHapticsClient, HapticStyle, HapticsBackend, HapticsBatch,
    HapticsService,
    ImpactStyle, InteractionHaptic, NotificationHaptic,
};
use nativeview_host_services::ServiceSlotsBuilder;

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[derive(Default)]
struct NoAllocHaptics {
    pulses: AtomicUsize,
}

impl HapticsBackend for NoAllocHaptics {
    fn impact(&self, style: ImpactStyle) -> Result<(), NvModStatus> {
        self.pulses.fetch_add(style as usize, Ordering::Relaxed);
        Ok(())
    }

    fn notification(&self, kind: NotificationHaptic) -> Result<(), NvModStatus> {
        self.pulses.fetch_add(kind as usize, Ordering::Relaxed);
        Ok(())
    }

    fn selection(&self) -> Result<(), NvModStatus> {
        self.pulses.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn interaction(&self, kind: InteractionHaptic) -> Result<(), NvModStatus> {
        self.pulses.fetch_add(kind as usize, Ordering::Relaxed);
        Ok(())
    }

    fn prepare(&self, style: HapticStyle) -> Result<(), NvModStatus> {
        self.pulses.fetch_add(style as usize, Ordering::Relaxed);
        Ok(())
    }
}

struct InlineWireTransport(Arc<NoAllocHaptics>);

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
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let backend = Arc::new(NoAllocHaptics::default());
    let slots = ServiceSlotsBuilder::new()
        .set::<HapticsService>(Arc::new(HapticsService::new(backend.clone())))
        .build();
    let owned_ops = box_haptics_host_ops(backend.clone());
    let direct = DirectHapticsClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireHapticsClient::new(InlineWireTransport(backend));

    let (_, allocs) = count_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<HapticsService>().unwrap();
            svc.impact(black_box(ImpactStyle::Medium)).unwrap();
            svc.notification(black_box(NotificationHaptic::Success))
                .unwrap();
            svc.selection().unwrap();
            svc.interaction(black_box(InteractionHaptic::ToggleOn)).unwrap();
            svc.prepare(black_box(HapticStyle::ToggleOn)).unwrap();

            direct.impact(black_box(ImpactStyle::Medium)).unwrap();
            direct
                .notification(black_box(NotificationHaptic::Success))
                .unwrap();
            direct.selection().unwrap();
            direct.interaction(black_box(InteractionHaptic::ToggleOn)).unwrap();
            direct.prepare(black_box(HapticStyle::ToggleOn)).unwrap();

            wire.impact(black_box(ImpactStyle::Medium)).unwrap();
            wire.notification(black_box(NotificationHaptic::Success))
                .unwrap();
            wire.selection().unwrap();
            wire.interaction(black_box(InteractionHaptic::ToggleOn)).unwrap();
            wire.prepare(black_box(HapticStyle::ToggleOn)).unwrap();
        }
    });
    assert_eq!(
        allocs, 0,
        "haptics steady-state ServiceSlots/Direct/Wire dispatch must do 0 heap allocations"
    );

    // 2. 64-op void-only stack batch (16 + 64 * 3 = 208 B <= 256 B) across Direct & Wire: 0 allocs
    let (_, batch_stack_allocs) = count_allocs(|| {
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
    let (_, reuse_allocs) = count_allocs(|| {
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
    let (_, spill_allocs) = count_allocs(|| {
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
