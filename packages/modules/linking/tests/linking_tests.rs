use std::sync::Arc;

use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{NveModStatus, SurfaceToken};
use nve_host_services::{HostPushEvent, ServiceError, ServiceSlotsBuilder};
use nve_linking::generated::wire::{dispatch_linking_wire, WireLinkingClient};
use nve_linking::generated::LinkingBackend as GeneratedLinkingBackend;
use nve_linking::{
    box_linking_backend_host_ops, decode_linking_event, validate_linking_url, DirectLinkingClient,
    LinkingBackend, LinkingEvent, MemoryLinking, NativeLinking, EVENT_URL_RECEIVED,
    MAX_PENDING_URLS, METHOD_CAN_OPEN_URL, METHOD_OPEN_URL, METHOD_TAKE_PENDING_URL,
    NVE_MOD_LINKING_SERVICE_ID,
};

struct GenAdapter(Arc<MemoryLinking>);

impl GeneratedLinkingBackend for GenAdapter {
    fn open_url(&self, _surface: SurfaceToken, url: &str) -> Result<(), NveModStatus> {
        let url = validate_linking_url(url).map_err(NveModStatus::from)?;
        self.0.open_url(url).map_err(NveModStatus::from)
    }
    fn can_open_url(&self, _surface: SurfaceToken, url: &str) -> Result<bool, NveModStatus> {
        let url = validate_linking_url(url).map_err(NveModStatus::from)?;
        self.0.can_open_url(url).map_err(NveModStatus::from)
    }
    fn take_pending_url(&self, surface: SurfaceToken) -> Result<Option<String>, NveModStatus> {
        self.0
            .take_pending_url_for_surface(surface)
            .map_err(NveModStatus::from)
    }
    fn on_surface_teardown(&self, surface: SurfaceToken) {
        self.0.on_surface_teardown(surface);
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
        if service_id != NVE_MOD_LINKING_SERVICE_ID.0 {
            return Err(TransportError::Unsupported);
        }
        dispatch_linking_wire(&self.0, SurfaceToken::NULL, method_id, req, on_reply)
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
        .set::<dyn LinkingBackend>(link_mem.clone())
        .build();
    let handle = slots.get::<dyn LinkingBackend>().expect("linking slot");
    assert!(handle.can_open_url("https://nve.dev").unwrap());
    assert!(!handle.can_open_url("customscheme://x").unwrap());
    handle.open_url("  https://nve.dev/docs\n").unwrap();
    assert_eq!(link_mem.opened_urls(), vec!["https://nve.dev/docs".to_string()]);
    assert!(matches!(handle.open_url("not a valid url"), Err(ServiceError::InvalidArg(_))));

    // Payload-free `url_received` wake-up decoding.
    let push = |service_id: u32, payload: Vec<u8>| HostPushEvent {
        service_id,
        event_id: EVENT_URL_RECEIVED,
        payload,
    };
    assert_eq!(
        decode_linking_event(&push(NVE_MOD_LINKING_SERVICE_ID.0, Vec::new())).unwrap(),
        Some(LinkingEvent::UrlReceived)
    );
    assert!(decode_linking_event(&push(NVE_MOD_LINKING_SERVICE_ID.0, b"nve://x".to_vec())).is_err());
    assert_eq!(decode_linking_event(&push(0xDEAD_BEEF, Vec::new())).unwrap(), None);

    // Direct C-ABI host ops and the wire ByteTransport drain the same queue, each entry once.
    let owned_ops = box_linking_backend_host_ops(link_mem.clone());
    let direct = DirectLinkingClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireLinkingClient::new(DirectWireLoopback(GenAdapter(link_mem.clone())));
    assert!(direct.can_open_url("https://nve.dev").unwrap());
    assert_eq!(direct.open_url("bad url"), Err(NveModStatus::InvalidArg));
    assert!(wire.can_open_url(SurfaceToken::NULL, "https://nve.dev").unwrap());
    assert_eq!(direct.take_pending_url(), Ok(None));
    link_mem.enqueue_launch_url(" nve://launch ").unwrap();
    link_mem.enqueue_launch_url("nve://launch").unwrap();
    for i in 0..3 {
        link_mem.enqueue_url(&format!("nve://doc/{i}")).unwrap();
    }
    assert_eq!(direct.take_pending_url().unwrap().as_deref(), Some("nve://launch"));
    assert_eq!(
        wire.take_pending_url(SurfaceToken::NULL).unwrap().as_deref(),
        Some("nve://doc/0")
    );
    assert_eq!(direct.take_pending_url().unwrap().as_deref(), Some("nve://doc/1"));
    assert_eq!(handle.take_pending_url().unwrap().as_deref(), Some("nve://doc/2"));
    assert_eq!(wire.take_pending_url(SurfaceToken::NULL), Ok(None));
    assert!(matches!(link_mem.enqueue_url("not a url"), Err(ServiceError::InvalidArg(_))));

    // A full queue evicts the oldest entry; one bounded drain empties it.
    let total = MAX_PENDING_URLS + 3;
    for i in 0..total {
        link_mem.enqueue_url(&format!("nve://burst/{i}")).unwrap();
    }
    let drained: Vec<String> = std::iter::from_fn(|| direct.take_pending_url().unwrap())
        .take(MAX_PENDING_URLS + 1)
        .collect();
    let expected: Vec<String> =
        (total - MAX_PENDING_URLS..total).map(|i| format!("nve://burst/{i}")).collect();
    assert_eq!(drained, expected);

    let adapter = GenAdapter(link_mem);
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
        for method in [METHOD_OPEN_URL, METHOD_CAN_OPEN_URL, METHOD_TAKE_PENDING_URL, 99] {
            let _ = dispatch_linking_wire(&adapter, SurfaceToken::NULL, method, &buf, |_| {});
        }
    }
}

#[test]
fn native_linking_enforces_validate_url_on_service_slots_and_direct_c_abi() {
    let native = Arc::new(NativeLinking::new());
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn LinkingBackend>(native.clone())
        .build();
    let handle = slots.get::<dyn LinkingBackend>().expect("linking slot");
    let owned_ops = box_linking_backend_host_ops(native);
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
        assert!(
            matches!(handle.open_url(invalid), Err(ServiceError::InvalidArg(_))),
            "ServiceSlots NativeLinking::open_url must reject {invalid:?}"
        );
        assert!(
            matches!(
                handle.can_open_url(invalid),
                Err(ServiceError::InvalidArg(_))
            ),
            "ServiceSlots NativeLinking::can_open_url must reject {invalid:?}"
        );
        assert_eq!(
            direct.open_url(invalid),
            Err(NveModStatus::InvalidArg),
            "DirectLinkingClient::open_url must reject {invalid:?}"
        );
        assert_eq!(
            direct.can_open_url(invalid),
            Err(NveModStatus::InvalidArg),
            "DirectLinkingClient::can_open_url must reject {invalid:?}"
        );
    }
    assert_eq!(direct.take_pending_url(), Ok(None));
}

#[test]
fn native_linking_inbound_queue_sink_and_macos_hook_guard() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let native = Arc::new(NativeLinking::new());
    let wake_hits = Arc::new(AtomicUsize::new(0));
    let wake_clone = Arc::clone(&wake_hits);
    native.set_wake_callback(Some(Arc::new(move || {
        wake_clone.fetch_add(1, Ordering::Relaxed);
    })));

    // Explicit opt-in macOS `kAEGetURL` hook installs & drops cleanly without panicking.
    let _hook = NativeLinking::install_macos_get_url_guard(&native);

    assert!(native.deliver_incoming_url("not a url").is_err());
    assert_eq!(wake_hits.load(Ordering::Relaxed), 0);

    native.deliver_launch_url("  nve://skia/launch \n").unwrap();
    native.deliver_launch_url("nve://skia/launch").unwrap();
    native.deliver_incoming_url("nve://skia/route?id=7").unwrap();
    assert_eq!(wake_hits.load(Ordering::Relaxed), 3);

    assert_eq!(
        native.take_pending_url().unwrap().as_deref(),
        Some("nve://skia/launch")
    );
    assert_eq!(
        native.take_pending_url().unwrap().as_deref(),
        Some("nve://skia/route?id=7")
    );
    assert_eq!(native.take_pending_url().unwrap(), None);

    #[cfg(target_os = "macos")]
    {
        assert!(native.can_open_url("https://example.com").unwrap());
        assert!(!native.can_open_url("nve-bogus-scheme-rs-xyz://open").unwrap());
    }
}

#[test]
fn linking_surface_teardown_discards_only_target_surface_urls_via_c_abi() {
    use nve_abi::SurfaceId;

    let mem = Arc::new(MemoryLinking::new());
    let owned_ops = box_linking_backend_host_ops(Arc::clone(&mem));
    let surf_a = SurfaceToken::new(SurfaceId::from_raw_or_null(5), 1);
    let surf_b = SurfaceToken::new(SurfaceId::from_raw_or_null(6), 2);
    let client_a = DirectLinkingClient::from_owned_ops(&owned_ops, surf_a).expect("client a");
    let client_b = DirectLinkingClient::from_owned_ops(&owned_ops, surf_b).expect("client b");

    mem.enqueue_url("nve://broadcast").unwrap();
    mem.enqueue_url_for_surface(surf_a, "nve://only-a").unwrap();
    mem.enqueue_url_for_surface(surf_b, "nve://only-b").unwrap();

    // Tearing down surf_a through the C-ABI ops table drops only surf_a's targeted URLs.
    owned_ops.notify_surface_teardown(surf_a);

    assert_eq!(client_b.take_pending_url().unwrap().as_deref(), Some("nve://broadcast"));
    assert_eq!(client_b.take_pending_url().unwrap().as_deref(), Some("nve://only-b"));
    assert_eq!(client_b.take_pending_url().unwrap(), None);
    assert_eq!(client_a.take_pending_url().unwrap(), None);
}
