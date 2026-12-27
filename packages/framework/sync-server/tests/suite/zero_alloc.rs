//! `CountingAlloc` zero-allocation steady-state guards for `nativeview-sync-server`.
//!
//! Run with `cargo test --locked -p nativeview-sync-server --test zero_alloc -- --test-threads=1`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_backend_web::WebBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_sync::{
    PRESENCE_SINGLE_UPDATE_BUF_LEN, PeerId, PeerRole, PresenceEntryHeader, PresenceEntryRef,
    PresenceOp, RoomConfig, RoomId, SessionId, SyncBody, SyncFrame, encode_single_presence_into,
};
use nativeview_sync_server::{
    HtmlDsdConfig, HtmlDsdProjection, MemoryRoomBroker, RoomBroker, RoomBrokerKind,
    RoomBrokerNotification, RoomBrokerPacketView, RoomRegistry, SyncPresenceTickScratch,
    UiProjection, with_encoded_room_packet,
};
use nativeview_tables::tables::TextContent;
use nativeview_web_html::{StreamBoundary, StreamSlotRole};

use nativeview_test_support::count_allocs;

#[test]
fn counting_alloc_detects_heap_allocations() {
    let (_, allocs) = count_allocs(|| {
        let mut v = Vec::with_capacity(64);
        v.push(42u64);
        std::hint::black_box(v)
    });
    assert!(
        allocs >= 1,
        "CountingAlloc positive probe must observe heap allocations"
    );
}

#[test]
fn room_registry_presence_tick_64_peers_is_zero_alloc() {
    let room_id = RoomId::of("zero-alloc-presence-64");
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id).with_max_peers(128)).expect("create room");

    let mut outbound = Vec::with_capacity(256);
    let mut stack = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let peer_count = 64usize;

    for i in 1..=peer_count {
        let sid = SessionId::new(i as u32).expect("nonzero sid");
        let pid = PeerId::new(i as u64);
        let join = SyncFrame::new(
            room_id,
            SyncBody::JoinRoom {
                last_seq: 0,
                room_epoch: 0,
                accept_less: false,
                peer_id: pid,
                role: PeerRole::CrdtPeer,
                version_vector: Default::default(),
            },
        )
        .encode_bytes()
        .expect("encode join");
        outbound.clear();
        registry
            .handle_sync_frame_bytes(sid, &join, 1_000, &mut outbound)
            .expect("join room");
    }

    let mut scratch = SyncPresenceTickScratch::with_capacity(peer_count);

    // Warm pass: ingest 64 cursor updates and flush once so all Vec capacities are warmed.
    for round in 1..=2u32 {
        let ts = 2_000 + u64::from(round) * 33;
        for i in 1..=peer_count {
            let sid = SessionId::new(i as u32).expect("nonzero sid");
            let pid = PeerId::new(i as u64);
            let entry = PresenceEntryRef {
                header: PresenceEntryHeader {
                    peer_id: pid,
                    seq: round,
                    cursor_x_bits: (i as f32 + round as f32).to_bits(),
                    cursor_y_bits: (i as f32 * 2.0).to_bits(),
                    flags: 0,
                    meta_len: 0,
                },
                meta: &[],
            };
            let len = encode_single_presence_into(
                room_id,
                PresenceOp::Update,
                ts as u32,
                entry,
                &mut stack,
            )
            .expect("encode presence");
            outbound.clear();
            registry
                .handle_presence_bytes(sid, &stack[..len], ts, &mut outbound)
                .expect("ingest presence");
        }
        let _ = registry
            .tick_presence_into(ts, &mut scratch, |_rid, _sids, _bytes| {})
            .expect("warm tick");
    }

    // Queue steady-state cursor moves for all 64 peers.
    let tick_ts = 3_000u64;
    for i in 1..=peer_count {
        let sid = SessionId::new(i as u32).expect("nonzero sid");
        let pid = PeerId::new(i as u64);
        let entry = PresenceEntryRef {
            header: PresenceEntryHeader {
                peer_id: pid,
                seq: 10,
                cursor_x_bits: (i as f32 + 100.0).to_bits(),
                cursor_y_bits: (i as f32 + 200.0).to_bits(),
                flags: 0,
                meta_len: 0,
            },
            meta: &[],
        };
        let len = encode_single_presence_into(
            room_id,
            PresenceOp::Update,
            tick_ts as u32,
            entry,
            &mut stack,
        )
        .expect("encode presence");
        outbound.clear();
        registry
            .handle_presence_bytes(sid, &stack[..len], tick_ts, &mut outbound)
            .expect("ingest presence");
    }

    let mut frame_bytes_seen = 0usize;
    let mut peer_targets_seen = 0usize;
    let (res, allocs) = count_allocs(|| {
        registry.tick_presence_into(tick_ts, &mut scratch, |_rid, sids, raw| {
            frame_bytes_seen += raw.len();
            peer_targets_seen += sids.len();
        })
    });
    let (frames, any_expired) = res.expect("steady-state tick");
    assert!(
        frames >= 1,
        "expected packed presence frame(s) for 64 peers"
    );
    assert!(!any_expired);
    assert!(frame_bytes_seen > 0);
    assert_eq!(peer_targets_seen, frames * peer_count);
    assert_eq!(
        allocs, 0,
        "steady-state 64-peer RoomRegistry::tick_presence_into must perform 0 heap allocations"
    );
}

#[test]
fn html_dsd_projection_clean_frame_and_dirty_slot_scan_are_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let output_child;
    let input_child;

    {
        let mut tx = store.tx();
        let out_slot = tx.create();
        tx.edit::<StreamBoundary>(out_slot)
            .stream_slot("board-output")
            .slot_role(Some(StreamSlotRole::Output));

        let in_slot = tx.create();
        tx.edit::<StreamBoundary>(in_slot)
            .stream_slot("title-input")
            .slot_role(Some(StreamSlotRole::Input));
        tx.set_children(NodeId::ROOT, &[out_slot, in_slot]);

        output_child = tx.create();
        tx.set_children(out_slot, &[output_child]);
        tx.edit::<TextContent>(output_child).text("Initial");

        input_child = tx.create();
        tx.set_children(in_slot, &[input_child]);
        tx.edit::<TextContent>(input_child).text("Draft");

        tx.commit_into(&mut changes);
    }

    let mut proj = HtmlDsdProjection::new(WebBackend::new(), HtmlDsdConfig::default());
    let init = proj.emit_initial(&store).expect("emit_initial");
    assert!(init.is_some());

    // 1. Clean ChangeSet: both scan and emit_commit must be 0 heap allocations.
    let empty_changes = ChangeSet::default();
    let (clean_res, clean_allocs) = count_allocs(|| proj.emit_commit(&store, &empty_changes));
    assert!(clean_res.expect("clean commit").is_none());
    assert_eq!(
        clean_allocs, 0,
        "HtmlDsdProjection::emit_commit on a clean ChangeSet must perform 0 heap allocations"
    );

    // 2. Mutate ONLY inside StreamSlotRole::Input: scan + emit_commit must skip with 0 allocs!
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(input_child).text("Draft v2");
        tx.commit_into(&mut changes);
    }
    let (input_res, input_allocs) = count_allocs(|| proj.emit_commit(&store, &changes));
    assert!(
        input_res.expect("input-only commit").is_none(),
        "StreamSlotRole::Input mutations must never emit output chunks"
    );
    assert_eq!(
        input_allocs, 0,
        "HtmlDsdProjection::emit_commit on input-only changes must perform 0 heap allocations"
    );

    // 3. Mutate inside StreamSlotRole::Output: scan_dirty_output_slots itself must be 0 allocs.
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(output_child).text("Updated");
        tx.commit_into(&mut changes);
    }
    let (dirty_len, scan_allocs) =
        count_allocs(|| proj.scan_dirty_output_slots(&store, &changes).len());
    assert_eq!(dirty_len, 1);
    assert_eq!(
        scan_allocs, 0,
        "HtmlDsdProjection::scan_dirty_output_slots must perform 0 heap allocations"
    );
}

#[test]
fn nvsb_v1_stack_encode_and_decode_is_zero_alloc() {
    let room_id = RoomId::of("zero-alloc-nvsb");
    let payloads: [&[u8]; 3] = [&[], &[0x5Au8; 64], &[0xA5u8; 256]];

    for payload in payloads {
        let (decoded_len, allocs) = count_allocs(|| {
            with_encoded_room_packet(
                RoomBrokerKind::PresenceUpdate,
                7,
                room_id,
                payload,
                |wire| {
                    let view = RoomBrokerPacketView::decode(wire).expect("decode");
                    std::hint::black_box(view.payload.len())
                },
            )
            .expect("encode")
        });
        assert_eq!(decoded_len, payload.len());
        assert_eq!(
            allocs,
            0,
            "NVSB v1 stack encode/decode for {}B payload must perform 0 heap allocations",
            payload.len()
        );
    }
}

#[test]
fn memory_room_broker_steady_state_fanout_is_zero_alloc() {
    let room_id = RoomId::of("zero-alloc-broker-fanout");
    let broker = Arc::new(MemoryRoomBroker::new());
    let received_bytes = Arc::new(AtomicUsize::new(0));
    let mut subs = Vec::new();

    // Register 8 subscribers (exact inline fanout capacity).
    for node_id in 1..=8u64 {
        let counter = Arc::clone(&received_bytes);
        subs.push(broker.subscribe(Arc::new(move |note| {
            if let RoomBrokerNotification::Packet(view) = note
                && view.origin_node_id != node_id
            {
                counter.fetch_add(view.payload.len(), Ordering::Relaxed);
            }
        })));
    }

    let payload = [0x3Cu8; 128];
    // Warm pass.
    with_encoded_room_packet(RoomBrokerKind::CrdtDelta, 1, room_id, &payload, |wire| {
        broker.publish_packet(wire);
    })
    .expect("warm publish");
    received_bytes.store(0, Ordering::Relaxed);

    let (_, allocs) = count_allocs(|| {
        with_encoded_room_packet(RoomBrokerKind::CrdtDelta, 1, room_id, &payload, |wire| {
            broker.publish_packet(wire);
        })
        .expect("steady publish")
    });
    assert_eq!(received_bytes.load(Ordering::Relaxed), 7 * payload.len());
    assert_eq!(
        allocs, 0,
        "MemoryRoomBroker steady-state fanout (<= 8 subscribers, <= 256B payload) must perform 0 heap allocations"
    );
    drop(subs);
}

#[test]
fn room_registry_presence_tick_with_broker_attached_is_zero_alloc() {
    let room_id = RoomId::of("zero-alloc-tick-with-broker");
    let broker = Arc::new(MemoryRoomBroker::new());
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id).with_max_peers(32)).expect("create room");
    let _guard = registry.attach_broker(broker);

    let mut outbound = Vec::with_capacity(64);
    let mut stack = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let sid = SessionId::new(1).unwrap();
    let pid = PeerId::new(1);
    let join = SyncFrame::new(
        room_id,
        SyncBody::JoinRoom {
            last_seq: 0,
            room_epoch: 0,
            accept_less: false,
            peer_id: pid,
            role: PeerRole::CrdtPeer,
            version_vector: Default::default(),
        },
    )
    .encode_bytes()
    .expect("join");
    registry
        .handle_sync_frame_bytes(sid, &join, 1_000, &mut outbound)
        .expect("join room");

    let mut scratch = SyncPresenceTickScratch::with_capacity(32);
    for round in 1..=2u32 {
        let ts = 2_000 + u64::from(round) * 33;
        let entry = PresenceEntryRef {
            header: PresenceEntryHeader {
                peer_id: pid,
                seq: round,
                cursor_x_bits: (round as f32).to_bits(),
                cursor_y_bits: (round as f32 * 2.0).to_bits(),
                flags: 0,
                meta_len: 0,
            },
            meta: &[],
        };
        let len =
            encode_single_presence_into(room_id, PresenceOp::Update, ts as u32, entry, &mut stack)
                .expect("encode");
        outbound.clear();
        registry
            .handle_presence_bytes(sid, &stack[..len], ts, &mut outbound)
            .expect("ingest");
        let _ = registry
            .tick_presence_into(ts, &mut scratch, |_, _, _| {})
            .expect("warm tick");
    }

    let entry = PresenceEntryRef {
        header: PresenceEntryHeader {
            peer_id: pid,
            seq: 10,
            cursor_x_bits: 50.0f32.to_bits(),
            cursor_y_bits: 60.0f32.to_bits(),
            flags: 0,
            meta_len: 0,
        },
        meta: &[],
    };
    let len = encode_single_presence_into(room_id, PresenceOp::Update, 3_000, entry, &mut stack)
        .expect("encode");
    outbound.clear();
    registry
        .handle_presence_bytes(sid, &stack[..len], 3_000, &mut outbound)
        .expect("ingest");

    let (res, allocs) = count_allocs(|| {
        registry.tick_presence_into(3_000, &mut scratch, |_, _, raw| {
            std::hint::black_box(raw.len());
        })
    });
    let (frames, expired) = res.expect("tick");
    assert_eq!(frames, 1);
    assert!(!expired);
    assert_eq!(
        allocs, 0,
        "RoomRegistry::tick_presence_into must remain 0-alloc even when a RoomBroker is attached"
    );
}

#[test]
fn two_node_memory_broker_presence_hot_path_is_zero_alloc() {
    let room_id = RoomId::of("zero-alloc-2node-presence");
    let broker = Arc::new(MemoryRoomBroker::new());
    let node1 = RoomRegistry::new();
    let node2 = RoomRegistry::new();
    node1.create_default_room(RoomConfig::new(room_id).with_max_peers(32)).expect("create room");
    node2.create_default_room(RoomConfig::new(room_id).with_max_peers(32)).expect("create room");
    let _g1 = node1
        .attach_broker_with_node_id(1, Arc::clone(&broker) as Arc<dyn RoomBroker>)
        .expect("attach node1");
    let _g2 = node2
        .attach_broker_with_node_id(2, Arc::clone(&broker) as Arc<dyn RoomBroker>)
        .expect("attach node2");

    // Join local peers on BOTH nodes so `drain_all_outbound` fast-path is also exercised!
    let sid1 = SessionId::new(1).unwrap();
    let pid1 = PeerId::new(10);
    let sid2 = SessionId::new(2).unwrap();
    let pid2 = PeerId::new(20);
    let mut outbound = Vec::with_capacity(64);
    for (node, sid, pid) in [(&node1, sid1, pid1), (&node2, sid2, pid2)] {
        let join = SyncFrame::new(
            room_id,
            SyncBody::JoinRoom {
                last_seq: 0,
                room_epoch: 0,
                accept_less: false,
                peer_id: pid,
                role: PeerRole::CrdtPeer,
                version_vector: Default::default(),
            },
        )
        .encode_bytes()
        .expect("encode join");
        outbound.clear();
        node.handle_sync_frame_bytes(sid, &join, 1_000, &mut outbound)
            .expect("join");
    }

    // Warm pass: Peer 1 joins presence on Node 1 -> propagates to Node 2 -> drain Node 2's
    // initial BatchSnapshot queued for Peer 2.
    let mut stack = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let warm_entry = PresenceEntryRef {
        header: PresenceEntryHeader::new(pid1, 1, Some((10.0, 20.0)), false, 0),
        meta: &[],
    };
    let warm_len =
        encode_single_presence_into(room_id, PresenceOp::Update, 2_000, warm_entry, &mut stack)
            .expect("encode warm");
    outbound.clear();
    node1
        .handle_presence_bytes(sid1, &stack[..warm_len], 2_000, &mut outbound)
        .expect("warm presence");
    outbound.clear();
    node2.drain_room_outbound(room_id, &mut outbound);

    // Steady-state 30 Hz remote cursor move:
    // node1.handle_presence_bytes -> with_encoded_room_packet -> MemoryRoomBroker ->
    // node2.apply_remote_presence_packet -> MUST perform 0 heap allocations!
    let steady_entry = PresenceEntryRef {
        header: PresenceEntryHeader::new(pid1, 2, Some((42.5, 84.25)), false, 0),
        meta: &[],
    };
    let steady_len =
        encode_single_presence_into(room_id, PresenceOp::Update, 2_033, steady_entry, &mut stack)
            .expect("encode steady");
    outbound.clear();

    let (res, allocs) = count_allocs(|| {
        node1.handle_presence_bytes(sid1, &stack[..steady_len], 2_033, &mut outbound)
    });
    assert_eq!(res.expect("steady presence"), room_id);
    assert_eq!(
        node2
            .with_room_presence(room_id, |p| p.get(pid1).and_then(|(s, _)| s.cursor()))
            .flatten(),
        Some((42.5, 84.25))
    );
    assert_eq!(
        allocs, 0,
        "full 2-node handle_presence_bytes -> MemoryRoomBroker -> apply_remote_presence_packet hot path must perform 0 heap allocations"
    );
}
