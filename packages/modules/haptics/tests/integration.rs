use std::sync::Arc;

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{BatchError, NvModStatus, SurfaceToken};
use nativeview_haptics::spec::wire::{dispatch_haptics_wire, WireHapticsClient};
use nativeview_haptics::{
    box_haptics_host_ops, DirectHapticsClient, HapticStyle, HapticsBackend, HapticsBatch,
    HapticsService,
    ImpactStyle, InteractionHaptic, MemoryHaptics, NotificationHaptic, RecordedHaptic,
    METHOD_IMPACT, METHOD_INTERACTION, METHOD_NOTIFICATION, METHOD_PREPARE, METHOD_SELECTION,
    NV_MOD_HAPTICS_SERVICE_ID,
};
use nativeview_host_services::ServiceSlotsBuilder;

struct DirectWireLoopback(Arc<MemoryHaptics>);

impl ByteTransport for DirectWireLoopback {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if service_id != NV_MOD_HAPTICS_SERVICE_ID.0 {
            return Err(TransportError::Unsupported);
        }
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
fn haptics_memory_recording_direct_c_abi_and_wire_fuzz() {
    let haptics_mem = Arc::new(MemoryHaptics::new());

    // ServiceSlots single-binary dispatch.
    let slots = ServiceSlotsBuilder::new()
        .set::<HapticsService>(Arc::new(HapticsService::new(haptics_mem.clone())))
        .build();
    let handle = slots.get::<HapticsService>().expect("haptics slot");
    handle.impact(ImpactStyle::Heavy).unwrap();
    handle.notification(NotificationHaptic::Success).unwrap();
    handle.selection().unwrap();
    handle.interaction(InteractionHaptic::ToggleOn).unwrap();
    handle.interaction(InteractionHaptic::ToggleOff).unwrap();
    handle.interaction(InteractionHaptic::LongPress).unwrap();
    handle.prepare(HapticStyle::ToggleOn).unwrap();
    assert_eq!(
        haptics_mem.log(),
        vec![
            RecordedHaptic::Impact(ImpactStyle::Heavy),
            RecordedHaptic::Notification(NotificationHaptic::Success),
            RecordedHaptic::Selection,
            RecordedHaptic::Interaction(InteractionHaptic::ToggleOn),
            RecordedHaptic::Interaction(InteractionHaptic::ToggleOff),
            RecordedHaptic::Interaction(InteractionHaptic::LongPress),
            RecordedHaptic::Prepare(HapticStyle::ToggleOn),
        ]
    );

    // Direct C-ABI host ops (also exercises `?Sized` boxing of `Arc<dyn HapticsBackend>`).
    let dyn_backend: Arc<dyn HapticsBackend> = haptics_mem.clone();
    let owned_ops = box_haptics_host_ops(dyn_backend);
    let direct = DirectHapticsClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    direct.impact(ImpactStyle::Rigid).unwrap();
    direct.notification(NotificationHaptic::Error).unwrap();
    direct.selection().unwrap();
    direct.interaction(InteractionHaptic::LongPress).unwrap();
    direct.prepare(HapticStyle::ImpactMedium).unwrap();

    // Wire ByteTransport loopback.
    let wire = WireHapticsClient::new(DirectWireLoopback(haptics_mem.clone()));
    wire.impact(ImpactStyle::Light).unwrap();
    wire.notification(NotificationHaptic::Warning).unwrap();
    wire.selection().unwrap();
    wire.interaction(InteractionHaptic::ToggleOff).unwrap();
    wire.prepare(HapticStyle::Selection).unwrap();
    assert_eq!(haptics_mem.log().len(), 17);

    let mut seed: u64 = 0x4A97_1C50_5EED_0007;
    let mut next_u8 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed & 0xFF) as u8
    };
    for i in 0..256 {
        let len = i % 16;
        let buf: Vec<u8> = (0..len).map(|_| next_u8()).collect();
        for method in [
            METHOD_IMPACT,
            METHOD_NOTIFICATION,
            METHOD_SELECTION,
            METHOD_INTERACTION,
            METHOD_PREPARE,
            99,
        ] {
            let _ = dispatch_haptics_wire(&haptics_mem, method, &buf, |_| {});
        }
    }
}

#[test]
fn haptics_batch_single_lock_direct_wire_and_adversarial() {
    let mem = Arc::new(MemoryHaptics::new());
    let owned_ops = box_haptics_host_ops(mem.clone());
    let direct = DirectHapticsClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireHapticsClient::new(DirectWireLoopback(mem.clone()));

    // Direct 1-shot stack batch
    direct
        .batch(|b| {
            b.impact(ImpactStyle::Light)
                .notification(NotificationHaptic::Success)
                .selection();
        })
        .expect("direct batch");
    assert_eq!(
        mem.log(),
        vec![
            RecordedHaptic::Impact(ImpactStyle::Light),
            RecordedHaptic::Notification(NotificationHaptic::Success),
            RecordedHaptic::Selection,
        ]
    );

    // Reusable batch + reset_batch across wire
    let mut reusable = HapticsBatch::new();
    reusable
        .impact(ImpactStyle::Heavy)
        .selection()
        .notification(NotificationHaptic::Error);
    assert_eq!(reusable.op_count(), 3);
    assert!(!reusable.is_batch_empty());
    wire.submit_batch(&reusable).expect("wire batch");
    assert_eq!(mem.log().len(), 6);

    // Empty batch short-circuits cleanly
    reusable.reset_batch();
    assert!(reusable.is_batch_empty());
    direct.submit_batch(&reusable).expect("empty direct batch");
    wire.submit_batch(&reusable).expect("empty wire batch");
    assert_eq!(mem.log().len(), 6);

    // Corrupted enum discriminant at op 1 fails fast at op_index == Some(1) after executing op 0
    reusable.impact(ImpactStyle::Soft).impact(ImpactStyle::Rigid);
    let mut bad = reusable.batch_bytes().unwrap().to_vec();
    let bad_len = bad.len();
    bad[bad_len - 1] = 99; // invalid ImpactStyle on op 1
    let err = mem
        .execute_batch(&bad)
        .expect_err("invalid enum must fail at op 1");
    assert_eq!(err, BatchError::protocol_at(1, NvModStatus::Codec));
    assert_eq!(mem.log().len(), 7);
    assert_eq!(mem.log()[6], RecordedHaptic::Impact(ImpactStyle::Soft));
}
