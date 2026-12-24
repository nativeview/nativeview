//! Binary navigation packet fuzz tests and `NvChannelBus` bidirectional sync tests for
//! `nativeview-router`.

use nativeview_abi::SurfaceId;
use nativeview_interop::{
    ChannelPayload, NvChannelBus, PayloadEncoding, CHANNEL_ID_NAVIGATION, TOPIC_NAVIGATION,
};
use nativeview_router::prelude::*;
use nativeview_router::{
    decode_nav_packet, decode_nav_packet_ref, encode_nav_packet, InboundApplyOutcome,
    NavDecodeError, NavEncodeError, NavPacketRef, NAV_FLAG_CAN_GO_BACK, NAV_FLAG_CAN_GO_FORWARD,
    NAV_FLAG_IS_MODAL, NAV_PACKET_MAGIC, NAV_PACKET_VERSION,
};

define_routes! {
    pub enum E2eRoute {
        #[route("/", title = "Home")]
        Home,
        #[route("/settings/profile", title = "Profile")]
        Profile,
        #[route("/issues/:id", title = "Issue Detail")]
        Issue {
            id: u64,
            #[query]
            tab: Option<String>,
        },
        #[route("/docs/*slug", title = "Docs")]
        Docs { slug: String },
        #[route("/modal/confirm/:action", title = "Confirm")]
        ConfirmModal { action: Segment },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum E2eTab {
    Home,
    Docs,
}

// ---------------------------------------------------------------------------
// 1. Binary navigation packet exact wire layout, truncation, corruption & fuzzing
// ---------------------------------------------------------------------------

#[test]
fn nav_packet_wire_layout_roundtrip_and_adversarial_fuzz() {
    let packet = NavPacket {
        action: NavigationAction::Push,
        can_go_back: true,
        can_go_forward: false,
        is_modal: true,
        stack_depth: 5,
        active_tab_index: 2,
        uri: "/issues/42?tab=comments".into(),
        tab_id: "issues".into(),
    };

    let bytes = packet.encode().unwrap();
    assert_eq!(&bytes[0..8], &NAV_PACKET_MAGIC);
    assert_eq!(bytes[8], NAV_PACKET_VERSION);
    assert_eq!(bytes[9], NavigationAction::Push as u8);
    assert_eq!(bytes[10], NAV_FLAG_CAN_GO_BACK | NAV_FLAG_IS_MODAL);
    assert_eq!(bytes[11], 0);
    assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 5);
    assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 2);
    assert_eq!(
        u16::from_le_bytes(bytes[20..22].try_into().unwrap()) as usize,
        packet.uri.len()
    );
    assert_eq!(decode_nav_packet_ref(&bytes).unwrap().to_owned(), packet);

    // Every truncation prefix returns Truncated cleanly.
    for cut in 0..bytes.len() {
        assert_eq!(decode_nav_packet(&bytes[..cut]), Err(NavDecodeError::Truncated));
    }

    let mut trailing = bytes.clone();
    trailing.push(0x99);
    assert_eq!(decode_nav_packet(&trailing), Err(NavDecodeError::TrailingBytes(1)));

    let mut bad = bytes.clone();
    bad[0] = b'X';
    assert!(matches!(decode_nav_packet(&bad), Err(NavDecodeError::InvalidMagic(_))));

    let mut bad = bytes.clone();
    bad[8] = 99;
    assert_eq!(decode_nav_packet(&bad), Err(NavDecodeError::UnsupportedVersion(99)));

    for invalid_action in 9u8..=255 {
        let mut bad = bytes.clone();
        bad[9] = invalid_action;
        assert_eq!(
            decode_nav_packet(&bad),
            Err(NavDecodeError::InvalidAction(invalid_action))
        );
    }

    let mut bad = bytes.clone();
    bad[10] = NAV_FLAG_CAN_GO_FORWARD | 0x80;
    assert_eq!(decode_nav_packet(&bad), Err(NavDecodeError::InvalidFlags(0x82)));

    let mut bad = bytes.clone();
    bad[11] = 1;
    assert_eq!(decode_nav_packet(&bad), Err(NavDecodeError::NonZeroReserved(1)));

    let mut bad = bytes.clone();
    bad[22] = 0xFF;
    assert_eq!(decode_nav_packet(&bad), Err(NavDecodeError::InvalidUtf8("uri")));

    let mut bad = bytes.clone();
    let last = bad.len() - 1;
    bad[last] = 0xFF;
    assert_eq!(decode_nav_packet(&bad), Err(NavDecodeError::InvalidUtf8("tab_id")));

    let huge = "a".repeat(u16::MAX as usize + 1);
    assert_eq!(
        encode_nav_packet(NavPacketRef {
            action: NavigationAction::Push,
            can_go_back: false,
            can_go_forward: false,
            is_modal: false,
            stack_depth: 1,
            active_tab_index: 0,
            uri: &huge,
            tab_id: "",
        }),
        Err(NavEncodeError::UriTooLong(u16::MAX as usize + 1))
    );

    // Deterministic xorshift fuzzing -> zero panics.
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    for iter in 0..512 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let len = (seed as usize) % 64;
        let mut buf = vec![0u8; len];
        for b in &mut buf {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            *b = (seed >> 24) as u8;
        }
        if iter % 4 == 0 && buf.len() >= 8 {
            buf[0..8].copy_from_slice(&NAV_PACKET_MAGIC);
        }
        let _ = decode_nav_packet_ref(&buf);
    }
}

// ---------------------------------------------------------------------------
// 2. Live NvChannelBus bidirectional sync + loop prevention
// ---------------------------------------------------------------------------

#[test]
fn channel_bus_bidirectional_sync_retain_and_loop_prevention() {
    let mut bus = NvChannelBus::new();
    assert_eq!(bus.channel_id(TOPIC_NAVIGATION), Some(CHANNEL_ID_NAVIGATION));

    let mut router_a = RouterState::new(E2eRoute::Home);
    let mut bridge_a = RouterChannelBridge::attach(&mut bus, SurfaceId::new(10, 0), false).unwrap();

    let tr = router_a.push(E2eRoute::Profile).unwrap();
    bridge_a.publish_transition(&mut bus, &tr).unwrap();
    assert!(bridge_a.drain_inbound().is_empty());

    let retained = bus.retained(TOPIC_NAVIGATION).expect("retained nav state");
    assert_eq!(retained.sender_surface, Some(SurfaceId::new(10, 0)));
    assert_eq!(retained.encoding, PayloadEncoding::Binary);
    let retained_pkt = decode_nav_packet(retained.as_bytes()).unwrap();
    assert_eq!(retained_pkt.uri, "/settings/profile");
    assert!(retained_pkt.can_go_back);

    // Late joiner replays retained navigation packet state.
    let bridge_b = RouterChannelBridge::attach(&mut bus, SurfaceId::new(20, 0), true).unwrap();
    let mut router_b = RouterState::new(E2eRoute::Home);
    let outcomes = bridge_b.apply_inbound_to_router(&mut router_b, None);
    assert_eq!(outcomes.len(), 1);
    assert!(matches!(outcomes[0], InboundApplyOutcome::Applied(_)));
    assert_eq!(router_b.current_route(), &E2eRoute::Profile);

    // External OS deep-link command + malformed packet resilience.
    let dl_cfg = DeepLinkConfig::new()
        .with_scheme("nv")
        .with_base_prefix("/app");
    let os_pkt = NavPacket {
        action: NavigationAction::DeepLink,
        can_go_back: false,
        can_go_forward: false,
        is_modal: false,
        stack_depth: 1,
        active_tab_index: 0,
        uri: "nv://app/issues/77?tab=files".into(),
        tab_id: String::new(),
    };
    bus.publish_by_id(
        CHANNEL_ID_NAVIGATION,
        Some(SurfaceId::new(99, 0)),
        PayloadEncoding::Binary,
        ChannelPayload::from_vec(os_pkt.encode().unwrap()),
        true,
    )
    .unwrap();
    bus.publish_by_id(
        CHANNEL_ID_NAVIGATION,
        Some(SurfaceId::new(99, 0)),
        PayloadEncoding::Binary,
        ChannelPayload::from_slice(b"BAD!"),
        false,
    )
    .unwrap();
    assert_eq!(bridge_a.decode_error_count(), 1);

    let applied_a = bridge_a.apply_inbound_to_router(&mut router_a, Some(&dl_cfg));
    assert_eq!(applied_a.len(), 1);
    assert_eq!(
        router_a.current_route(),
        &E2eRoute::Issue {
            id: 77,
            tab: Some("files".into()),
        }
    );
    assert!(bridge_a.last_inbound_seq() >= 2);
    assert_eq!(bridge_a.published_count(), 1);

    // Tab router inbound SwitchTab via channel bus.
    let mut tab_router = TabRouterState::with_specs(
        vec![
            TabSpec::new(E2eTab::Home, "home", E2eRoute::Home),
            TabSpec::new(E2eTab::Docs, "docs", E2eRoute::Docs { slug: "api".into() }),
        ],
        E2eTab::Home,
    )
    .unwrap();
    let tab_bridge = RouterChannelBridge::attach(&mut bus, SurfaceId::new(30, 0), false).unwrap();
    let switch_pkt = NavPacket {
        action: NavigationAction::SwitchTab,
        can_go_back: false,
        can_go_forward: false,
        is_modal: false,
        stack_depth: 1,
        active_tab_index: 1,
        uri: "/docs/api".into(),
        tab_id: "docs".into(),
    };
    bus.publish_by_id(
        CHANNEL_ID_NAVIGATION,
        Some(SurfaceId::new(99, 0)),
        PayloadEncoding::Binary,
        ChannelPayload::from_vec(switch_pkt.encode().unwrap()),
        true,
    )
    .unwrap();
    let tab_outcomes = tab_bridge.apply_inbound_to_tabs(&mut tab_router, None);
    assert_eq!(tab_outcomes.len(), 1);
    assert_eq!(tab_router.active_tab(), E2eTab::Docs);
    bridge_a.detach(&mut bus).unwrap();
}
