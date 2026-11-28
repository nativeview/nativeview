use std::sync::Arc;

use nve_abi::SurfaceToken;
use nve_haptics::generated::HapticsBackend as GeneratedHapticsBackend;
use nve_haptics::{
    box_haptics_backend_host_ops, dispatch_host_service, DirectHapticsClient, HapticsBackend,
    HapticsClient, ImpactStyle, MemoryHaptics, NotificationHaptic, RecordedHaptic, METHOD_IMPACT,
    METHOD_NOTIFICATION, METHOD_SELECTION,
};
use nve_host_services::{
    FfiHostServices, HostCallbackBridge, MemoryHostServices, ServiceSlotsBuilder,
};

#[test]
fn haptics_memory_recording_direct_c_abi_and_wire_fuzz() {
    let haptics_mem = Arc::new(MemoryHaptics::new());
    let host = MemoryHostServices::new().with_handler_arc(haptics_mem.clone());
    let client = HapticsClient::new(&host);

    client.impact(ImpactStyle::Heavy).unwrap();
    client.notification(NotificationHaptic::Success).unwrap();
    client.selection().unwrap();
    assert_eq!(
        haptics_mem.log(),
        vec![
            RecordedHaptic::Impact(ImpactStyle::Heavy),
            RecordedHaptic::Notification(NotificationHaptic::Success),
            RecordedHaptic::Selection,
        ]
    );

    // Wire roundtrip across HostCallbackBridge + FfiHostServices.
    let bridge = HostCallbackBridge::new(host);
    let ffi = FfiHostServices::with_callbacks(bridge.callbacks());
    let ffi_client = HapticsClient::new(&ffi);
    ffi_client.impact(ImpactStyle::Light).unwrap();
    ffi_client.notification(NotificationHaptic::Warning).unwrap();
    ffi_client.selection().unwrap();

    // ServiceSlots + Direct C-ABI host ops.
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn HapticsBackend>(haptics_mem.clone())
        .build();
    let handle = slots.get::<dyn HapticsBackend>().expect("haptics slot");
    handle.selection().unwrap();

    let owned_ops = box_haptics_backend_host_ops(haptics_mem.clone());
    let direct = DirectHapticsClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    direct.impact(ImpactStyle::Rigid).unwrap();
    direct.notification(NotificationHaptic::Error).unwrap();
    direct.selection().unwrap();
    assert_eq!(haptics_mem.log().len(), 10);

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
            let _ = dispatch_host_service(haptics_mem.as_ref(), method, &buf);
        }
    }
}
