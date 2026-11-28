use std::sync::Arc;

use nve_abi::{NveModStatus, SurfaceToken};
use nve_host_services::{
    FfiHostServices, HostCallbackBridge, HostEvent, HostServiceProvider, MemoryHostServices,
    ServiceError, ServiceSlotsBuilder,
};
use nve_linking::generated::LinkingBackend as GeneratedLinkingBackend;
use nve_linking::{
    box_linking_backend_host_ops, decode_url_received_payload, dispatch_host_service,
    encode_url_received_payload, DirectLinkingClient, LinkingBackend, LinkingClient, LinkingEvent,
    MemoryLinking, NativeLinking, EVENT_URL_RECEIVED, METHOD_CAN_OPEN_URL, METHOD_INITIAL_URL,
    METHOD_OPEN_URL, SERVICE_LINKING,
};

#[test]
fn linking_roundtrip_push_events_direct_c_abi_and_wire_fuzz() {
    let link_mem = Arc::new(MemoryLinking::new());
    let host = MemoryHostServices::new().with_handler_arc(link_mem.clone());
    let client = LinkingClient::new(&host);

    link_mem.set_initial_url(Some("nve://workspace/42".into()));
    assert_eq!(
        client.initial_url().unwrap().as_deref(),
        Some("nve://workspace/42")
    );
    assert!(client.can_open_url("https://nve.dev").unwrap());
    assert!(!client.can_open_url("customscheme://x").unwrap());
    client.open_url("https://nve.dev/docs").unwrap();
    assert_eq!(
        link_mem.opened_urls(),
        vec!["https://nve.dev/docs".to_string()]
    );
    assert!(matches!(
        client.open_url("not a valid url"),
        Err(ServiceError::InvalidArg(_))
    ));

    let push_bytes = encode_url_received_payload("nve://doc/99?tab=inspect").unwrap();
    assert_eq!(push_bytes, b"nve://doc/99?tab=inspect");
    host.push_host_event(SERVICE_LINKING, EVENT_URL_RECEIVED, push_bytes);
    let polled = host.poll_host_events();
    assert_eq!(polled.len(), 1);
    let HostEvent::Push(ref push) = polled[0] else {
        panic!("expected push event");
    };
    assert_eq!(
        LinkingClient::<MemoryHostServices>::decode_push_event(push).unwrap(),
        Some(LinkingEvent::UrlReceived {
            url: "nve://doc/99?tab=inspect".into(),
        })
    );
    assert!(decode_url_received_payload(b"not a valid url").is_err());

    // Wire roundtrip across HostCallbackBridge + FfiHostServices.
    let bridge = HostCallbackBridge::new(host);
    let ffi = FfiHostServices::with_callbacks(bridge.callbacks());
    let ffi_client = LinkingClient::new(&ffi);
    assert!(ffi_client.can_open_url("https://nve.dev").unwrap());
    assert_eq!(
        ffi_client.initial_url().unwrap().as_deref(),
        Some("nve://workspace/42")
    );

    // ServiceSlots + Direct C-ABI host ops.
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn LinkingBackend>(link_mem.clone())
        .build();
    let handle = slots.get::<dyn LinkingBackend>().expect("linking slot");
    assert!(handle.can_open_url("https://nve.dev").unwrap());

    let owned_ops = box_linking_backend_host_ops(link_mem.clone());
    let direct = DirectLinkingClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    assert!(direct.can_open_url("https://nve.dev").unwrap());
    assert_eq!(direct.open_url("bad url"), Err(NveModStatus::InvalidArg));
    assert_eq!(
        direct.initial_url().unwrap().as_deref(),
        Some("nve://workspace/42")
    );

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
            99,
        ] {
            let _ = dispatch_host_service(link_mem.as_ref(), method, &buf);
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
}
