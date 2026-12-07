//! Unit and multi-node sans-I/O integration tests for the `NVSB` v1 room broker, `MemoryRoomBroker`,
//! and `RoomRegistry` broker bridge:
//!
//! 1. Binary `NVSB` v1 codec round-trip (stack-buffered & heap-spilled), `RoomBrokerHeader` decode,
//!    and strict malformed/truncated/oversized/reserved-flags/trailing-bytes/non-empty-resync rejection.
//! 2. 3-node `MemoryRoomBroker` CRDT convergence (`LWW`, `RGA`, `OR-Set`, `PN-Counter`), presence &
//!    `PeerLeft`, UI `MetaOnly` vs `Full` isolation, strict zero echo loops, partition resync, RAII
//!    `Drop` detach, and `> 8` subscriber overflow path.
//! 3. Disjoint CSPRNG-prefixed `UiRoomSubscription::host_peer` IDs across nodes + `commit_host_records`.
//! 4. Superseded `RoomBrokerBridgeGuard` re-attach race safety (`attachment_id` verification).
//! 5. Skipped / policy-rejected ops on Node 1 never stalling Node 2 with `OutOfOrderGapLimitExceeded`.
//! 6. Stale remote `PeerLeft` protection, non-regressing delayed `BatchSnapshot` seq, local-only TTL
//!    expiry `PresenceLeave`, same-room re-join `old_peer` leave, and `PRESENCE_FLAG_LEAVING` kind.
//! 7. Multi-room isolation, unknown `room_id`, and corrupted / mismatched-`room_id` inner payloads.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_codec::CodecError;
use nativeview_interop::crdt::{CrdtRecord, CrdtValue, PeerId};
use nativeview_sync::{
    encode_single_presence_into, is_reserved_server_peer, PeerPrincipal, PeerRole,
    PresenceEntryRef, PresenceOp, RoomConfig, RoomId, RoomPolicy, SessionId, SyncBody,
    SyncCounterKey, SyncFrame, SyncKey, SyncListKey, SyncRejectReason,
    PRESENCE_SINGLE_UPDATE_BUF_LEN, RESERVED_SERVER_NODE_PEER_MIN, RESERVED_SERVER_PEER_MIN,
};
use nativeview_sync_server::{
    encode_room_packet, encode_room_packet_into, with_encoded_room_packet, MemoryRoomBroker,
    PresenceSubscription, RoomBroker, RoomBrokerCodecError, RoomBrokerHeader, RoomBrokerKind,
    RoomBrokerNotification, RoomBrokerPacketView, RoomRegistry, RoomUiEvent,
    SyncPresenceTickScratch, MAX_ROOM_BROKER_FRAME_BYTES, MAX_ROOM_BROKER_PAYLOAD_BYTES,
    ROOM_BROKER_HEADER_LEN, ROOM_BROKER_MAGIC, ROOM_BROKER_STACK_BUF_LEN, ROOM_BROKER_VERSION,
};

const TITLE_KEY: SyncKey<String> = SyncKey::of("broker.title");
const KEY_A: SyncKey<String> = SyncKey::of("broker.part_a");
const KEY_B: SyncKey<String> = SyncKey::of("broker.part_b");
const ITEMS_KEY: SyncListKey<String> = SyncListKey::of("broker.items");
const CLICKS_KEY: SyncCounterKey = SyncCounterKey::of("broker.clicks");
const TAGS_NS: u16 = 42;

fn join_local_peer<P: RoomPolicy + Send + 'static>(
    registry: &RoomRegistry<P>,
    room_id: RoomId,
    sid: SessionId,
    peer_id: PeerId,
    ts: u64,
) {
    let join = SyncFrame::new(
        room_id,
        SyncBody::JoinRoom {
            peer_id,
            role: PeerRole::CrdtPeer,
            token: String::new(),
            version_vector: Default::default(),
        },
    )
    .encode_bytes()
    .expect("encode join");
    let mut outbound = Vec::new();
    registry
        .handle_sync_frame_bytes(sid, &join, ts, &mut outbound)
        .expect("join local peer");
}

fn encode_presence_update(
    room_id: RoomId,
    peer_id: PeerId,
    seq: u32,
    cursor: Option<(f32, f32)>,
    leaving: bool,
    meta: &[u8],
    ts: u64,
) -> Vec<u8> {
    let mut stack = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let entry = PresenceEntryRef::new(peer_id, seq, cursor, leaving, meta).expect("entry");
    let len =
        encode_single_presence_into(room_id, PresenceOp::Update, ts as u32, entry, &mut stack)
            .expect("encode presence");
    stack[..len].to_vec()
}

// ============================================================================
// 1. Binary `NVSB` v1 codec round-trip & strict malformed rejection
// ============================================================================

#[test]
fn nvsb_v1_codec_roundtrip_and_strict_rejections() {
    let room_id = RoomId::of("codec-test-room");
    let payload_kinds = [
        RoomBrokerKind::CrdtDelta,
        RoomBrokerKind::StateSnapshot,
        RoomBrokerKind::PresenceUpdate,
        RoomBrokerKind::PresenceLeave,
    ];

    for (idx, kind) in payload_kinds.into_iter().enumerate() {
        let origin = (idx as u64) + 101;
        for &payload_len in &[0usize, 64, 256, ROOM_BROKER_STACK_BUF_LEN + 128, 4_096] {
            let payload: Vec<u8> = (0..payload_len)
                .map(|i| (i.wrapping_mul(31) & 0xFF) as u8)
                .collect();
            let owned = encode_room_packet(kind, origin, room_id, &payload).expect("encode owned");
            assert_eq!(owned.len(), ROOM_BROKER_HEADER_LEN + payload_len);
            assert_eq!(&owned[..4], &ROOM_BROKER_MAGIC);
            assert_eq!(owned[4], ROOM_BROKER_VERSION);
            assert_eq!(owned[5], kind as u8);
            assert_eq!(owned[6], 0);

            let hdr_arr: [u8; ROOM_BROKER_HEADER_LEN] =
                owned[..ROOM_BROKER_HEADER_LEN].try_into().unwrap();
            let hdr = RoomBrokerHeader::decode(&hdr_arr).expect("decode header");
            let from_hdr = hdr
                .into_view(&owned[ROOM_BROKER_HEADER_LEN..])
                .expect("into_view");

            let view = RoomBrokerPacketView::decode(&owned).expect("decode owned");
            assert_eq!(view, from_hdr);
            assert_eq!(view.kind, kind);
            assert_eq!(view.flags, 0);
            assert_eq!(view.origin_node_id, origin);
            assert_eq!(view.room_id, room_id);
            assert_eq!(view.payload, payload.as_slice());

            with_encoded_room_packet(kind, origin, room_id, &payload, |wire| {
                assert_eq!(wire, owned.as_slice());
                let v2 = RoomBrokerPacketView::decode(wire).expect("decode stack/heap");
                assert_eq!(v2, view);
            })
            .expect("with_encoded_room_packet");
        }
    }

    // ResyncRequest round-trips with empty payload and rejects non-empty payload on encode & decode.
    let resync_wire = encode_room_packet(RoomBrokerKind::ResyncRequest, 5, room_id, &[])
        .expect("empty resync");
    assert_eq!(resync_wire.len(), ROOM_BROKER_HEADER_LEN);
    let resync_view = RoomBrokerPacketView::decode(&resync_wire).expect("decode empty resync");
    assert_eq!(resync_view.kind, RoomBrokerKind::ResyncRequest);
    assert!(resync_view.payload.is_empty());

    assert_eq!(
        encode_room_packet(RoomBrokerKind::ResyncRequest, 5, room_id, b"nope"),
        Err(RoomBrokerCodecError::InvalidResyncPayload)
    );
    assert_eq!(
        with_encoded_room_packet(RoomBrokerKind::ResyncRequest, 5, room_id, b"nope", |_| ()),
        Err(RoomBrokerCodecError::InvalidResyncPayload)
    );
    let mut bad_resync = resync_wire.clone();
    bad_resync[23..27].copy_from_slice(&1u32.to_le_bytes());
    bad_resync.push(0xFF);
    assert_eq!(
        RoomBrokerPacketView::decode(&bad_resync),
        Err(RoomBrokerCodecError::InvalidResyncPayload)
    );

    let valid =
        encode_room_packet(RoomBrokerKind::CrdtDelta, 7, room_id, b"hello").expect("valid");

    // Bad magic.
    let mut bad_magic = valid.clone();
    bad_magic[0] = b'X';
    assert_eq!(
        RoomBrokerPacketView::decode(&bad_magic),
        Err(RoomBrokerCodecError::Codec(CodecError::BadMagic))
    );

    // Bad version.
    for bad_ver in [0u8, 2, 255] {
        let mut buf = valid.clone();
        buf[4] = bad_ver;
        assert_eq!(
            RoomBrokerPacketView::decode(&buf),
            Err(RoomBrokerCodecError::Codec(CodecError::BadVersion(
                u32::from(bad_ver)
            )))
        );
    }

    // Unknown kind discriminant.
    for bad_kind in [0u8, 6, 99, 255] {
        let mut buf = valid.clone();
        buf[5] = bad_kind;
        assert_eq!(
            RoomBrokerPacketView::decode(&buf),
            Err(RoomBrokerCodecError::Codec(CodecError::BadEnum {
                ty: "RoomBrokerKind",
                raw: i64::from(bad_kind),
            }))
        );
    }

    // Non-zero reserved flags.
    for bad_flag in [1u8, 0x80, 0xFF] {
        let mut buf = valid.clone();
        buf[6] = bad_flag;
        assert_eq!(
            RoomBrokerPacketView::decode(&buf),
            Err(RoomBrokerCodecError::Codec(CodecError::NonZeroReserved(
                u64::from(bad_flag)
            )))
        );
    }

    // Zero origin_node_id rejected on encode and decode.
    let mut zero_origin = valid.clone();
    zero_origin[7..15].fill(0);
    assert_eq!(
        RoomBrokerPacketView::decode(&zero_origin),
        Err(RoomBrokerCodecError::ZeroOriginNodeId)
    );
    assert_eq!(
        encode_room_packet(RoomBrokerKind::CrdtDelta, 0, room_id, b"hi"),
        Err(RoomBrokerCodecError::ZeroOriginNodeId)
    );
    assert_eq!(
        with_encoded_room_packet(RoomBrokerKind::CrdtDelta, 0, room_id, b"hi", |_| ()),
        Err(RoomBrokerCodecError::ZeroOriginNodeId)
    );

    // Truncated header and truncated payload.
    for trunc_len in [0usize, 3, 4, 26, valid.len() - 1] {
        assert!(
            matches!(
                RoomBrokerPacketView::decode(&valid[..trunc_len]),
                Err(RoomBrokerCodecError::Codec(CodecError::Truncated { .. }))
            ),
            "expected Truncated for len={trunc_len}"
        );
    }

    // Trailing bytes rejected.
    let mut trailing = valid.clone();
    trailing.push(0xAA);
    assert_eq!(
        RoomBrokerPacketView::decode(&trailing),
        Err(RoomBrokerCodecError::Codec(CodecError::TrailingBytes(1)))
    );

    // Oversized payload_len header field rejected.
    let mut huge_len = valid.clone();
    let over_max = (MAX_ROOM_BROKER_PAYLOAD_BYTES as u32) + 1;
    huge_len[23..27].copy_from_slice(&over_max.to_le_bytes());
    assert_eq!(
        RoomBrokerPacketView::decode(&huge_len),
        Err(RoomBrokerCodecError::Codec(CodecError::LenOverflow {
            len: over_max as usize,
            max: MAX_ROOM_BROKER_PAYLOAD_BYTES,
        }))
    );

    // Oversized total frame rejected upfront.
    let oversized_frame = vec![0u8; MAX_ROOM_BROKER_FRAME_BYTES + 1];
    assert_eq!(
        RoomBrokerPacketView::decode(&oversized_frame),
        Err(RoomBrokerCodecError::FrameTooLarge {
            len: MAX_ROOM_BROKER_FRAME_BYTES + 1,
            max: MAX_ROOM_BROKER_FRAME_BYTES,
        })
    );

    // Destination slice too small in `encode_room_packet_into`.
    let mut tiny_dst = [0u8; ROOM_BROKER_HEADER_LEN];
    assert_eq!(
        encode_room_packet_into(
            RoomBrokerKind::CrdtDelta,
            1,
            room_id,
            b"abc",
            &mut tiny_dst,
        ),
        Err(RoomBrokerCodecError::Codec(CodecError::Truncated {
            needed: ROOM_BROKER_HEADER_LEN + 3,
            remaining: ROOM_BROKER_HEADER_LEN,
        }))
    );
}

// ============================================================================
// 2. 3-node MemoryRoomBroker: CRDTs, presence, PeerLeft, loop suppression, partition, Drop
// ============================================================================

#[test]
fn memory_broker_three_node_crdt_presence_peer_left_and_raii_detach() {
    let room_id = RoomId::of("cluster-3node");
    let broker = Arc::new(MemoryRoomBroker::new());

    let node1 = RoomRegistry::new();
    let node2 = RoomRegistry::new();
    let node3 = RoomRegistry::new();

    node1.create_default_room(
        RoomConfig::new(room_id)
            .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 1)),
    );
    node2.create_default_room(
        RoomConfig::new(room_id)
            .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 2)),
    );
    node3.create_default_room(
        RoomConfig::new(room_id)
            .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 3)),
    );

    assert!(node1
        .attach_broker_with_node_id(0, Arc::clone(&broker) as Arc<dyn RoomBroker>)
        .is_err());

    let guard1 = node1
        .attach_broker_with_node_id(1, Arc::clone(&broker) as Arc<dyn RoomBroker>)
        .expect("attach node1");
    let guard2 = node2
        .attach_broker_with_node_id(2, Arc::clone(&broker) as Arc<dyn RoomBroker>)
        .expect("attach node2");
    let guard3 = node3
        .attach_broker_with_node_id(3, Arc::clone(&broker) as Arc<dyn RoomBroker>)
        .expect("attach node3");

    assert_eq!(broker.subscriber_count(), 3);

    let delta_packets = Arc::new(AtomicUsize::new(0));
    let delta_packets_cb = Arc::clone(&delta_packets);
    let _observer = broker.subscribe(Arc::new(move |note| {
        if let RoomBrokerNotification::Packet(view) = note
            && view.kind == RoomBrokerKind::CrdtDelta
        {
            delta_packets_cb.fetch_add(1, Ordering::Relaxed);
        }
    }));

    let mut ui_meta_only = node3
        .open_ui_subscription(room_id, PresenceSubscription::MetaOnly, 1_000)
        .expect("meta_only ui sub");
    let mut ui_full = node3
        .open_ui_subscription(room_id, PresenceSubscription::Full, 1_000)
        .expect("full ui sub");

    let mut out = Vec::new();
    node1
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &"Shared Board".to_owned(), 1_000)?]),
            &mut out,
        )
        .expect("node1 lww");
    assert_eq!(delta_packets.load(Ordering::Relaxed), 1);

    node2
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.rga_push(ITEMS_KEY.state_key(), &"item-n2".to_owned())?.1]),
            &mut out,
        )
        .expect("node2 rga");
    node3
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.rga_push(ITEMS_KEY.state_key(), &"item-n3".to_owned())?.1]),
            &mut out,
        )
        .expect("node3 rga");

    node1
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.orset_add_string(TAGS_NS, "alpha".to_owned())?.1]),
            &mut out,
        )
        .expect("node1 orset add");
    node2
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.orset_add_string(TAGS_NS, "beta".to_owned())?.1]),
            &mut out,
        )
        .expect("node2 orset add");
    node3
        .mutate_room_doc(
            room_id,
            |doc| doc.orset_remove_string(TAGS_NS, "alpha"),
            &mut out,
        )
        .expect("node3 orset remove");

    node1
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.pn_increment(CLICKS_KEY.state_key(), 10)?]),
            &mut out,
        )
        .expect("node1 pn");
    node2
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.pn_increment(CLICKS_KEY.state_key(), 7)?]),
            &mut out,
        )
        .expect("node2 pn");
    node3
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.pn_decrement(CLICKS_KEY.state_key(), 3)?]),
            &mut out,
        )
        .expect("node3 pn");

    assert_eq!(delta_packets.load(Ordering::Relaxed), 9);

    let d1 = node1.with_room_doc(room_id, |d| d.canonical_digest()).unwrap();
    let d2 = node2.with_room_doc(room_id, |d| d.canonical_digest()).unwrap();
    let d3 = node3.with_room_doc(room_id, |d| d.canonical_digest()).unwrap();
    assert_eq!(d1, d2);
    assert_eq!(d2, d3);

    for node in [&node1, &node2, &node3] {
        assert_eq!(
            node.with_room_doc(room_id, |d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned))
                .flatten()
                .as_deref(),
            Some("Shared Board")
        );
        assert_eq!(
            node.with_room_doc(room_id, |d| d.read_pn_counter(CLICKS_KEY.state_key()))
                .flatten(),
            Some(14)
        );
        let items: Vec<String> = node
            .with_room_doc(room_id, |d| {
                d.read_rga(ITEMS_KEY.state_key())
                    .map(|l| {
                        l.iter_visible()
                            .filter_map(|node| match &node.value {
                                CrdtValue::Utf8(s) => Some(s.clone()),
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .unwrap();
        assert_eq!(items.len(), 2);
        assert!(items.contains(&"item-n2".to_owned()));
        assert!(items.contains(&"item-n3".to_owned()));
        assert!(!node
            .with_room_doc(room_id, |d| d
                .read_orset_string(TAGS_NS)
                .is_some_and(|s| s.contains(&"alpha".to_owned())))
            .unwrap());
        assert!(node
            .with_room_doc(room_id, |d| d
                .read_orset_string(TAGS_NS)
                .is_some_and(|s| s.contains(&"beta".to_owned())))
            .unwrap());
    }

    while let Ok(ev) = ui_meta_only.rx.try_recv() {
        assert!(matches!(ev, RoomUiEvent::SyncDelta(_)));
    }
    while ui_full.rx.try_recv().is_ok() {}

    // Presence + PeerLeft propagation.
    let sid_a = SessionId::new(10).unwrap();
    let peer_a = PeerId::new(100);
    let sid_b = SessionId::new(20).unwrap();
    let peer_b = PeerId::new(200);
    join_local_peer(&node1, room_id, sid_a, peer_a, 2_000);
    join_local_peer(&node2, room_id, sid_b, peer_b, 2_000);

    let p_join = encode_presence_update(room_id, peer_a, 1, Some((10.0, 20.0)), false, b"alice", 2_010);
    out.clear();
    node1
        .handle_presence_bytes(sid_a, &p_join, 2_010, &mut out)
        .expect("peer A presence join");
    assert!(matches!(ui_meta_only.rx.try_recv(), Ok(RoomUiEvent::Presence(_))));
    assert!(matches!(ui_full.rx.try_recv(), Ok(RoomUiEvent::Presence(_))));

    let p_move = encode_presence_update(room_id, peer_a, 2, Some((99.0, 144.0)), false, b"alice", 2_050);
    out.clear();
    node1
        .handle_presence_bytes(sid_a, &p_move, 2_050, &mut out)
        .expect("peer A cursor move");
    assert!(ui_meta_only.rx.try_recv().is_err());
    assert!(matches!(ui_full.rx.try_recv(), Ok(RoomUiEvent::Presence(_))));

    node2.drain_room_outbound(room_id, &mut out);
    out.clear();
    assert_eq!(node1.on_peer_disconnected(sid_a, 2_100, &mut out), Some(room_id));
    assert!(node2.with_room_presence(room_id, |p| p.get(peer_a).is_none()).unwrap());
    assert!(node3.with_room_presence(room_id, |p| p.get(peer_a).is_none()).unwrap());
    let mut node2_out = Vec::new();
    node2.drain_room_outbound(room_id, &mut node2_out);
    assert!(node2_out
        .iter()
        .any(|(sid, pkt)| *sid == sid_b && pkt.payload.get(1) == Some(&(PresenceOp::PeerLeft as u8))));

    // Simulated partition + trigger_resync_all().
    broker.set_partitioned(true);
    node1
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.set_lww(KEY_A.state_key(), &"split-1".to_owned(), 3_000)?]),
            &mut out,
        )
        .expect("split node1");
    node2
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.set_lww(KEY_B.state_key(), &"split-2".to_owned(), 3_000)?]),
            &mut out,
        )
        .expect("split node2");
    broker.set_partitioned(false);
    broker.trigger_resync_all();
    assert_eq!(
        node1.with_room_doc(room_id, |d| d.canonical_digest()),
        node2.with_room_doc(room_id, |d| d.canonical_digest())
    );
    assert_eq!(
        node2.with_room_doc(room_id, |d| d.canonical_digest()),
        node3.with_room_doc(room_id, |d| d.canonical_digest())
    );

    // RAII Drop detach on node3.
    drop(guard3);
    assert!(!node3.has_broker());
    node1
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &"After Detach".to_owned(), 4_000)?]),
            &mut out,
        )
        .expect("post detach write");
    assert_eq!(
        node3
            .with_room_doc(room_id, |d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("Shared Board")
    );
    drop(guard1);
    drop(guard2);

    // > 8 subscribers overflow fanout path.
    let overflow_broker = MemoryRoomBroker::new();
    let seen = Arc::new(AtomicUsize::new(0));
    let mut overflow_subs = Vec::new();
    for _ in 0..10 {
        let s = Arc::clone(&seen);
        overflow_subs.push(overflow_broker.subscribe(Arc::new(move |note| {
            if matches!(note, RoomBrokerNotification::Packet(_)) {
                s.fetch_add(1, Ordering::Relaxed);
            }
        })));
    }
    with_encoded_room_packet(RoomBrokerKind::ResyncRequest, 9, room_id, &[], |wire| {
        overflow_broker.publish_packet(wire);
    })
    .expect("encode overflow");
    assert_eq!(seen.load(Ordering::Relaxed), 10);
}

// ============================================================================
// 3. Disjoint UI host_peer IDs across nodes & commit_host_records convergence
// ============================================================================

#[test]
fn ui_host_peer_ids_disjoint_across_nodes_and_commit_host_records_converges() {
    let room_id = RoomId::of("ui-host-disjoint");
    let broker = Arc::new(MemoryRoomBroker::new());
    let node1 = RoomRegistry::new();
    let node2 = RoomRegistry::new();
    let s1 = PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 1);
    let s2 = PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 2);
    node1.create_default_room(RoomConfig::new(room_id).with_server_peer_id(s1));
    node2.create_default_room(RoomConfig::new(room_id).with_server_peer_id(s2));
    let _g1 = node1.attach_broker(Arc::clone(&broker) as Arc<dyn RoomBroker>);
    let _g2 = node2.attach_broker(Arc::clone(&broker) as Arc<dyn RoomBroker>);

    let sub1 = node1
        .open_ui_subscription(room_id, PresenceSubscription::None, 1_000)
        .expect("sub1");
    let sub2 = node2
        .open_ui_subscription(room_id, PresenceSubscription::None, 1_000)
        .expect("sub2");

    assert!(is_reserved_server_peer(sub1.host_peer));
    assert!(is_reserved_server_peer(sub2.host_peer));
    assert!(sub1.host_peer.as_u64() >= RESERVED_SERVER_PEER_MIN);
    assert!(sub1.host_peer.as_u64() < RESERVED_SERVER_NODE_PEER_MIN);
    assert!(sub2.host_peer.as_u64() >= RESERVED_SERVER_PEER_MIN);
    assert!(sub2.host_peer.as_u64() < RESERVED_SERVER_NODE_PEER_MIN);
    assert_ne!(sub1.host_peer, sub2.host_peer);
    assert_ne!(sub1.host_peer, s1);
    assert_ne!(sub2.host_peer, s2);

    // Concurrent host-UI mutations on both nodes must generate distinct OpIds and converge.
    let mut out = Vec::new();
    let _ = sub1.room_handle.pn_increment(CLICKS_KEY.state_key(), 4).unwrap();
    let _ = sub1.room_handle.rga_push(ITEMS_KEY, &"ui-1".to_owned()).unwrap();
    let mut recs1 = Vec::new();
    sub1.room_handle.take_host_records(&mut recs1);
    sub1.commit_host_records(recs1, 1_010, &mut out).expect("commit1");

    let _ = sub2.room_handle.pn_increment(CLICKS_KEY.state_key(), 6).unwrap();
    let _ = sub2.room_handle.rga_push(ITEMS_KEY, &"ui-2".to_owned()).unwrap();
    let mut recs2 = Vec::new();
    sub2.room_handle.take_host_records(&mut recs2);
    sub2.commit_host_records(recs2, 1_020, &mut out).expect("commit2");

    assert_eq!(
        node1.with_room_doc(room_id, |d| d.canonical_digest()),
        node2.with_room_doc(room_id, |d| d.canonical_digest())
    );
    assert_eq!(
        node1
            .with_room_doc(room_id, |d| d.read_pn_counter(CLICKS_KEY.state_key()))
            .flatten(),
        Some(10)
    );
    assert_eq!(
        node2
            .with_room_doc(room_id, |d| d.read_rga(ITEMS_KEY.state_key()).map(|l| l.visible_len()))
            .flatten(),
        Some(2)
    );
}

// ============================================================================
// 4. Superseded RoomBrokerBridgeGuard re-attach race safety
// ============================================================================

#[test]
fn superseded_guard_ignores_stale_broker_and_drop_preserves_new_attachment() {
    let room_id = RoomId::of("reattach-safety");
    let broker_old = Arc::new(MemoryRoomBroker::new());
    let broker_new = Arc::new(MemoryRoomBroker::new());
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id));

    let guard_old = registry
        .attach_broker_with_node_id(10, Arc::clone(&broker_old) as Arc<dyn RoomBroker>)
        .expect("attach old");
    let guard_new = registry
        .attach_broker_with_node_id(20, Arc::clone(&broker_new) as Arc<dyn RoomBroker>)
        .expect("attach new");

    // A packet arriving on `broker_old` while `guard_old` is still alive MUST be ignored because
    // `attachment_id` has been superseded by `guard_new`.
    let sender_node = RoomRegistry::new();
    sender_node.create_default_room(
        RoomConfig::new(room_id)
            .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 9)),
    );
    let _g_sender = sender_node
        .attach_broker_with_node_id(99, Arc::clone(&broker_old) as Arc<dyn RoomBroker>)
        .expect("attach sender");
    let mut out = Vec::new();
    sender_node
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &"Stale Broker".to_owned(), 1_000)?]),
            &mut out,
        )
        .expect("mutate on old broker");
    assert_eq!(
        registry
            .with_room_doc(room_id, |d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned))
            .flatten(),
        None,
        "superseded broker callback must be rejected by attachment_id check"
    );

    // Dropping `guard_old` MUST NOT detach `guard_new`.
    drop(guard_old);
    assert!(registry.has_broker());

    let peer_new = RoomRegistry::new();
    peer_new.create_default_room(
        RoomConfig::new(room_id)
            .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 8)),
    );
    let _g_peer = peer_new
        .attach_broker_with_node_id(21, Arc::clone(&broker_new) as Arc<dyn RoomBroker>)
        .expect("attach peer_new");
    registry
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &"Live New Broker".to_owned(), 2_000)?]),
            &mut out,
        )
        .expect("mutate on new broker");
    assert_eq!(
        peer_new
            .with_room_doc(room_id, |d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("Live New Broker")
    );

    drop(guard_new);
    assert!(!registry.has_broker());
}

// ============================================================================
// 5. Skipped / policy-rejected ops on Node 1 never stall Node 2 gap budget
// ============================================================================

struct RejectOddSeqPolicy;

impl RoomPolicy for RejectOddSeqPolicy {
    fn validate_record(
        &self,
        _principal: &PeerPrincipal,
        record: &CrdtRecord,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        let op = nativeview_sync::record_op_id(record);
        if op.seq % 2 == 1 {
            return Err((SyncRejectReason::Unauthorized, "odd seq rejected"));
        }
        Ok(())
    }
}

#[test]
fn skipped_and_rejected_ops_on_node1_do_not_stall_node2_gap_limit() {
    let room_id = RoomId::of("gap-limit-resilience");
    let broker = Arc::new(MemoryRoomBroker::new());
    let node1: RoomRegistry<RejectOddSeqPolicy> = RoomRegistry::with_rooms();
    let node2: RoomRegistry<RejectOddSeqPolicy> = RoomRegistry::with_rooms();

    // Very small gap cap (2) so any unclosed causal gap would stall after 3 skipped ops.
    let cfg = RoomConfig::new(room_id).with_max_out_of_order_gaps(2);
    node1.create_room(cfg, RejectOddSeqPolicy);
    node2.create_room(cfg, RejectOddSeqPolicy);

    let _g1 = node1.attach_broker(Arc::clone(&broker) as Arc<dyn RoomBroker>);
    let _g2 = node2.attach_broker(Arc::clone(&broker) as Arc<dyn RoomBroker>);

    let sid = SessionId::new(1).unwrap();
    let peer = PeerId::new(500);
    join_local_peer(&node1, room_id, sid, peer, 1_000);

    let mut client = nativeview_sync::SyncClient::new(room_id, peer);
    let mut out = Vec::new();
    // Emit 20 sequential ops (10 odd rejected on Node 1, 10 even accepted -> 10 gaps > cap 2).
    for i in 1..=20u64 {
        let _ = client
            .set_lww(TITLE_KEY.state_key(), &format!("v{i}"), 1_000 + i)
            .expect("client set");
        let rec = client.doc().delta_since(&Default::default());
        // Send just the newest op as an incremental SyncDelta.
        let last_rec = rec.records.into_iter().last().unwrap();
        let mut vv = nativeview_interop::crdt::VersionVector::new();
        vv.observe(nativeview_sync::record_op_id(&last_rec));
        let delta = nativeview_interop::crdt::NvCrdtDelta::new(peer, vv, vec![last_rec]);
        let bytes = SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: 1,
                delta,
            },
        )
        .encode_bytes()
        .unwrap();
        out.clear();
        node1
            .handle_sync_frame_bytes(sid, &bytes, 1_000 + i, &mut out)
            .expect("node1 handle delta");
    }

    assert_eq!(
        node2
            .with_room_doc(room_id, |d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("v20"),
        "Node 2 must advance past ops skipped/rejected on Node 1 without hitting OutOfOrderGapLimitExceeded"
    );
}

// ============================================================================
// 6. Stale PeerLeft, delayed BatchSnapshot seq, TTL ownership, re-join, & leaving flag
// ============================================================================

#[test]
fn stale_remote_peer_left_delayed_snapshot_seq_rejoin_and_ttl_ownership() {
    let room_id = RoomId::of("presence-edge-cases");
    let broker = Arc::new(MemoryRoomBroker::new());
    let node1 = RoomRegistry::new();
    let node2 = RoomRegistry::new();
    node1.create_default_room(RoomConfig::new(room_id).with_presence_ttl_ms(100));
    node2.create_default_room(RoomConfig::new(room_id).with_presence_ttl_ms(100));
    let _g1 = node1.attach_broker_with_node_id(1, Arc::clone(&broker) as Arc<dyn RoomBroker>).unwrap();
    let _g2 = node2.attach_broker_with_node_id(2, Arc::clone(&broker) as Arc<dyn RoomBroker>).unwrap();

    let leave_packets = Arc::new(AtomicUsize::new(0));
    let leave_cb = Arc::clone(&leave_packets);
    let _obs = broker.subscribe(Arc::new(move |note| {
        if let RoomBrokerNotification::Packet(view) = note
            && view.kind == RoomBrokerKind::PresenceLeave
        {
            leave_cb.fetch_add(1, Ordering::Relaxed);
        }
    }));

    let sid1 = SessionId::new(1).unwrap();
    let sid2 = SessionId::new(2).unwrap();
    let peer_a = PeerId::new(10);
    let peer_b = PeerId::new(20);
    join_local_peer(&node1, room_id, sid1, peer_a, 1_000);
    join_local_peer(&node2, room_id, sid2, peer_b, 1_000);

    // 1. Stale remote PeerLeft from Node 1 MUST NOT evict active local Peer B on Node 2.
    let mut out = Vec::new();
    let p_b = encode_presence_update(room_id, peer_b, 1, Some((1.0, 2.0)), false, b"bob", 1_010);
    node2.handle_presence_bytes(sid2, &p_b, 1_010, &mut out).unwrap();
    let mut stack = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let stale_entry = PresenceEntryRef::new(peer_b, 0, None, true, &[]).unwrap();
    let stale_len =
        encode_single_presence_into(room_id, PresenceOp::PeerLeft, 1_020, stale_entry, &mut stack)
            .unwrap();
    with_encoded_room_packet(
        RoomBrokerKind::PresenceLeave,
        1,
        room_id,
        &stack[..stale_len],
        |wire| broker.publish_packet(wire),
    )
    .unwrap();
    assert!(
        node2.with_room_presence(room_id, |p| p.get(peer_b).is_some()).unwrap(),
        "stale remote PeerLeft must not evict an actively connected local session"
    );

    // 2. Delayed BatchSnapshot with older seq=1 MUST NOT regress newer remote peer at seq=5.
    let p_a5 = encode_presence_update(room_id, peer_a, 5, Some((50.0, 60.0)), false, b"v5", 1_030);
    node1.handle_presence_bytes(sid1, &p_a5, 1_030, &mut out).unwrap();
    assert_eq!(
        node2
            .with_room_presence(room_id, |p| p.get(peer_a).map(|(s, m)| (s.seq, s.cursor(), m.to_vec())))
            .flatten(),
        Some((5, Some((50.0, 60.0)), b"v5".to_vec()))
    );
    let old_entry = PresenceEntryRef::new(peer_a, 1, Some((1.0, 1.0)), false, b"v1").unwrap();
    let snap_len = encode_single_presence_into(
        room_id,
        PresenceOp::BatchSnapshot,
        1_040,
        old_entry,
        &mut stack,
    )
    .unwrap();
    with_encoded_room_packet(
        RoomBrokerKind::PresenceUpdate,
        1,
        room_id,
        &stack[..snap_len],
        |wire| broker.publish_packet(wire),
    )
    .unwrap();
    assert_eq!(
        node2
            .with_room_presence(room_id, |p| p.get(peer_a).map(|(s, m)| (s.seq, s.cursor(), m.to_vec())))
            .flatten(),
        Some((5, Some((50.0, 60.0)), b"v5".to_vec())),
        "delayed resync BatchSnapshot must not regress newer remote presence seq/cursor/meta"
    );

    // 3. TTL expiry on non-owning Node 2 must NOT publish PresenceLeave for remote Peer A,
    //    whereas TTL expiry on owning Node 1 MUST publish PresenceLeave!
    leave_packets.store(0, Ordering::Relaxed);
    let mut scratch = SyncPresenceTickScratch::with_capacity(16);
    let wall_now = nativeview_sync_server::current_epoch_ms();
    // Refresh local Peer B on Node 2 at `wall_now + 200` so only remote Peer A (stamped at `wall_now`)
    // expires on Node 2's tick at `wall_now + 250` (ttl = 100ms).
    let p_b2 = encode_presence_update(
        room_id,
        peer_b,
        2,
        Some((2.0, 3.0)),
        false,
        b"bob",
        wall_now + 200,
    );
    node2
        .handle_presence_bytes(sid2, &p_b2, wall_now + 200, &mut out)
        .unwrap();
    let (_, any_expired) = node2
        .tick_presence_into(wall_now + 250, &mut scratch, |_, _, _| {})
        .unwrap();
    assert!(any_expired, "remote Peer A must expire locally on Node 2");
    assert_eq!(
        leave_packets.load(Ordering::Relaxed),
        0,
        "non-owning node must not broadcast broker PresenceLeave when a remote peer TTL expires"
    );
    let (_, n1_expired) = node1
        .tick_presence_into(wall_now + 500, &mut scratch, |_, _, _| {})
        .unwrap();
    assert!(n1_expired, "local Peer A must expire on owning Node 1");
    assert_eq!(
        leave_packets.load(Ordering::Relaxed),
        1,
        "owning node must broadcast broker PresenceLeave when its local peer TTL expires"
    );

    // 4. PresenceOp::Update with PRESENCE_FLAG_LEAVING is classified as RoomBrokerKind::PresenceLeave.
    let p_a6 = encode_presence_update(room_id, peer_a, 6, Some((60.0, 70.0)), false, b"v6", 1_300);
    node1.handle_presence_bytes(sid1, &p_a6, 1_300, &mut out).unwrap();
    leave_packets.store(0, Ordering::Relaxed);
    let p_a_leave = encode_presence_update(room_id, peer_a, 7, None, true, b"", 1_310);
    node1.handle_presence_bytes(sid1, &p_a_leave, 1_310, &mut out).unwrap();
    assert_eq!(
        leave_packets.load(Ordering::Relaxed),
        1,
        "Update with PRESENCE_FLAG_LEAVING must publish RoomBrokerKind::PresenceLeave"
    );

    // 5. Same-room re-join under a different peer_id emits PresenceLeave for old_peer.
    let p_a8 = encode_presence_update(room_id, peer_a, 8, Some((8.0, 9.0)), false, b"a", 1_320);
    node1.handle_presence_bytes(sid1, &p_a8, 1_320, &mut out).unwrap();
    assert!(node2.with_room_presence(room_id, |p| p.get(peer_a).is_some()).unwrap());
    leave_packets.store(0, Ordering::Relaxed);
    let peer_a_new = PeerId::new(11);
    join_local_peer(&node1, room_id, sid1, peer_a_new, 1_330);
    assert_eq!(
        leave_packets.load(Ordering::Relaxed),
        1,
        "same-room rejoin under a new peer_id must publish PresenceLeave for old_peer"
    );
    assert!(node2.with_room_presence(room_id, |p| p.get(peer_a).is_none()).unwrap());
}

// ============================================================================
// 7. Multi-room isolation, unknown room_id, and corrupted / mismatched inner payloads
// ============================================================================

#[test]
fn multi_room_isolation_unknown_room_and_corrupted_mismatched_payloads() {
    let room_a = RoomId::of("iso-room-a");
    let room_b = RoomId::of("iso-room-b");
    let room_unknown = RoomId::of("iso-room-unknown");
    let broker = Arc::new(MemoryRoomBroker::new());

    let node1 = RoomRegistry::new();
    let node2 = RoomRegistry::new();
    node1.create_default_room(RoomConfig::new(room_a));
    node1.create_default_room(RoomConfig::new(room_b));
    node2.create_default_room(RoomConfig::new(room_a));
    node2.create_default_room(RoomConfig::new(room_b));
    let _g1 = node1.attach_broker_with_node_id(1, Arc::clone(&broker) as Arc<dyn RoomBroker>).unwrap();
    let _g2 = node2.attach_broker_with_node_id(2, Arc::clone(&broker) as Arc<dyn RoomBroker>).unwrap();

    let mut out = Vec::new();
    node1
        .mutate_room_doc(
            room_a,
            |doc| Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &"Only A".to_owned(), 1_000)?]),
            &mut out,
        )
        .unwrap();

    assert_eq!(
        node2
            .with_room_doc(room_a, |d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("Only A")
    );
    assert_eq!(
        node2
            .with_room_doc(room_b, |d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned))
            .flatten(),
        None,
        "Room A mutations must never leak into Room B"
    );

    // Unknown room_id, corrupted SyncFrame/PresenceFrame, and mismatched inner frame.room_id.
    for (kind, rid, payload) in [
        (RoomBrokerKind::CrdtDelta, room_unknown, b"garbage".as_slice()),
        (RoomBrokerKind::CrdtDelta, room_a, b"not-a-sync-frame".as_slice()),
        (RoomBrokerKind::PresenceUpdate, room_a, b"not-a-presence-frame".as_slice()),
        (RoomBrokerKind::ResyncRequest, room_unknown, b"".as_slice()),
    ] {
        with_encoded_room_packet(kind, 99, rid, payload, |wire| broker.publish_packet(wire))
            .unwrap();
    }

    // Valid inner SyncFrame for room_b wrapped inside outer NVSB envelope claiming room_a -> ignored!
    let mut temp_doc = nativeview_sync::SyncDoc::new(PeerId::new(777));
    let rec = temp_doc
        .set_lww(TITLE_KEY.state_key(), &"Mismatched".to_owned(), 2_000)
        .unwrap();
    let inner_b = SyncFrame::new(
        room_b,
        SyncBody::SyncDelta {
            room_epoch: 1,
            delta: nativeview_interop::crdt::NvCrdtDelta::new(
                PeerId::new(777),
                temp_doc.version_vector().clone(),
                vec![rec],
            ),
        },
    )
    .encode_bytes()
    .unwrap();
    with_encoded_room_packet(RoomBrokerKind::CrdtDelta, 99, room_a, &inner_b, |wire| {
        broker.publish_packet(wire);
    })
    .unwrap();

    assert_eq!(
        node2
            .with_room_doc(room_a, |d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("Only A")
    );
    assert_eq!(
        node2
            .with_room_doc(room_b, |d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned))
            .flatten(),
        None
    );
}
