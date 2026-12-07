//! Comprehensive unit and end-to-end tests for the Wave 3.21 horizontal multi-node room broker:
//!
//! 1. Binary `NVSB` v1 codec round-trip (stack-buffered small frames + heap-spilled large frames)
//!    and strict malformed/truncated/oversized/reserved-flags/trailing-bytes/zero-node rejection.
//! 2. 3-node `MemoryRoomBroker` CRDT convergence (`LWW`, `RGA`, `OR-Set`, `PN-Counter`), presence
//!    & `PeerLeft` propagation, UI subscription presence-isolation (`MetaOnly` vs `Full`), strict
//!    self-echo/loop suppression, simulated partition + `trigger_resync_all()`, and RAII `Drop`
//!    detach.
//! 3. Live loopback 2-node `SyncWireServer` + `TcpRoomRelay` + `TcpRoomBroker` E2E over real
//!    QUIC/WSS: live CRDT + cursor sync across nodes, full relay kill/restart partition with
//!    concurrent edits on both sides, automatic `ResyncRequired` anti-entropy convergence, and
//!    abrupt client disconnect `PeerLeft` propagation.
//! 4. `TcpRoomRelay` DoS hardening: malformed frame rejection and slow-consumer eviction.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nativeview_codec::CodecError;
use nativeview_interop::crdt::PeerId;
use nativeview_sync::{
    decode_presence_meta, encode_single_presence_into, PeerRole, PresenceEntryRef, PresenceOp,
    RoomConfig, RoomHandle, RoomId, RoomStatus, SessionId, SyncBody, SyncCounterKey, SyncFrame,
    SyncKey, SyncListKey, PRESENCE_SINGLE_UPDATE_BUF_LEN, RESERVED_SERVER_PEER_MIN,
};
use nativeview_sync_server::{
    encode_room_packet, encode_room_packet_into, with_encoded_room_packet, MemoryRoomBroker,
    PresenceSubscription, RoomBroker, RoomBrokerCodecError, RoomBrokerKind, RoomBrokerNotification,
    RoomBrokerPacketView, RoomRegistry, RoomUiEvent, SyncWireServer, SyncWireServerConfig,
    TcpRoomBroker, TcpRoomBrokerConfig, TcpRoomRelay, TcpRoomRelayConfig, WireSyncTransport,
    MAX_ROOM_BROKER_FRAME_BYTES, MAX_ROOM_BROKER_PAYLOAD_BYTES, ROOM_BROKER_HEADER_LEN,
    ROOM_BROKER_MAGIC, ROOM_BROKER_STACK_BUF_LEN, ROOM_BROKER_VERSION,
};
use nativeview_wire::{
    NvWireClientConfig, NvWireServer, NvWireServerConfig, NvWireTransportKind, NvWireUri,
    ReconnectConfig,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const TITLE_KEY: SyncKey<String> = SyncKey::of("broker.title");
const KEY_A: SyncKey<String> = SyncKey::of("broker.part_a");
const KEY_B: SyncKey<String> = SyncKey::of("broker.part_b");
const ITEMS_KEY: SyncListKey<String> = SyncListKey::of("broker.items");
const CLICKS_KEY: SyncCounterKey = SyncCounterKey::of("broker.clicks");
const TAGS_NS: u16 = 42;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
}

fn join_local_peer(
    registry: &RoomRegistry,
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
    meta: &[u8],
    ts: u64,
) -> Vec<u8> {
    let mut stack = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let entry = PresenceEntryRef::new(peer_id, seq, cursor, false, meta).expect("entry");
    let len = encode_single_presence_into(room_id, PresenceOp::Update, ts as u32, entry, &mut stack)
        .expect("encode presence");
    stack[..len].to_vec()
}

// ============================================================================
// 1. Binary `NVSB` v1 codec round-trip & strict malformed rejection
// ============================================================================

#[test]
fn nvsb_v1_codec_roundtrip_and_strict_rejections() {
    let room_id = RoomId::of("codec-test-room");
    let kinds = [
        RoomBrokerKind::CrdtDelta,
        RoomBrokerKind::StateSnapshot,
        RoomBrokerKind::PresenceUpdate,
        RoomBrokerKind::PresenceLeave,
        RoomBrokerKind::ResyncRequest,
    ];

    // Round-trip every kind across stack-buffered (0B, 64B, 256B) and heap-spilled (4096B) payloads.
    for (idx, kind) in kinds.into_iter().enumerate() {
        let origin = (idx as u64) + 101;
        for &payload_len in &[0usize, 64, 256, ROOM_BROKER_STACK_BUF_LEN + 128, 4_096] {
            let payload: Vec<u8> = (0..payload_len).map(|i| (i.wrapping_mul(31) & 0xFF) as u8).collect();
            let owned = encode_room_packet(kind, origin, room_id, &payload).expect("encode owned");
            assert_eq!(owned.len(), ROOM_BROKER_HEADER_LEN + payload_len);
            assert_eq!(&owned[..4], &ROOM_BROKER_MAGIC);
            assert_eq!(owned[4], ROOM_BROKER_VERSION);
            assert_eq!(owned[5], kind as u8);
            assert_eq!(owned[6], 0);

            let view = RoomBrokerPacketView::decode(&owned).expect("decode owned");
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

    let valid = encode_room_packet(RoomBrokerKind::CrdtDelta, 7, room_id, b"hello").expect("valid");

    // 1. Bad magic.
    let mut bad_magic = valid.clone();
    bad_magic[0] = b'X';
    assert_eq!(
        RoomBrokerPacketView::decode(&bad_magic),
        Err(RoomBrokerCodecError::Codec(CodecError::BadMagic))
    );

    // 2. Bad version.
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

    // 3. Unknown kind discriminant.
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

    // 4. Non-zero reserved flags.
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

    // 5. Zero origin_node_id rejected on encode and decode.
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

    // 6. Truncated header and truncated payload.
    for trunc_len in [0usize, 3, 4, 26, valid.len() - 1] {
        assert!(
            matches!(
                RoomBrokerPacketView::decode(&valid[..trunc_len]),
                Err(RoomBrokerCodecError::Codec(CodecError::Truncated { .. }))
            ),
            "expected Truncated for len={trunc_len}"
        );
    }

    // 7. Trailing bytes rejected.
    let mut trailing = valid.clone();
    trailing.push(0xAA);
    assert_eq!(
        RoomBrokerPacketView::decode(&trailing),
        Err(RoomBrokerCodecError::Codec(CodecError::TrailingBytes(1)))
    );

    // 8. Oversized payload_len header field rejected.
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

    // 9. Oversized total frame rejected upfront.
    let oversized_frame = vec![0u8; MAX_ROOM_BROKER_FRAME_BYTES + 1];
    assert_eq!(
        RoomBrokerPacketView::decode(&oversized_frame),
        Err(RoomBrokerCodecError::FrameTooLarge {
            len: MAX_ROOM_BROKER_FRAME_BYTES + 1,
            max: MAX_ROOM_BROKER_FRAME_BYTES,
        })
    );

    // 10. Destination slice too small in `encode_room_packet_into`.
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

    // Assign distinct reserved server_peer_ids across nodes so concurrent server-side mutations
    // generate globally unique OpIds.
    node1.create_default_room(
        RoomConfig::new(room_id).with_server_peer_id(PeerId::new(RESERVED_SERVER_PEER_MIN + 1)),
    );
    node2.create_default_room(
        RoomConfig::new(room_id).with_server_peer_id(PeerId::new(RESERVED_SERVER_PEER_MIN + 2)),
    );
    node3.create_default_room(
        RoomConfig::new(room_id).with_server_peer_id(PeerId::new(RESERVED_SERVER_PEER_MIN + 3)),
    );

    // Reject node_id == 0 cleanly.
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

    assert_eq!(guard1.node_id(), 1);
    assert_eq!(guard2.node_id(), 2);
    assert_eq!(guard3.node_id(), 3);
    assert_eq!(broker.subscriber_count(), 3);

    // Packet observer verifying ZERO broadcast echo loops.
    let delta_packets = Arc::new(AtomicUsize::new(0));
    let delta_packets_cb = Arc::clone(&delta_packets);
    let _observer = broker.subscribe(Arc::new(move |note| {
        if let RoomBrokerNotification::Packet(view) = note
            && view.kind == RoomBrokerKind::CrdtDelta
        {
            delta_packets_cb.fetch_add(1, Ordering::Relaxed);
        }
    }));

    // UI subscriptions on node3 (MetaOnly + Full) to confirm remote updates wake local UI hosts
    // while keeping cursor moves isolated from MetaOnly.
    let mut ui_meta_only = node3
        .open_ui_subscription(room_id, PresenceSubscription::MetaOnly, 1_000)
        .expect("meta_only ui sub");
    let mut ui_full = node3
        .open_ui_subscription(room_id, PresenceSubscription::Full, 1_000)
        .expect("full ui sub");

    let mut out = Vec::new();

    // 1. LWW write on node1 -> exact 1 broker packet (no echo loop!).
    node1
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &"Shared Board".to_owned(), 1_000)?]),
            &mut out,
        )
        .expect("node1 lww");
    assert_eq!(
        delta_packets.load(Ordering::Relaxed),
        1,
        "1 local mutation must emit exactly 1 CrdtDelta packet with zero echo loops"
    );

    // 2. RGA list pushes across node2 and node3.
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

    // 3. OR-Set adds on node1 & node2, remove on node3.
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

    // 4. PN-Counter increments/decrements across all 3 nodes (+10, +7, -3 = 14).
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

    assert_eq!(
        delta_packets.load(Ordering::Relaxed),
        9,
        "9 mutations across 3 nodes must emit exactly 9 CrdtDelta packets total"
    );

    // Verify 100% CRDT convergence across all 3 nodes.
    let d1 = node1.with_room_doc(room_id, |d| d.canonical_digest()).unwrap();
    let d2 = node2.with_room_doc(room_id, |d| d.canonical_digest()).unwrap();
    let d3 = node3.with_room_doc(room_id, |d| d.canonical_digest()).unwrap();
    assert_eq!(d1, d2);
    assert_eq!(d2, d3);

    for node in [&node1, &node2, &node3] {
        let title = node
            .with_room_doc(room_id, |d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned))
            .flatten();
        assert_eq!(title.as_deref(), Some("Shared Board"));

        let clicks = node
            .with_room_doc(room_id, |d| d.read_pn_counter(CLICKS_KEY.state_key()))
            .flatten();
        assert_eq!(clicks, Some(14));

        let items: Vec<String> = node
            .with_room_doc(room_id, |d| {
                d.read_rga(ITEMS_KEY.state_key())
                    .map(|l| {
                        l.iter_visible()
                            .filter_map(|node| match &node.value {
                                nativeview_interop::crdt::CrdtValue::Utf8(s) => Some(s.clone()),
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

        let has_alpha = node
            .with_room_doc(room_id, |d| {
                d.read_orset_string(TAGS_NS)
                    .is_some_and(|s| s.contains(&"alpha".to_owned()))
            })
            .unwrap();
        let has_beta = node
            .with_room_doc(room_id, |d| {
                d.read_orset_string(TAGS_NS)
                    .is_some_and(|s| s.contains(&"beta".to_owned()))
            })
            .unwrap();
        assert!(!has_alpha);
        assert!(has_beta);
    }

    // Drain SyncDelta events from node3 UI subs so we can inspect presence events cleanly.
    let mut ui_sync_count = 0usize;
    while let Ok(ev) = ui_meta_only.rx.try_recv() {
        assert!(matches!(ev, RoomUiEvent::SyncDelta(_)));
        ui_sync_count += 1;
    }
    assert!(ui_sync_count >= 1, "node3 UI sub must receive remote SyncDelta events");
    while ui_full.rx.try_recv().is_ok() {}

    // 5. Presence + PeerLeft propagation across nodes.
    let sid_a = SessionId::new(10).unwrap();
    let peer_a = PeerId::new(100);
    let sid_b = SessionId::new(20).unwrap();
    let peer_b = PeerId::new(200);
    join_local_peer(&node1, room_id, sid_a, peer_a, 2_000);
    join_local_peer(&node2, room_id, sid_b, peer_b, 2_000);

    // Peer A joins presence with cursor + metadata "alice".
    let p_join = encode_presence_update(room_id, peer_a, 1, Some((10.0, 20.0)), b"alice", 2_010);
    out.clear();
    node1
        .handle_presence_bytes(sid_a, &p_join, 2_010, &mut out)
        .expect("peer A presence join");

    for node in [&node2, &node3] {
        let seen = node
            .with_room_presence(room_id, |p| {
                p.get(peer_a).map(|(s, m)| (s.cursor(), m.to_vec()))
            })
            .flatten();
        assert_eq!(seen, Some((Some((10.0, 20.0)), b"alice".to_vec())));
    }
    // MetaOnly UI sub on node3 MUST receive the join (meta_dirty == true).
    assert!(matches!(ui_meta_only.rx.try_recv(), Ok(RoomUiEvent::Presence(_))));
    assert!(matches!(ui_full.rx.try_recv(), Ok(RoomUiEvent::Presence(_))));

    // Pure cursor move (same meta "alice", new cursor) MUST wake Full, NOT MetaOnly!
    let p_move = encode_presence_update(room_id, peer_a, 2, Some((99.0, 144.0)), b"alice", 2_050);
    out.clear();
    node1
        .handle_presence_bytes(sid_a, &p_move, 2_050, &mut out)
        .expect("peer A cursor move");
    assert!(
        ui_meta_only.rx.try_recv().is_err(),
        "cursor-only remote presence must NEVER wake MetaOnly UI subscriptions"
    );
    assert!(matches!(ui_full.rx.try_recv(), Ok(RoomUiEvent::Presence(_))));

    // Abrupt disconnect on node1 -> PresenceLeave removes Peer A from node2 & node3 AND queues PeerLeft to Peer B.
    out.clear();
    node2.drain_room_outbound(room_id, &mut out);
    out.clear();
    assert_eq!(
        node1.on_peer_disconnected(sid_a, 2_100, &mut out),
        Some(room_id)
    );
    assert!(node2
        .with_room_presence(room_id, |p| p.get(peer_a).is_none())
        .unwrap());
    assert!(node3
        .with_room_presence(room_id, |p| p.get(peer_a).is_none())
        .unwrap());
    let mut node2_out = Vec::new();
    node2.drain_room_outbound(room_id, &mut node2_out);
    assert!(
        node2_out
            .iter()
            .any(|(sid, pkt)| *sid == sid_b && pkt.payload.get(1) == Some(&(PresenceOp::PeerLeft as u8))),
        "Peer B on node2 must receive reliable PeerLeft for abruptly disconnected Peer A on node1"
    );

    // 6. Simulated partition + `trigger_resync_all()` convergence.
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
    assert_ne!(
        node1.with_room_doc(room_id, |d| d.canonical_digest()),
        node2.with_room_doc(room_id, |d| d.canonical_digest())
    );

    broker.set_partitioned(false);
    broker.trigger_resync_all();
    let d1_post = node1.with_room_doc(room_id, |d| d.canonical_digest()).unwrap();
    let d2_post = node2.with_room_doc(room_id, |d| d.canonical_digest()).unwrap();
    let d3_post = node3.with_room_doc(room_id, |d| d.canonical_digest()).unwrap();
    assert_eq!(d1_post, d2_post);
    assert_eq!(d2_post, d3_post);
    assert_eq!(
        node3
            .with_room_doc(room_id, |d| d.read_lww_str(KEY_A.state_key()).map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("split-1")
    );
    assert_eq!(
        node1
            .with_room_doc(room_id, |d| d.read_lww_str(KEY_B.state_key()).map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("split-2")
    );

    // 7. RAII Drop detach on node3.
    drop(guard3);
    assert!(!node3.has_broker());
    assert_eq!(broker.subscriber_count(), 3); // node1, node2, observer

    node1
        .mutate_room_doc(
            room_id,
            |doc| Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &"After Detach".to_owned(), 4_000)?]),
            &mut out,
        )
        .expect("post detach write");
    assert_eq!(
        node2
            .with_room_doc(room_id, |d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("After Detach")
    );
    assert_eq!(
        node3
            .with_room_doc(room_id, |d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("Shared Board"),
        "detached node3 must stop receiving broker updates"
    );

    drop(guard1);
    drop(guard2);
    assert!(!node1.has_broker());
    assert!(!node2.has_broker());

    // 8. Verify MemoryRoomBroker overflow path (> 8 subscribers) delivers cleanly to all.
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
    assert_eq!(overflow_broker.subscriber_count(), 10);
    with_encoded_room_packet(RoomBrokerKind::ResyncRequest, 9, room_id, &[], |wire| {
        overflow_broker.publish_packet(wire);
    })
    .expect("encode overflow");
    assert_eq!(seen.load(Ordering::Relaxed), 10);
    drop(overflow_subs);
    assert_eq!(overflow_broker.subscriber_count(), 0);
}

// ============================================================================
// 3. Live 2-node SyncWireServer + TcpRoomRelay + TcpRoomBroker E2E & Partition
// ============================================================================

async fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    pred()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tcp_relay_and_broker_live_two_node_e2e_and_partition_recovery() {
    let room_id = RoomId::of("tcp-e2e-room");
    let relay = TcpRoomRelay::bind("127.0.0.1:0".parse().expect("addr"))
        .await
        .expect("bind TcpRoomRelay");
    let relay_addr = relay.local_addr();

    let handle = tokio::runtime::Handle::current();
    let broker_cfg = TcpRoomBrokerConfig::default()
        .with_backoff(Duration::from_millis(20), Duration::from_millis(100));
    let broker1 = Arc::new(TcpRoomBroker::connect_with_config(
        relay_addr,
        handle.clone(),
        broker_cfg,
    ));
    let broker2 = Arc::new(TcpRoomBroker::connect_with_config(
        relay_addr,
        handle,
        broker_cfg,
    ));

    assert!(
        wait_until(Duration::from_secs(3), || {
            broker1.is_connected() && broker2.is_connected() && relay.peer_count() == 2
        })
        .await,
        "both TcpRoomBrokers must connect to TcpRoomRelay"
    );

    // Boot Node 1 and Node 2 with live NvWireServers (QUIC + WSS) attached to their brokers.
    let wire1 = Arc::new(
        NvWireServer::bind_async(NvWireServerConfig::new(
            "127.0.0.1:0".parse().expect("q1"),
            "127.0.0.1:0".parse().expect("w1"),
            "cluster-tok",
        ))
        .await
        .expect("bind wire1"),
    );
    let wire2 = Arc::new(
        NvWireServer::bind_async(NvWireServerConfig::new(
            "127.0.0.1:0".parse().expect("q2"),
            "127.0.0.1:0".parse().expect("w2"),
            "cluster-tok",
        ))
        .await
        .expect("bind wire2"),
    );

    let reg1 = RoomRegistry::new();
    reg1.create_default_room(
        RoomConfig::new(room_id).with_server_peer_id(PeerId::new(RESERVED_SERVER_PEER_MIN + 11)),
    );
    let reg2 = RoomRegistry::new();
    reg2.create_default_room(
        RoomConfig::new(room_id).with_server_peer_id(PeerId::new(RESERVED_SERVER_PEER_MIN + 22)),
    );

    let srv1 = SyncWireServer::attach(
        Arc::clone(&wire1),
        reg1.clone(),
        None,
        SyncWireServerConfig::default()
            .with_presence_tick_interval(Duration::from_millis(15))
            .with_broker(Arc::clone(&broker1) as Arc<dyn RoomBroker>)
            .with_broker_node_id(101),
    )
    .expect("attach srv1");
    let srv2 = SyncWireServer::attach(
        Arc::clone(&wire2),
        reg2.clone(),
        None,
        SyncWireServerConfig::default()
            .with_presence_tick_interval(Duration::from_millis(15))
            .with_broker(Arc::clone(&broker2) as Arc<dyn RoomBroker>)
            .with_broker_node_id(202),
    )
    .expect("attach srv2");

    // Connect Client A to Node 1 and Client B to Node 2 over real loopback QUIC.
    let peer_a = PeerId::new(1_001);
    let peer_b = PeerId::new(2_002);
    let room_a = RoomHandle::local_client(room_id, peer_a);
    let room_b = RoomHandle::local_client(room_id, peer_b);

    let cert1 = wire1.cert_sha256();
    let cert2 = wire2.cert_sha256();
    let uri1 = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(wire1.quic_addr().port()),
        wss_port: None,
        token: "cluster-tok".to_owned(),
        cert_sha256: Some(cert1),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let uri2 = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(wire2.quic_addr().port()),
        wss_port: None,
        token: "cluster-tok".to_owned(),
        cert_sha256: Some(cert2),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };

    let mut client_a = WireSyncTransport::connect_sync(
        room_a.clone(),
        uri1,
        NvWireClientConfig::new("cluster-tok", "client-a").with_cert_sha256(cert1),
        ReconnectConfig::default(),
        None,
    )
    .expect("connect client A");
    let mut client_b = WireSyncTransport::connect_sync(
        room_b.clone(),
        uri2,
        NvWireClientConfig::new("cluster-tok", "client-b").with_cert_sha256(cert2),
        ReconnectConfig::default(),
        None,
    )
    .expect("connect client B");

    assert!(
        wait_until(Duration::from_secs(3), || {
            let t = now_ms();
            let _ = client_a.pump(t);
            let _ = client_b.pump(t);
            room_a.status() == RoomStatus::Connected && room_b.status() == RoomStatus::Connected
        })
        .await,
        "Client A and Client B must join their respective nodes"
    );

    // Phase 1: Client A mutates CRDT + updates cursor presence -> Client B observes live!
    room_a
        .set_lww(TITLE_KEY, &"Live Across Nodes".to_owned())
        .expect("client A set_lww");
    room_a
        .pn_increment(CLICKS_KEY.state_key(), 5)
        .expect("client A pn_increment");
    let _ = room_a
        .rga_push(ITEMS_KEY, &"from-A".to_owned())
        .expect("client A rga_push");
    room_a
        .register_local_presence(&"Alice".to_owned())
        .expect("set meta");
    room_a.set_local_cursor(123.5, 456.25);

    assert!(
        wait_until(Duration::from_secs(3), || {
            let t = now_ms();
            let _ = client_a.pump(t);
            let _ = client_b.pump(t);
            let title_ok = room_b.with_doc(|d| {
                d.read_lww_str(TITLE_KEY.state_key()) == Some("Live Across Nodes")
                    && d.read_pn_counter(CLICKS_KEY.state_key()) == Some(5)
            });
            let cursor_ok = room_b.with_presence_mut(|p| {
                p.get(peer_a).is_some_and(|(s, meta)| {
                    s.cursor() == Some((123.5, 456.25))
                        && decode_presence_meta::<String>(meta).as_deref() == Some("Alice")
                })
            });
            title_ok && cursor_ok
        })
        .await,
        "Client B on Node 2 must converge to Client A's CRDT state and observe Client A's cursor live"
    );

    // Phase 2: Kill TcpRoomRelay (network partition!), mutate on BOTH sides while disconnected!
    relay.shutdown_and_wait().await;
    assert!(
        wait_until(Duration::from_secs(3), || {
            !broker1.is_connected() && !broker2.is_connected()
        })
        .await,
        "both TcpRoomBrokers must detect relay shutdown"
    );

    room_a
        .set_lww(KEY_A, &"partition-A".to_owned())
        .expect("client A partition write");
    room_a
        .pn_increment(CLICKS_KEY.state_key(), 10)
        .expect("client A partition inc");
    let _ = room_a
        .rga_push(ITEMS_KEY, &"offline-A".to_owned())
        .expect("client A partition rga");

    room_b
        .set_lww(KEY_B, &"partition-B".to_owned())
        .expect("client B partition write");
    room_b
        .pn_increment(CLICKS_KEY.state_key(), 20)
        .expect("client B partition inc");
    let _ = room_b
        .rga_push(ITEMS_KEY, &"offline-B".to_owned())
        .expect("client B partition rga");

    assert!(
        wait_until(Duration::from_secs(3), || {
            let t = now_ms();
            let _ = client_a.pump(t);
            let _ = client_b.pump(t);
            let n1_has_a = reg1
                .with_room_doc(room_id, |d| {
                    d.read_lww_str(KEY_A.state_key()) == Some("partition-A")
                        && d.read_lww_str(KEY_B.state_key()).is_none()
                })
                .unwrap_or(false);
            let n2_has_b = reg2
                .with_room_doc(room_id, |d| {
                    d.read_lww_str(KEY_B.state_key()) == Some("partition-B")
                        && d.read_lww_str(KEY_A.state_key()).is_none()
                })
                .unwrap_or(false);
            n1_has_a && n2_has_b
        })
        .await,
        "Node 1 and Node 2 must hold divergent edits while partitioned"
    );

    // Phase 3: Restart TcpRoomRelay on the same SocketAddr -> automatic reconnect + ResyncRequired!
    let relay_restarted = TcpRoomRelay::bind(relay_addr)
        .await
        .expect("rebind TcpRoomRelay on same addr");

    assert!(
        wait_until(Duration::from_secs(4), || {
            let t = now_ms();
            let _ = client_a.pump(t);
            let _ = client_b.pump(t);
            broker1.is_connected()
                && broker2.is_connected()
                && broker1.reconnect_count() >= 1
                && broker2.reconnect_count() >= 1
                && relay_restarted.peer_count() == 2
        })
        .await,
        "both TcpRoomBrokers must auto-reconnect to restarted relay"
    );

    assert!(
        wait_until(Duration::from_secs(4), || {
            let t = now_ms();
            let _ = client_a.pump(t);
            let _ = client_b.pump(t);
            let d_n1 = reg1.with_room_doc(room_id, |d| d.canonical_digest()).unwrap();
            let d_n2 = reg2.with_room_doc(room_id, |d| d.canonical_digest()).unwrap();
            let d_a = room_a.with_doc(|d| d.canonical_digest());
            let d_b = room_b.with_doc(|d| d.canonical_digest());
            let values_ok = room_a.with_doc(|d| {
                d.read_lww_str(KEY_A.state_key()) == Some("partition-A")
                    && d.read_lww_str(KEY_B.state_key()) == Some("partition-B")
                    && d.read_pn_counter(CLICKS_KEY.state_key()) == Some(35)
            });
            values_ok && d_n1 == d_n2 && d_n1 == d_a && d_a == d_b
        })
        .await,
        "Node 1, Node 2, Client A, and Client B must converge 100% after partition recovery"
    );

    // Phase 4: Abrupt disconnect of Client A on Node 1 -> PeerLeft evicts Client A on Client B!
    client_a.abort_abrupt();
    assert!(
        wait_until(Duration::from_secs(3), || {
            let t = now_ms();
            let _ = client_b.pump(t);
            room_b.with_presence_mut(|p| p.get(peer_a).is_none())
        })
        .await,
        "Client B on Node 2 must evict Client A after abrupt disconnect on Node 1"
    );

    srv1.shutdown();
    srv2.shutdown();
    broker1.shutdown();
    broker2.shutdown();
    wire1.shutdown();
    wire2.shutdown();
    relay_restarted.shutdown_and_wait().await;
}

// ============================================================================
// 4. TcpRoomRelay DoS hardening: malformed frame drop & slow-peer eviction
// ============================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tcp_relay_rejects_malformed_frames_and_evicts_slow_peer() {
    let relay = TcpRoomRelay::bind_with_config(
        "127.0.0.1:0".parse().expect("addr"),
        TcpRoomRelayConfig::default().with_per_peer_queue_cap(2),
    )
    .await
    .expect("bind relay");
    let addr = relay.local_addr();

    // 1. Malformed frame (invalid magic) causes relay to close the offending connection.
    let mut bad_peer = TcpStream::connect(addr).await.expect("connect bad peer");
    let bad_payload = [0u8; ROOM_BROKER_HEADER_LEN];
    bad_peer
        .write_all(&(bad_payload.len() as u32).to_le_bytes())
        .await
        .expect("write len");
    bad_peer.write_all(&bad_payload).await.expect("write body");
    let mut probe = [0u8; 1];
    let n = tokio::time::timeout(Duration::from_secs(2), bad_peer.read(&mut probe))
        .await
        .expect("timeout waiting for relay close")
        .unwrap_or(0);
    assert_eq!(n, 0, "relay must close peer sending malformed NVSB magic");

    // 2. Slow consumer whose bounded queue (cap=2) overflows is evicted cleanly.
    let _slow_peer = TcpStream::connect(addr).await.expect("connect slow peer");
    let mut sender = TcpStream::connect(addr).await.expect("connect sender");
    assert!(
        wait_until(Duration::from_secs(2), || relay.peer_count() == 2).await,
        "relay must register both slow peer and sender"
    );

    // Send a burst of large valid frames so slow_peer's TCP send buffer + bounded mpsc queue overflow.
    let room_id = RoomId::of("slow-peer-room");
    let payload = vec![0xABu8; 32 * 1024];
    let frame = encode_room_packet(RoomBrokerKind::StateSnapshot, 1, room_id, &payload)
        .expect("encode large snapshot");
    let len_le = (frame.len() as u32).to_le_bytes();
    for _ in 0..64 {
        sender.write_all(&len_le).await.expect("write len");
        sender.write_all(&frame).await.expect("write frame");
    }

    assert!(
        wait_until(Duration::from_secs(3), || relay.peer_count() == 1).await,
        "relay must evict slow consumer when its bounded outbound queue overflows"
    );

    drop(sender);
    relay.shutdown_and_wait().await;
}
