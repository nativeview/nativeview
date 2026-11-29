use std::sync::Arc;

use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{NveModStatus, SurfaceToken};
use nve_host_services::{HostPushEvent, ServiceError, ServiceSlotsBuilder};
use nve_linking::generated::wire::{dispatch_linking_wire, WireLinkingClient};
use nve_linking::generated::LinkingBackend as GeneratedLinkingBackend;
use nve_linking::{
    box_linking_backend_host_ops, decode_linking_event, decode_url_received_payload,
    encode_url_received_payload, validate_url, DirectLinkingClient, LinkingBackend, LinkingEvent,
    MemoryLinking, NativeLinking, EVENT_URL_RECEIVED, MAX_PENDING_URLS, METHOD_CAN_OPEN_URL,
    METHOD_INITIAL_URL, METHOD_OPEN_URL, METHOD_TAKE_PENDING_URL, NVE_MOD_LINKING_SERVICE_ID,
};

struct GenAdapter(Arc<MemoryLinking>);

impl GeneratedLinkingBackend for GenAdapter {
    fn open_url(&self, url: &str) -> Result<(), NveModStatus> {
        validate_url(url).map_err(NveModStatus::from)?;
        self.0.open_url(url).map_err(NveModStatus::from)
    }
    fn can_open_url(&self, url: &str) -> Result<bool, NveModStatus> {
        validate_url(url).map_err(NveModStatus::from)?;
        self.0.can_open_url(url).map_err(NveModStatus::from)
    }
    fn initial_url(&self) -> Result<Option<String>, NveModStatus> {
        self.0.initial_url().map_err(NveModStatus::from)
    }
    fn take_pending_url(&self) -> Result<Option<String>, NveModStatus> {
        self.0.take_pending_url().map_err(NveModStatus::from)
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
fn linking_roundtrip_push_events_direct_c_abi_and_wire_fuzz() {
    let link_mem = Arc::new(MemoryLinking::new());

    // ServiceSlots single-binary dispatch.
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn LinkingBackend>(link_mem.clone())
        .build();
    let handle = slots.get::<dyn LinkingBackend>().expect("linking slot");

    link_mem.set_initial_url(Some("nve://workspace/42".into()));
    assert_eq!(
        handle.initial_url().unwrap().as_deref(),
        Some("nve://workspace/42")
    );
    assert!(handle.can_open_url("https://nve.dev").unwrap());
    assert!(!handle.can_open_url("customscheme://x").unwrap());
    handle.open_url("https://nve.dev/docs").unwrap();
    assert_eq!(
        link_mem.opened_urls(),
        vec!["https://nve.dev/docs".to_string()]
    );
    assert!(matches!(
        handle.open_url("not a valid url"),
        Err(ServiceError::InvalidArg(_))
    ));

    // Direct push event payload codec & decoder.
    let push_bytes = encode_url_received_payload("nve://doc/99?tab=inspect").unwrap();
    assert_eq!(push_bytes, b"nve://doc/99?tab=inspect");
    assert_eq!(
        decode_linking_event(&HostPushEvent {
            service_id: NVE_MOD_LINKING_SERVICE_ID.0,
            event_id: EVENT_URL_RECEIVED,
            payload: push_bytes.clone(),
        })
        .unwrap(),
        Some(LinkingEvent::UrlReceived {
            url: "nve://doc/99?tab=inspect".into(),
        })
    );
    assert_eq!(
        decode_linking_event(&HostPushEvent {
            service_id: 0xDEAD_BEEF,
            event_id: EVENT_URL_RECEIVED,
            payload: push_bytes,
        })
        .unwrap(),
        None
    );
    assert!(decode_url_received_payload(b"not a valid url").is_err());

    // Direct C-ABI host ops.
    let owned_ops = box_linking_backend_host_ops(link_mem.clone());
    let direct = DirectLinkingClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    assert!(direct.can_open_url("https://nve.dev").unwrap());
    assert_eq!(direct.open_url("bad url"), Err(NveModStatus::InvalidArg));
    assert_eq!(
        direct.initial_url().unwrap().as_deref(),
        Some("nve://workspace/42")
    );

    // Wire ByteTransport loopback.
    let wire = WireLinkingClient::new(DirectWireLoopback(GenAdapter(link_mem.clone())));
    assert!(wire.can_open_url("https://nve.dev").unwrap());
    assert_eq!(
        wire.initial_url().unwrap().as_deref(),
        Some("nve://workspace/42")
    );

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
        let _ = decode_url_received_payload(&buf);
        for method in [
            METHOD_OPEN_URL,
            METHOD_CAN_OPEN_URL,
            METHOD_INITIAL_URL,
            METHOD_TAKE_PENDING_URL,
            99,
        ] {
            let _ = dispatch_linking_wire(&adapter, method, &buf, |_| {});
        }
    }
}

#[test]
fn pending_url_queue_is_fifo_loss_free_deduplicated_and_bounded() {
    let link_mem = Arc::new(MemoryLinking::new());
    let owned_ops = box_linking_backend_host_ops(link_mem.clone());
    let direct = DirectLinkingClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireLinkingClient::new(DirectWireLoopback(GenAdapter(link_mem.clone())));
    assert_eq!(direct.take_pending_url(), Ok(None), "empty queue");

    // Cold start: launch URL recorded before any surface binds is delivered exactly once.
    link_mem.set_initial_url(Some("  nve://launch/1 ".into()));
    assert_eq!(direct.take_pending_url().unwrap().as_deref(), Some("nve://launch/1"));
    assert_eq!(direct.take_pending_url(), Ok(None), "no duplicate launch delivery");
    assert_eq!(
        direct.initial_url().unwrap().as_deref(),
        Some("nve://launch/1"),
        "initial_url latch is not consumed by take_pending_url"
    );

    // Several URLs while unbound keep FIFO order across Direct C-ABI and wire transports.
    for i in 0..3 {
        link_mem.enqueue_pending_url(format!("nve://doc/{i}")).unwrap();
    }
    assert_eq!(direct.take_pending_url().unwrap().as_deref(), Some("nve://doc/0"));
    assert_eq!(wire.take_pending_url().unwrap().as_deref(), Some("nve://doc/1"));
    assert_eq!(link_mem.take_pending_url().unwrap().as_deref(), Some("nve://doc/2"));
    assert_eq!(wire.take_pending_url(), Ok(None));

    // Invalid URLs are rejected and never queued.
    for invalid in ["", "   ", "no-scheme", "https://bad\nurl"] {
        assert!(matches!(
            link_mem.enqueue_pending_url(invalid),
            Err(ServiceError::InvalidArg(_))
        ));
    }
    link_mem.set_initial_url(Some("not a url".into()));
    assert_eq!(direct.initial_url(), Ok(None), "invalid launch URL clears the latch");
    assert_eq!(direct.take_pending_url(), Ok(None));

    // Overflow evicts the oldest entries; a bounded drain empties the queue in one pass.
    let total = MAX_PENDING_URLS + 3;
    for i in 0..total {
        link_mem.enqueue_pending_url(format!("nve://burst/{i}")).unwrap();
    }
    let drained: Vec<String> = std::iter::from_fn(|| direct.take_pending_url().unwrap())
        .take(MAX_PENDING_URLS + 1)
        .collect();
    let expected: Vec<String> = (total - MAX_PENDING_URLS..total)
        .map(|i| format!("nve://burst/{i}"))
        .collect();
    assert_eq!(drained, expected);

    link_mem.enqueue_pending_url("nve://cleared").unwrap();
    link_mem.clear_pending_urls();
    assert_eq!(direct.take_pending_url(), Ok(None));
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
