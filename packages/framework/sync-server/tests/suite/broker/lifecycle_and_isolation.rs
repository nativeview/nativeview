use super::*;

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
    node1.create_default_room(RoomConfig::new(room_id).with_server_peer_id(s1)).expect("create room");
    node2.create_default_room(RoomConfig::new(room_id).with_server_peer_id(s2)).expect("create room");
    let _g1 = node1.attach_broker(Arc::clone(&broker) as Arc<dyn RoomBroker>);
    let _g2 = node2.attach_broker(Arc::clone(&broker) as Arc<dyn RoomBroker>);

    let sub1 = node1
        .open_ui_subscription(
            room_id,
            &nativeview_sync::Person::anonymous(),
            PresenceSubscription::None,
            1_000,
        )
        .expect("sub1");
    let sub2 = node2
        .open_ui_subscription(
            room_id,
            &nativeview_sync::Person::anonymous(),
            PresenceSubscription::None,
            1_000,
        )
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
    let _ = sub1
        .room_handle
        .pn_increment(CLICKS_KEY.state_key(), 4)
        .unwrap();
    let _ = sub1
        .room_handle
        .rga_push(ITEMS_KEY, &"ui-1".to_owned())
        .unwrap();
    let mut recs1 = Vec::new();
    sub1.room_handle.take_host_records(&mut recs1);
    sub1.commit_host_records(recs1, 1_010, &mut out)
        .expect("commit1");

    let _ = sub2
        .room_handle
        .pn_increment(CLICKS_KEY.state_key(), 6)
        .unwrap();
    let _ = sub2
        .room_handle
        .rga_push(ITEMS_KEY, &"ui-2".to_owned())
        .unwrap();
    let mut recs2 = Vec::new();
    sub2.room_handle.take_host_records(&mut recs2);
    sub2.commit_host_records(recs2, 1_020, &mut out)
        .expect("commit2");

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
            .with_room_doc(room_id, |d| d
                .read_rga(ITEMS_KEY.state_key())
                .map(|l| l.visible_len()))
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
    registry.create_default_room(RoomConfig::new(room_id)).expect("create room");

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
    ).expect("create room");
    let _g_sender = sender_node
        .attach_broker_with_node_id(99, Arc::clone(&broker_old) as Arc<dyn RoomBroker>)
        .expect("attach sender");
    let mut out = Vec::new();
    sender_node
        .mutate_room_doc(
            room_id,
            |doc| {
                Ok(vec![doc.set_lww(
                    TITLE_KEY.state_key(),
                    &"Stale Broker".to_owned(),
                    1_000,
                )?])
            },
            &mut out,
        )
        .expect("mutate on old broker");
    assert_eq!(
        registry
            .with_room_doc(room_id, |d| d
                .read_lww_str(TITLE_KEY.state_key())
                .map(str::to_owned))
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
    ).expect("create room");
    let _g_peer = peer_new
        .attach_broker_with_node_id(21, Arc::clone(&broker_new) as Arc<dyn RoomBroker>)
        .expect("attach peer_new");
    registry
        .mutate_room_doc(
            room_id,
            |doc| {
                Ok(vec![doc.set_lww(
                    TITLE_KEY.state_key(),
                    &"Live New Broker".to_owned(),
                    2_000,
                )?])
            },
            &mut out,
        )
        .expect("mutate on new broker");
    assert_eq!(
        peer_new
            .with_room_doc(room_id, |d| d
                .read_lww_str(TITLE_KEY.state_key())
                .map(str::to_owned))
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
        _doc: &nativeview_sync::SyncDoc,
        record: &CrdtRecord,
        _people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        let op = record.op_ids().id;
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
    node1.create_room(cfg, RejectOddSeqPolicy).expect("create room");
    node2.create_room(cfg, RejectOddSeqPolicy).expect("create room");

    let _g1 = node1.attach_broker(Arc::clone(&broker) as Arc<dyn RoomBroker>);
    let _g2 = node2.attach_broker(Arc::clone(&broker) as Arc<dyn RoomBroker>);

    let sid = SessionId::new(1).unwrap();
    let peer = PeerId::new(500);
    join_local_peer(&node1, room_id, sid, peer, 1_000);

    let mut client = nativeview_sync::SyncClient::with_peer_id(room_id, peer);
    let mut out = Vec::new();
    // Emit 20 sequential ops (10 odd rejected on Node 1, 10 even accepted -> 10 gaps > cap 2).
    for i in 1..=20u64 {
        let _ = client
            .set_lww(TITLE_KEY.state_key(), &format!("v{i}"), 1_000 + i)
            .expect("client set");
        let rec = client.doc().delta_since(&Default::default());
        // Send just the newest op as an incremental SyncDelta.
        let last_rec = rec.records.into_iter().last().unwrap();
        let mut vv = nativeview_crdt::VersionVector::new();
        vv.observe(last_rec.op_ids().last());
        let delta = nativeview_crdt::NvCrdtDelta::new(peer, vv, vec![last_rec]);
        let bytes = SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: node1.with_room_doc(room_id, |doc| doc.room_epoch()).unwrap(),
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
            .with_room_doc(room_id, |d| d
                .read_lww_str(TITLE_KEY.state_key())
                .map(str::to_owned))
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
    node1.create_default_room(RoomConfig::new(room_id).with_presence_ttl_ms(100)).expect("create room");
    node2.create_default_room(RoomConfig::new(room_id).with_presence_ttl_ms(100)).expect("create room");
    let _g1 = node1
        .attach_broker_with_node_id(1, Arc::clone(&broker) as Arc<dyn RoomBroker>)
        .unwrap();
    let _g2 = node2
        .attach_broker_with_node_id(2, Arc::clone(&broker) as Arc<dyn RoomBroker>)
        .unwrap();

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
    node2
        .handle_presence_bytes(sid2, &p_b, 1_010, &mut out)
        .unwrap();
    let mut stack = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let stale_entry = PresenceEntryRef::new(peer_b, 0, None, true, &[]).unwrap();
    let stale_len = encode_single_presence_into(
        room_id,
        PresenceOp::PeerLeft,
        1_020,
        stale_entry,
        &mut stack,
    )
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
        node2
            .with_room_presence(room_id, |p| p.get(peer_b).is_some())
            .unwrap(),
        "stale remote PeerLeft must not evict an actively connected local session"
    );

    // 2. Delayed BatchSnapshot with older seq=1 MUST NOT regress newer remote peer at seq=5.
    let p_a5 = encode_presence_update(room_id, peer_a, 5, Some((50.0, 60.0)), false, b"v5", 1_030);
    node1
        .handle_presence_bytes(sid1, &p_a5, 1_030, &mut out)
        .unwrap();
    assert_eq!(
        node2
            .with_room_presence(room_id, |p| p.get(peer_a).map(|(s, m)| (
                s.seq,
                s.cursor(),
                m.to_vec()
            )))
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
            .with_room_presence(room_id, |p| p.get(peer_a).map(|(s, m)| (
                s.seq,
                s.cursor(),
                m.to_vec()
            )))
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
    node1
        .handle_presence_bytes(sid1, &p_a6, 1_300, &mut out)
        .unwrap();
    leave_packets.store(0, Ordering::Relaxed);
    let p_a_leave = encode_presence_update(room_id, peer_a, 7, None, true, b"", 1_310);
    node1
        .handle_presence_bytes(sid1, &p_a_leave, 1_310, &mut out)
        .unwrap();
    assert_eq!(
        leave_packets.load(Ordering::Relaxed),
        1,
        "Update with PRESENCE_FLAG_LEAVING must publish RoomBrokerKind::PresenceLeave"
    );

    // 5. Same-room re-join under a different peer_id emits PresenceLeave for old_peer.
    let p_a8 = encode_presence_update(room_id, peer_a, 8, Some((8.0, 9.0)), false, b"a", 1_320);
    node1
        .handle_presence_bytes(sid1, &p_a8, 1_320, &mut out)
        .unwrap();
    assert!(
        node2
            .with_room_presence(room_id, |p| p.get(peer_a).is_some())
            .unwrap()
    );
    leave_packets.store(0, Ordering::Relaxed);
    let peer_a_new = PeerId::new(11);
    join_local_peer(&node1, room_id, sid1, peer_a_new, 1_330);
    assert_eq!(
        leave_packets.load(Ordering::Relaxed),
        1,
        "same-room rejoin under a new peer_id must publish PresenceLeave for old_peer"
    );
    assert!(
        node2
            .with_room_presence(room_id, |p| p.get(peer_a).is_none())
            .unwrap()
    );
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
    node1.create_default_room(RoomConfig::new(room_a)).expect("create room");
    node1.create_default_room(RoomConfig::new(room_b)).expect("create room");
    node2.create_default_room(RoomConfig::new(room_a)).expect("create room");
    node2.create_default_room(RoomConfig::new(room_b)).expect("create room");
    let _g1 = node1
        .attach_broker_with_node_id(1, Arc::clone(&broker) as Arc<dyn RoomBroker>)
        .unwrap();
    let _g2 = node2
        .attach_broker_with_node_id(2, Arc::clone(&broker) as Arc<dyn RoomBroker>)
        .unwrap();

    let mut out = Vec::new();
    node1
        .mutate_room_doc(
            room_a,
            |doc| {
                Ok(vec![doc.set_lww(
                    TITLE_KEY.state_key(),
                    &"Only A".to_owned(),
                    1_000,
                )?])
            },
            &mut out,
        )
        .unwrap();

    assert_eq!(
        node2
            .with_room_doc(room_a, |d| d
                .read_lww_str(TITLE_KEY.state_key())
                .map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("Only A")
    );
    assert_eq!(
        node2
            .with_room_doc(room_b, |d| d
                .read_lww_str(TITLE_KEY.state_key())
                .map(str::to_owned))
            .flatten(),
        None,
        "Room A mutations must never leak into Room B"
    );

    // Unknown room_id, corrupted SyncFrame/PresenceFrame, and mismatched inner frame.room_id.
    for (kind, rid, payload) in [
        (
            RoomBrokerKind::CrdtDelta,
            room_unknown,
            b"garbage".as_slice(),
        ),
        (
            RoomBrokerKind::CrdtDelta,
            room_a,
            b"not-a-sync-frame".as_slice(),
        ),
        (
            RoomBrokerKind::PresenceUpdate,
            room_a,
            b"not-a-presence-frame".as_slice(),
        ),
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
            delta: nativeview_crdt::NvCrdtDelta::new(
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
            .with_room_doc(room_a, |d| d
                .read_lww_str(TITLE_KEY.state_key())
                .map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("Only A")
    );
    assert_eq!(
        node2
            .with_room_doc(room_b, |d| d
                .read_lww_str(TITLE_KEY.state_key())
                .map(str::to_owned))
            .flatten(),
        None
    );
}
