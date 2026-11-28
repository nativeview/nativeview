use std::sync::Arc;

use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{NveModStatus, SurfaceToken};
use nve_haptics::generated::wire::{dispatch_haptics_wire, WireHapticsClient};
use nve_haptics::generated::HapticsBackend as GeneratedHapticsBackend;
use nve_haptics::{
    box_haptics_backend_host_ops, DirectHapticsClient, HapticsBackend, ImpactStyle, MemoryHaptics,
    NotificationHaptic, RecordedHaptic, METHOD_IMPACT, METHOD_NOTIFICATION, METHOD_SELECTION,
    NVE_MOD_HAPTICS_SERVICE_ID,
};
use nve_host_services::ServiceSlotsBuilder;

struct GenAdapter(Arc<MemoryHaptics>);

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

struct DirectWireLoopback(GenAdapter);

impl ByteTransport for DirectWireLoopback {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if service_id != NVE_MOD_HAPTICS_SERVICE_ID.0 {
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
        .set::<dyn HapticsBackend>(haptics_mem.clone())
        .build();
    let handle = slots.get::<dyn HapticsBackend>().expect("haptics slot");
    handle.impact(ImpactStyle::Heavy).unwrap();
    handle.notification(NotificationHaptic::Success).unwrap();
    handle.selection().unwrap();
    assert_eq!(
        haptics_mem.log(),
        vec![
            RecordedHaptic::Impact(ImpactStyle::Heavy),
            RecordedHaptic::Notification(NotificationHaptic::Success),
            RecordedHaptic::Selection,
        ]
    );

    // Direct C-ABI host ops.
    let owned_ops = box_haptics_backend_host_ops(haptics_mem.clone());
    let direct = DirectHapticsClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    direct.impact(ImpactStyle::Rigid).unwrap();
    direct.notification(NotificationHaptic::Error).unwrap();
    direct.selection().unwrap();

    // Wire ByteTransport loopback.
    let wire = WireHapticsClient::new(DirectWireLoopback(GenAdapter(haptics_mem.clone())));
    wire.impact(ImpactStyle::Light).unwrap();
    wire.notification(NotificationHaptic::Warning).unwrap();
    wire.selection().unwrap();
    assert_eq!(haptics_mem.log().len(), 9);

    let adapter = GenAdapter(haptics_mem);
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
        for method in [METHOD_IMPACT, METHOD_NOTIFICATION, METHOD_SELECTION, 99] {
            let _ = dispatch_haptics_wire(&adapter, method, &buf, |_| {});
        }
    }
}
