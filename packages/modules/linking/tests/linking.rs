use std::sync::Arc;

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_host_services::{HostPushEvent, ServiceError, ServiceSlotsBuilder};
use nativeview_linking::spec::wire::{dispatch_linking_wire, WireLinkingClient};
use nativeview_linking::{
    box_linking_host_ops, decode_linking_event, AppClipOverlayPosition, DirectLinkingClient,
    LinkingBackend, LinkingEvent, LinkingService, MemoryLinking, NativeLinking,
    EVENT_URL_RECEIVED, MAX_PENDING_URLS, METHOD_CAN_OPEN_URL, METHOD_DISMISS_APP_CLIP_OVERLAY,
    METHOD_IS_APP_CLIP, METHOD_OPEN_URL, METHOD_PRESENT_APP_CLIP_OVERLAY, METHOD_TAKE_PENDING_URL,
    NV_MOD_LINKING_SERVICE_ID,
};

struct DirectWireLoopback(Arc<MemoryLinking>);

impl ByteTransport for DirectWireLoopback {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if service_id != NV_MOD_LINKING_SERVICE_ID.0 {
            return Err(TransportError::Unsupported);
        }
        dispatch_linking_wire(&*self.0, method_id, req, on_reply)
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
fn linking_round_trips_service_slots_direct_c_abi_wire_and_fuzz() {
    let link_mem = Arc::new(MemoryLinking::new());

    // ServiceSlots single-binary dispatch.
    let slots = ServiceSlotsBuilder::new()
        .set_value(LinkingService::new(link_mem.clone()))
        .build();
    let handle = slots.get::<LinkingService>().expect("linking slot");
    assert!(handle.can_open_url("https://nv.dev").unwrap());
    assert!(!handle.can_open_url("customscheme://x").unwrap());
    handle.open_url("  https://nv.dev/docs\n").unwrap();
    assert_eq!(link_mem.opened_urls(), vec!["https://nv.dev/docs".to_string()]);
    assert_eq!(handle.open_url("not a valid url"), Err(NvModStatus::InvalidArg));

    // Payload-free `url_received` wake-up decoding.
    let push = |service_id: u32, payload: Vec<u8>| HostPushEvent {
        service_id: nativeview_abi::HostServiceId(service_id),
        event_id: nativeview_host_services::HostEventId(EVENT_URL_RECEIVED),
        payload,
    };
    assert_eq!(
        decode_linking_event(&push(NV_MOD_LINKING_SERVICE_ID.0, Vec::new())).unwrap(),
        Some(LinkingEvent::UrlReceived)
    );
    assert!(decode_linking_event(&push(NV_MOD_LINKING_SERVICE_ID.0, b"nv://x".to_vec())).is_err());
    assert_eq!(decode_linking_event(&push(0xDEAD_BEEF, Vec::new())).unwrap(), None);

    // Direct C-ABI host ops and the wire ByteTransport drain the same queue, each entry once.
    let owned_ops = handle.host_ops();
    let direct = DirectLinkingClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireLinkingClient::new(DirectWireLoopback(link_mem.clone()));
    assert!(direct.can_open_url("https://nv.dev").unwrap());
    assert_eq!(direct.open_url("bad url"), Err(NvModStatus::InvalidArg));
    assert!(wire.can_open_url("https://nv.dev").unwrap());
    assert_eq!(direct.take_pending_url(), Ok(None));
    link_mem.enqueue_launch_url(" nv://launch ").unwrap();
    link_mem.enqueue_launch_url("nv://launch").unwrap();
    for i in 0..3 {
        link_mem.enqueue_url(&format!("nv://doc/{i}")).unwrap();
    }
    assert_eq!(direct.take_pending_url().unwrap().as_deref(), Some("nv://launch"));
    assert_eq!(wire.take_pending_url().unwrap().as_deref(), Some("nv://doc/0"));
    assert_eq!(direct.take_pending_url().unwrap().as_deref(), Some("nv://doc/1"));
    assert_eq!(handle.take_pending_url().unwrap().as_deref(), Some("nv://doc/2"));
    assert_eq!(wire.take_pending_url(), Ok(None));
    assert!(matches!(link_mem.enqueue_url("not a url"), Err(ServiceError::InvalidArg(_))));

    // A full queue evicts the oldest entry; one bounded drain empties it.
    let total = MAX_PENDING_URLS + 3;
    for i in 0..total {
        link_mem.enqueue_url(&format!("nv://burst/{i}")).unwrap();
    }
    let drained: Vec<String> = std::iter::from_fn(|| direct.take_pending_url().unwrap())
        .take(MAX_PENDING_URLS + 1)
        .collect();
    let expected: Vec<String> =
        (total - MAX_PENDING_URLS..total).map(|i| format!("nv://burst/{i}")).collect();
    assert_eq!(drained, expected);

    let adapter = link_mem;
    let mut seed: u64 = 0x114B_1460_5EED_0004;
    let mut next_u8 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed & 0xFF) as u8
    };
    for i in 0..512 {
        let len = i % 64;
        let buf: Vec<u8> = (0..len).map(|_| next_u8()).collect();
        for method in [
            METHOD_OPEN_URL,
            METHOD_CAN_OPEN_URL,
            METHOD_TAKE_PENDING_URL,
            METHOD_IS_APP_CLIP,
            METHOD_PRESENT_APP_CLIP_OVERLAY,
            METHOD_DISMISS_APP_CLIP_OVERLAY,
            99,
        ] {
            let _ = dispatch_linking_wire(&*adapter, method, &buf, |_| {});
        }
    }
}

#[test]
fn native_linking_enforces_validate_url_on_service_slots_and_direct_c_abi() {
    let native = Arc::new(NativeLinking::new());
    let slots = ServiceSlotsBuilder::new()
        .set_value(LinkingService::new(native.clone()))
        .build();
    let handle = slots.get::<LinkingService>().expect("linking slot");
    let owned_ops = box_linking_host_ops(native);
    let direct = DirectLinkingClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");

    for invalid in [
        "",
        "   ",
        "not a valid url",
        "://missing-scheme",
        "1bad://x",
        "bad_scheme://x",
        "https:",
        "https://bad\nurl",
        "https://bad\0url",
    ] {
        assert_eq!(
            handle.open_url(invalid),
            Err(NvModStatus::InvalidArg),
            "ServiceSlots NativeLinking::open_url must reject {invalid:?}"
        );
        assert_eq!(
            handle.can_open_url(invalid),
            Err(NvModStatus::InvalidArg),
            "ServiceSlots NativeLinking::can_open_url must reject {invalid:?}"
        );
        assert_eq!(
            direct.open_url(invalid),
            Err(NvModStatus::InvalidArg),
            "DirectLinkingClient::open_url must reject {invalid:?}"
        );
        assert_eq!(
            direct.can_open_url(invalid),
            Err(NvModStatus::InvalidArg),
            "DirectLinkingClient::can_open_url must reject {invalid:?}"
        );
    }
    assert_eq!(direct.take_pending_url(), Ok(None));
}

#[test]
fn native_linking_inbound_queue_sink_and_os_hook_guard() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let native = Arc::new(NativeLinking::new());
    let wake_hits = Arc::new(AtomicUsize::new(0));
    let wake_clone = Arc::clone(&wake_hits);
    native.set_wake_callback(Some(Arc::new(move || {
        wake_clone.fetch_add(1, Ordering::Relaxed);
    })));

    // Explicit opt-in OS inbound hook (`kAEGetURL` on macOS, POSIX `AF_UNIX` on Linux,
    // Win32 `WM_COPYDATA` on Windows) installs & drops cleanly without panicking.
    let _hook = NativeLinking::install_os_deep_link_guard(&native);

    assert!(native.deliver_incoming_url("not a url").is_err());
    assert_eq!(wake_hits.load(Ordering::Relaxed), 0);

    native.deliver_launch_url("  nv://skia/launch \n").unwrap();
    native.deliver_launch_url("nv://skia/launch").unwrap();
    native.deliver_incoming_url("nv://skia/route?id=7").unwrap();
    assert_eq!(wake_hits.load(Ordering::Relaxed), 3);

    assert_eq!(
        native.take_pending_url().unwrap().as_deref(),
        Some("nv://skia/launch")
    );
    assert_eq!(
        native.take_pending_url().unwrap().as_deref(),
        Some("nv://skia/route?id=7")
    );
    assert_eq!(native.take_pending_url().unwrap(), None);

    // Forwarding rejects invalid URLs everywhere; valid URL returns Ok(false) when no IPC target.
    assert!(matches!(
        NativeLinking::try_forward_url_to_running_instance(None, "not a url"),
        Err(ServiceError::InvalidArg(_))
    ));
    #[cfg(target_os = "macos")]
    {
        assert!(
            !NativeLinking::try_forward_url_to_running_instance(None, "nv://skia/open").unwrap()
        );
        assert!(native.can_open_url("https://example.com").unwrap());
        assert!(!native.can_open_url("nv-bogus-scheme-rs-xyz://open").unwrap());
    }
}

#[test]
fn native_linking_parses_deep_link_uris_and_scopes_ipc_channels() {
    let inputs = [
        "--verbose",
        "-w",
        "C:\\Users\\dev\\notes.txt",
        "D:/projects/app",
        "/tmp/not-a-uri",
        "plain-positional-arg",
        "  nv://workspace/item/42?tab=edit \n",
        "https://nativeview.dev/docs#linking",
        "bad://has space",
        "mailto:team@nativeview.dev",
    ];
    let extracted: Vec<String> = inputs
        .into_iter()
        .filter_map(NativeLinking::parse_deep_link_uri)
        .map(str::to_owned)
        .collect();
    assert_eq!(
        extracted,
        vec![
            "nv://workspace/item/42?tab=edit".to_string(),
            "https://nativeview.dev/docs#linking".to_string(),
            "mailto:team@nativeview.dev".to_string(),
        ]
    );

    let native = Arc::new(NativeLinking::new());
    assert_eq!(native.deliver_launch_urls(&extracted), 3);
    assert_eq!(
        native.take_pending_url().unwrap().as_deref(),
        Some("nv://workspace/item/42?tab=edit")
    );
    assert_eq!(
        native.take_pending_url().unwrap().as_deref(),
        Some("https://nativeview.dev/docs#linking")
    );
    assert_eq!(
        native.take_pending_url().unwrap().as_deref(),
        Some("mailto:team@nativeview.dev")
    );
    assert_eq!(native.take_pending_url().unwrap(), None);

    assert_eq!(
        NativeLinking::scoped_ipc_channel("Studio App/v1"),
        "nv-linking-studio_app_v1"
    );
    assert_eq!(NativeLinking::scoped_ipc_channel(""), "nv-linking-default");
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
#[test]
fn native_linking_live_os_ipc_single_instance_roundtrip() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    let pid = std::process::id();
    #[cfg(target_os = "linux")]
    let channel = format!("/tmp/nv-linking-rs-test-{pid}.sock");
    #[cfg(target_os = "windows")]
    let channel = format!("NativeView.Linking.Test.{pid}");

    let native = Arc::new(NativeLinking::new());
    let wake_hits = Arc::new(AtomicUsize::new(0));
    let wake_clone = Arc::clone(&wake_hits);
    native.set_wake_callback(Some(Arc::new(move || {
        wake_clone.fetch_add(1, Ordering::SeqCst);
    })));

    assert!(
        !NativeLinking::try_forward_url_to_running_instance(Some(&channel), "nv://none").unwrap()
    );

    let guard = NativeLinking::install_os_deep_link_guard_with_channel(&native, Some(&channel));
    assert!(
        NativeLinking::try_forward_url_to_running_instance(
            Some(&channel),
            "  nv://ipc/live?from=second-instance \n",
        )
        .unwrap()
    );

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut got = None;
    while Instant::now() < deadline {
        if let Some(url) = native.take_pending_url().unwrap() {
            got = Some(url);
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(got.as_deref(), Some("nv://ipc/live?from=second-instance"));
    assert!(wake_hits.load(Ordering::SeqCst) >= 1);

    drop(guard);
    assert!(
        !NativeLinking::try_forward_url_to_running_instance(Some(&channel), "nv://after-drop")
            .unwrap()
    );
}

#[test]
fn linking_is_not_surface_scoped_and_preserves_pending_urls_across_teardown() {
    use nativeview_abi::SurfaceId;

    let mem = Arc::new(MemoryLinking::new());
    let owned_ops = box_linking_host_ops(Arc::clone(&mem));
    assert_eq!(
        owned_ops.ops().reserved,
        0,
        "linking must not opt into surface_scoped teardown so hot reload preserves deep links"
    );
    let surf_a = SurfaceToken::new(SurfaceId::from_raw_or_null(5), 1);
    mem.enqueue_url("nv://preserved-across-reload").unwrap();

    // Generic surface teardown is a no-op for linking; undrained deep links remain intact.
    owned_ops.notify_surface_teardown(surf_a);

    let client = DirectLinkingClient::from_owned_ops(&owned_ops, surf_a).expect("client");
    assert_eq!(
        client.take_pending_url().unwrap().as_deref(),
        Some("nv://preserved-across-reload")
    );
    assert_eq!(client.take_pending_url().unwrap(), None);
}

#[test]
fn app_clip_detection_and_overlay_round_trip_service_slots_direct_c_abi_and_wire() {
    // Existing wire method IDs stay stable; App Clip methods are appended sequentially.
    assert_eq!(METHOD_OPEN_URL, 1);
    assert_eq!(METHOD_CAN_OPEN_URL, 2);
    assert_eq!(METHOD_TAKE_PENDING_URL, 3);
    assert_eq!(METHOD_IS_APP_CLIP, 4);
    assert_eq!(METHOD_PRESENT_APP_CLIP_OVERLAY, 5);
    assert_eq!(METHOD_DISMISS_APP_CLIP_OVERLAY, 6);
    assert_eq!(AppClipOverlayPosition::Bottom as u8, 0);
    assert_eq!(AppClipOverlayPosition::BottomRaised as u8, 1);

    let mem = Arc::new(MemoryLinking::new());
    let slots = ServiceSlotsBuilder::new()
        .set_value(LinkingService::new(Arc::clone(&mem)))
        .build();
    let service = slots.get::<LinkingService>().expect("linking slot");
    let owned_ops = service.host_ops();
    let direct =
        DirectLinkingClient::from_owned_ops(&owned_ops, SurfaceToken::NULL).expect("direct client");
    let wire = WireLinkingClient::new(DirectWireLoopback(Arc::clone(&mem)));

    // Default (non-App-Clip) behavior: `is_app_clip() == Ok(false)`, overlay ops return `Unsupported`.
    assert_eq!(service.is_app_clip(), Ok(false));
    assert_eq!(direct.is_app_clip(), Ok(false));
    assert_eq!(wire.is_app_clip(), Ok(false));

    assert_eq!(
        service.present_app_clip_overlay(AppClipOverlayPosition::Bottom),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        direct.present_app_clip_overlay(AppClipOverlayPosition::BottomRaised),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        wire.present_app_clip_overlay(AppClipOverlayPosition::Bottom),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(service.dismiss_app_clip_overlay(), Err(NvModStatus::Unsupported));
    assert_eq!(direct.dismiss_app_clip_overlay(), Err(NvModStatus::Unsupported));
    assert_eq!(wire.dismiss_app_clip_overlay(), Err(NvModStatus::Unsupported));
    assert!(mem.presented_app_clip_overlays().is_empty());
    assert_eq!(mem.app_clip_overlay_dismiss_count(), 0);

    // Simulated App Clip mode: all three transports round-trip both positions and dismiss.
    mem.set_app_clip(true);
    assert_eq!(service.is_app_clip(), Ok(true));
    assert_eq!(direct.is_app_clip(), Ok(true));
    assert_eq!(wire.is_app_clip(), Ok(true));

    service.present_app_clip_overlay(AppClipOverlayPosition::Bottom).unwrap();
    direct.present_app_clip_overlay(AppClipOverlayPosition::BottomRaised).unwrap();
    wire.present_app_clip_overlay(AppClipOverlayPosition::Bottom).unwrap();
    wire.present_app_clip_overlay(AppClipOverlayPosition::BottomRaised).unwrap();
    assert_eq!(
        mem.presented_app_clip_overlays(),
        vec![
            AppClipOverlayPosition::Bottom,
            AppClipOverlayPosition::BottomRaised,
            AppClipOverlayPosition::Bottom,
            AppClipOverlayPosition::BottomRaised,
        ]
    );

    service.dismiss_app_clip_overlay().unwrap();
    direct.dismiss_app_clip_overlay().unwrap();
    wire.dismiss_app_clip_overlay().unwrap();
    assert_eq!(mem.app_clip_overlay_dismiss_count(), 3);

    // Malformed wire payloads are rejected cleanly with codec errors.
    assert!(matches!(
        dispatch_linking_wire(&*mem, METHOD_IS_APP_CLIP, &[0x01], |_| {}),
        Err(TransportError::Codec(_))
    ));
    assert!(matches!(
        dispatch_linking_wire(&*mem, METHOD_PRESENT_APP_CLIP_OVERLAY, &[], |_| {}),
        Err(TransportError::Codec(_))
    ));
    assert!(matches!(
        dispatch_linking_wire(&*mem, METHOD_PRESENT_APP_CLIP_OVERLAY, &[2], |_| {}),
        Err(TransportError::Codec(_))
    ));
    assert!(matches!(
        dispatch_linking_wire(&*mem, METHOD_PRESENT_APP_CLIP_OVERLAY, &[0, 0], |_| {}),
        Err(TransportError::Codec(_))
    ));
    assert!(matches!(
        dispatch_linking_wire(&*mem, METHOD_DISMISS_APP_CLIP_OVERLAY, &[0x01], |_| {}),
        Err(TransportError::Codec(_))
    ));
}

#[test]
fn native_linking_reports_non_app_clip_and_unsupported_overlay_on_host() {
    let native = Arc::new(NativeLinking::new());
    let owned_ops = box_linking_host_ops(Arc::clone(&native));
    let direct =
        DirectLinkingClient::from_owned_ops(&owned_ops, SurfaceToken::NULL).expect("direct client");

    assert_eq!(native.is_app_clip(), Ok(false));
    assert_eq!(direct.is_app_clip(), Ok(false));
    assert_eq!(
        native.present_app_clip_overlay(AppClipOverlayPosition::Bottom),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        direct.present_app_clip_overlay(AppClipOverlayPosition::BottomRaised),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(native.dismiss_app_clip_overlay(), Err(NvModStatus::Unsupported));
    assert_eq!(direct.dismiss_app_clip_overlay(), Err(NvModStatus::Unsupported));
}
