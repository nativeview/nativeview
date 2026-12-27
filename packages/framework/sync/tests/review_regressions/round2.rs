use super::*;

#[test]
fn r2_p0_1_offline_coalesced_lww_counter_reconnect_exceeds_gap_cap() {
    let room_id = RoomId::of("r2.p0_1.coalesced_reconnect");
    let p_a = PeerId::new(11);
    let p_b = PeerId::new(12);

    // Tight gap cap = 4; offline client will coalesce writes and create 10+ distinct slots.
    let mut hub = MemorySyncHub::new(RoomConfig::new(room_id).with_max_out_of_order_gaps(4));
    let sa = hub.add_client(SyncClient::with_peer_id(room_id, p_a));
    let sb = hub.add_client(SyncClient::with_peer_id(room_id, p_b));
    hub.pump_until_idle(1_000, 16).unwrap();

    // Partition peer A and perform coalesced LWW/GCounter/PnCounter writes + 10 distinct slots
    // (17 total local ops, with seqs 1,2,4,6 superseded and omitted by `delta_since_for_peer`).
    hub.partition(sa);
    {
        let a = hub.client_mut(sa).unwrap();
        let k0 = StateKey::of("coalesced.lww");
        let gc = StateKey::of("coalesced.gc");
        let pn = StateKey::of("coalesced.pn");
        let _ = a.set_lww(k0, &1u64, 1_100).unwrap(); // seq 1 (superseded)
        let _ = a.set_lww(k0, &2u64, 1_101).unwrap(); // seq 2 (superseded)
        let _ = a.set_lww(k0, &3u64, 1_102).unwrap(); // seq 3 (emitted)
        let _ = a.gcounter_increment(gc, 4).unwrap(); // seq 4 (superseded)
        let _ = a.gcounter_increment(gc, 6).unwrap(); // seq 5 (emitted, total 10)
        let _ = a.pn_increment(pn, 20).unwrap(); // seq 6 (superseded)
        let _ = a.pn_decrement(pn, 5).unwrap(); // seq 7 (emitted, total 15)
        for i in 1..=10u64 {
            let _ = a
                .set_lww(StateKey::scoped(3, i, 0), &(i * 10), 1_110 + i)
                .unwrap(); // seqs 8..=17
        }
    }

    // Heal partition -> JoinAck + SYNC_FLAG_FULL_SNAPSHOT catch-up must converge cleanly.
    hub.heal(sa);
    hub.pump_until_idle(1_200, 24).unwrap();

    assert!(
        hub.client(sa).unwrap().rejections().is_empty(),
        "coalesced offline catch-up must never be rejected by gap budget: {:?}",
        hub.client(sa).unwrap().rejections()
    );
    assert_eq!(hub.room().doc().version_vector().get(p_a), 17);
    assert_eq!(
        hub.room().doc().read_lww_u64(StateKey::of("coalesced.lww")),
        Some(3)
    );
    assert_eq!(
        hub.room()
            .doc()
            .read_g_counter(StateKey::of("coalesced.gc")),
        Some(10)
    );
    assert_eq!(
        hub.room()
            .doc()
            .read_pn_counter(StateKey::of("coalesced.pn")),
        Some(15)
    );
    assert_eq!(
        hub.client(sa).unwrap().doc().canonical_digest(),
        hub.room().doc().canonical_digest()
    );
    assert_eq!(
        hub.client(sb).unwrap().doc().canonical_digest(),
        hub.room().doc().canonical_digest()
    );

    // Late joiner with tight local `SyncDoc` gap cap also converges cleanly via full snapshot.
    let mut late = SyncDoc::with_limits(PeerId::new(99), 64, 4);
    let snap = hub.room().doc().delta_since(&VersionVector::new());
    late.apply_delta(&snap, 1_250).unwrap();
    assert_eq!(late.canonical_digest(), hub.room().doc().canonical_digest());
    assert_eq!(late.version_vector().get(p_a), 17);
}

#[test]
fn r2_p0_1_p1_1_reverse_ordered_rga_batch_atomic_and_batched() {
    let room_id = RoomId::of("r2.p1_1.rga_reverse");
    let p1 = PeerId::new(21);
    let p2 = PeerId::new(22);

    // 1. Reverse-ordered contiguous RGA prepend batch of N=20 (> max_out_of_order_gaps = 4)
    //    must be accepted atomically by Room::handle_delta WITHOUT SYNC_FLAG_FULL_SNAPSHOT.
    let mut room = Room::new(
        RoomConfig::new(room_id).with_max_out_of_order_gaps(4),
        &ManualSyncRandom::new(1),
    )
    .expect("room");
    let s1 = SessionId::new(1).unwrap();
    let s2 = SessionId::new(2).unwrap();
    for (sid, pid) in [(s1, p1), (s2, p2)] {
        room.handle_sync_frame(
            sid,
            SyncFrame::new(
                room_id,
                SyncBody::JoinRoom {
                    last_seq: 0,
                    room_epoch: 0,
                    accept_less: false,
                    peer_id: pid,
                    role: PeerRole::CrdtPeer,
                    version_vector: VersionVector::new(),
                },
            ),
            1_000,
        )
        .unwrap();
        let mut drain = Vec::new();
        room.drain_peer_outbound(sid, &mut drain);
    }

    let list_key = StateKey::of("rga.reverse");
    let reverse_records: Vec<CrdtRecord> = (1..=20u64)
        .rev()
        .map(|seq| CrdtRecord::RgaInsert {
            namespace: 0,
            list_id: list_key.raw(),
            id: OpId::new(p1, seq),
            after_id: None,
            value: CrdtValue::U64(seq),
        })
        .collect();
    room.handle_sync_frame(
        s1,
        SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: room.room_epoch(),
                delta: NvCrdtDelta::new(p1, VersionVector::new(), reverse_records),
            },
        ),
        1_050,
    )
    .unwrap();

    assert_eq!(room.doc().version_vector().get(p1), 20);
    let vis = room.doc().read_rga_visible_ids(list_key).unwrap();
    assert_eq!(vis.len(), 20);
    // RGA head tie-break orders descending OpId first: [20, 19, ..., 1].
    assert_eq!(vis[0], OpId::new(p1, 20));
    assert_eq!(vis[19], OpId::new(p1, 1));

    // Fanout reaches s2 cleanly and converges identically even on a tight-cap SyncDoc.
    let mut s2_out = Vec::new();
    room.drain_peer_outbound(s2, &mut s2_out);
    let mut peer2_doc = SyncDoc::with_limits(p2, 64, 4);
    for pkt in s2_out {
        if pkt.channel == OutboundChannel::ReliableSync {
            let f = SyncFrame::decode(&pkt.payload, 1024 * 1024).unwrap();
            if let SyncBody::SyncDelta { delta, .. } = f.body {
                peer2_doc
                    .apply_delta_with_frontier(&delta, 1_060, false)
                    .unwrap();
            }
        }
    }
    assert_eq!(peer2_doc.canonical_digest(), room.doc().canonical_digest());
    assert_eq!(peer2_doc.version_vector().get(p1), 20);

    // 2. `SyncDoc::apply_delta_with_frontier` atomicity on mid-delta SlotKindMismatch & SlotLimitExceeded.
    let mut atomic_doc = SyncDoc::with_limits(p2, 2, 4);
    let k_lww = StateKey::of("atomic.lww");
    let k_rga = StateKey::of("atomic.rga");
    let conflict_delta = NvCrdtDelta::new(
        p1,
        VersionVector::new(),
        vec![
            CrdtRecord::LwwSet {
                namespace: 0,
                entity_id: k_lww.raw(),
                field_id: 0,
                op_id: OpId::new(p1, 1),
                timestamp: HlcTimestamp::new(1_000, 0, p1.as_u64()),
                value: CrdtValue::U64(1),
            },
            CrdtRecord::RgaInsert {
                namespace: 0,
                list_id: k_rga.raw(),
                id: OpId::new(p1, 2),
                after_id: None,
                value: CrdtValue::U64(2),
            },
            CrdtRecord::RgaInsert {
                namespace: 0,
                list_id: k_lww.raw(), // intra-delta kind conflict with record 0!
                id: OpId::new(p1, 3),
                after_id: None,
                value: CrdtValue::U64(3),
            },
        ],
    );
    assert!(matches!(
        atomic_doc.apply_delta_with_frontier(&conflict_delta, 1_010, false),
        Err(SyncError::SlotKindMismatch { .. })
    ));
    assert_eq!(
        atomic_doc.slot_count(),
        0,
        "mid-delta SlotKindMismatch must be atomic"
    );
    assert_eq!(atomic_doc.version_vector().get(p1), 0);

    let cap_delta = NvCrdtDelta::new(
        p1,
        VersionVector::new(),
        vec![
            CrdtRecord::LwwSet {
                namespace: 0,
                entity_id: StateKey::of("cap.1").raw(),
                field_id: 0,
                op_id: OpId::new(p1, 1),
                timestamp: HlcTimestamp::new(1_000, 0, p1.as_u64()),
                value: CrdtValue::U64(1),
            },
            CrdtRecord::RgaInsert {
                namespace: 0,
                list_id: StateKey::of("cap.2").raw(),
                id: OpId::new(p1, 2),
                after_id: None,
                value: CrdtValue::U64(2),
            },
            CrdtRecord::RgaInsert {
                namespace: 0,
                list_id: StateKey::of("cap.3").raw(),
                id: OpId::new(p1, 3),
                after_id: None,
                value: CrdtValue::U64(3),
            },
        ],
    );
    assert!(matches!(
        atomic_doc.apply_delta_with_frontier(&cap_delta, 1_020, false),
        Err(SyncError::SlotLimitExceeded { max_slots: 2 })
    ));
    assert_eq!(
        atomic_doc.slot_count(),
        0,
        "mid-delta SlotLimitExceeded must be atomic"
    );
    assert_eq!(atomic_doc.version_vector().get(p1), 0);

    // 3. P2-3: Failed SyncDelta on SyncClient must NOT pollute `optimistic_backups`.
    let mut client = SyncClient::with_peer_id(room_id, p2);
    let my_key = StateKey::of("client.optimistic");
    let local_op = client.set_lww(my_key, &42u64, 1_000).unwrap();
    // The write is on its way: only then can the room refuse it.
    client.connect();
    let joined = SyncBody::JoinAck {
        role: nativeview_sync::PeerRole::CrdtPeer,
        authority_mode: AuthorityMode::CrdtPeer,
        presence_hz: 30,
        max_presence_bytes: 256,
        room_epoch: 0,
        seen: 0,
        acked: 0,
        behind: Vec::new(),
        takes_over: false,
    };
    client
        .handle_sync_frame(SyncFrame::new(room_id, joined), 1_001)
        .unwrap();
    let bad_delta_frame = SyncFrame::new(
        room_id,
        SyncBody::SyncDelta {
            room_epoch: 0,
            delta: NvCrdtDelta::new(
                p1,
                VersionVector::new(),
                vec![
                    // Valid remote LWW on `my_key` followed by an invalid kind mismatch on `my_key`.
                    CrdtRecord::LwwSet {
                        namespace: 0,
                        entity_id: my_key.raw(),
                        field_id: 0,
                        op_id: OpId::new(p1, 1),
                        timestamp: HlcTimestamp::new(2_000, 0, p1.as_u64()),
                        value: CrdtValue::U64(999),
                    },
                    CrdtRecord::RgaInsert {
                        namespace: 0,
                        list_id: my_key.raw(),
                        id: OpId::new(p1, 2),
                        after_id: None,
                        value: CrdtValue::U64(1),
                    },
                ],
            ),
        },
    );
    assert!(matches!(
        client.handle_sync_frame(bad_delta_frame, 2_010),
        Err(SyncError::SlotKindMismatch { .. })
    ));
    // Rolling back `local_op` must restore to empty (`None`), NOT the failed remote `999`!
    client
        .handle_sync_frame(
            SyncFrame::new(
                room_id,
                SyncBody::SyncReject {
                    rejected: nativeview_sync::text::IdSpan::new(local_op, 1),
                    reason: SyncRejectReason::Unauthorized,
                    detail: "denied".into(),
                },
            ),
            2_020,
        )
        .unwrap();
    assert_eq!(
        client.doc().read_lww_u64(my_key),
        None,
        "failed SyncDelta must never pollute optimistic_backups"
    );
}

#[test]
fn r2_p0_2_server_validated_reject_rga_orset_wrong_slot_and_full_room() {
    struct RejectRgaAndOrSet {
        blocked: PeerId,
    }
    impl RoomPolicy for RejectRgaAndOrSet {
        fn validate_record(
            &self,
            principal: &PeerPrincipal,
            _doc: &nativeview_sync::SyncDoc,
            record: &CrdtRecord,
            _people: &nativeview_sync::People,
        ) -> Result<(), (SyncRejectReason, &'static str)> {
            if principal.peer_id != self.blocked {
                return Ok(());
            }
            match record {
                CrdtRecord::RgaInsert { .. }
                | CrdtRecord::OrSetAddU64 { .. }
                | CrdtRecord::OrSetAddString { .. } => {
                    Err((SyncRejectReason::Unauthorized, "rga/orset forbidden"))
                }
                _ => Ok(()),
            }
        }
    }

    let room_id = RoomId::of("r2.p0_2.comp_guard");
    let admin = PeerId::new(31);
    let user = PeerId::new(32);
    let cfg = RoomConfig::new(room_id)
        .with_authority_mode(AuthorityMode::ServerValidated)
        .with_max_slots(2);
    let server_peer = cfg.server_peer_id;
    let mut room = Room::with_policy(
        cfg,
        RejectRgaAndOrSet { blocked: user },
        &ManualSyncRandom::new(1),
    )
    .expect("room");

    let s_admin = SessionId::new(1).unwrap();
    let s_user = SessionId::new(2).unwrap();
    for (sid, pid) in [(s_admin, admin), (s_user, user)] {
        room.handle_sync_frame(
            sid,
            SyncFrame::new(
                room_id,
                SyncBody::JoinRoom {
                    last_seq: 0,
                    room_epoch: 0,
                    accept_less: false,
                    peer_id: pid,
                    role: PeerRole::CrdtPeer,
                    version_vector: VersionVector::new(),
                },
            ),
            1_000,
        )
        .unwrap();
        let mut drain = Vec::new();
        room.drain_peer_outbound(sid, &mut drain);
    }

    // Admin fills the room's 2 allowed slots with Lww registers (`k1`, `k2`).
    let k1 = StateKey::of("slot.one");
    let k2 = StateKey::of("slot.two");
    let mut admin_doc = SyncDoc::new(admin);
    let r1 = admin_doc.set_lww(k1, &10u64, 1_010).unwrap();
    let r2 = admin_doc.set_lww(k2, &20u64, 1_011).unwrap();
    room.handle_sync_frame(
        s_admin,
        SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: room.room_epoch(),
                delta: NvCrdtDelta::new(admin, admin_doc.version_vector().clone(), vec![r1, r2]),
            },
        ),
        1_020,
    )
    .unwrap();
    assert_eq!(room.doc().slot_count(), 2);
    let mut drain = Vec::new();
    room.drain_peer_outbound(s_admin, &mut drain);
    room.drain_peer_outbound(s_user, &mut drain);

    // User sends one mixed batch with valid LWW updates around policy-rejected RgaInsert
    // (targeting existing LWW slot `k1` AND brand-new slot on full room) and OrSetAdd* (full room).
    let mixed = vec![
        CrdtRecord::LwwSet {
            namespace: 0,
            entity_id: k1.raw(),
            field_id: 0,
            op_id: OpId::new(user, 1),
            timestamp: HlcTimestamp::new(1_100, 0, user.as_u64()),
            value: CrdtValue::U64(111),
        },
        CrdtRecord::RgaInsert {
            namespace: 0,
            list_id: k1.raw(), // existing LWW slot!
            id: OpId::new(user, 2),
            after_id: None,
            value: CrdtValue::U64(1),
        },
        CrdtRecord::RgaInsert {
            namespace: 0,
            list_id: StateKey::of("new.list").raw(), // new key on full max_slots=2 room!
            id: OpId::new(user, 3),
            after_id: None,
            value: CrdtValue::U64(2),
        },
        CrdtRecord::OrSetAddU64 {
            namespace: 9, // new OrSet slot on full max_slots=2 room!
            key: 77,
            op_id: OpId::new(user, 4),
        },
        CrdtRecord::OrSetAddString {
            namespace: 10, // another new OrSet slot on full max_slots=2 room!
            key: "tag".into(),
            op_id: OpId::new(user, 5),
        },
        CrdtRecord::LwwSet {
            namespace: 0,
            entity_id: k2.raw(),
            field_id: 0,
            op_id: OpId::new(user, 6),
            timestamp: HlcTimestamp::new(1_105, 0, user.as_u64()),
            value: CrdtValue::U64(222),
        },
    ];
    room.handle_sync_frame(
        s_user,
        SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: room.room_epoch(),
                delta: NvCrdtDelta::new(user, VersionVector::new(), mixed),
            },
        ),
        1_110,
    )
    .unwrap();

    // Accepted ops applied & fanned out; zero new slots allocated; zero server_peer op gaps!
    assert_eq!(room.doc().slot_count(), 2);
    assert_eq!(room.doc().read_lww_u64(k1), Some(111));
    assert_eq!(room.doc().read_lww_u64(k2), Some(222));
    assert_eq!(room.doc().version_vector().get(user), 6);
    assert_eq!(
        room.doc().version_vector().get(server_peer),
        0,
        "skipped compensating ops must not burn server next_op_id()"
    );

    let mut admin_out = Vec::new();
    room.drain_peer_outbound(s_admin, &mut admin_out);
    assert!(
        admin_out.iter().any(|p| {
            matches!(
                SyncFrame::decode(&p.payload, 1024 * 1024).unwrap().body,
                SyncBody::SyncDelta { delta, .. }
                    if matches!(
                        delta.records.as_slice(),
                        [
                            CrdtRecord::LwwSet { .. },
                            CrdtRecord::LwwSet { .. },
                            CrdtRecord::Skipped { ids },
                        ] if ids.id == OpId::new(user, 2) && ids.len == 4
                    )
            )
        }),
        "accepted sibling records must fan out cleanly to admin"
    );

    let mut user_out = Vec::new();
    room.drain_peer_outbound(s_user, &mut user_out);
    let rejected_ops: u32 = user_out
        .iter()
        .filter_map(|p| match SyncFrame::decode(&p.payload, 1024 * 1024).unwrap().body {
            SyncBody::SyncReject { rejected, .. } => Some(rejected.len),
            _ => None,
        })
        .sum();
    assert_eq!(rejected_ops, 4);
}

#[test]
fn r2_p1_2_quick_peer_reload_rejoin_same_peer_id_propagates_immediately() {
    let room_id = RoomId::of("r2.p1_2.quick_rejoin");
    let p1 = PeerId::new(41);
    let p2 = PeerId::new(42);

    let mut hub = MemorySyncHub::new(RoomConfig::new(room_id));
    let s1 = hub.add_client(SyncClient::with_peer_id(room_id, p1));
    let s2 = hub.add_client(SyncClient::with_peer_id(room_id, p2));
    hub.pump_until_idle(1_000, 16).unwrap();

    // Advance Peer 1 presence seq to 5 so `recently_left` will record a high `last_seq`.
    for step in 1..=5u64 {
        hub.client_mut(s1)
            .unwrap()
            .set_cursor(step as f32 * 10.0, step as f32 * 20.0);
        hub.tick_presence(1_000 + step * 50).unwrap();
    }
    let (meta_before, _) = hub.client(s2).unwrap().presence().get(p1).unwrap();
    assert_eq!(meta_before.seq, 5);
    assert_eq!(meta_before.cursor(), Some((50.0, 100.0)));

    // Capture a stale in-flight UDP frame at seq=4 before Peer 1 leaves.
    let mut stale_udp = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let stale_len = encode_single_presence_into(
        room_id,
        PresenceOp::Update,
        1_250,
        PresenceEntryRef::new(p1, 4, Some((40.0, 80.0)), false, b"stale").unwrap(),
        &mut stale_udp,
    )
    .unwrap();

    // Peer 1 leaves explicitly via `PeerLeft` (sets `recently_left` on BOTH Room and Peer 2).
    hub.client_mut(s1).unwrap().throttler_mut().mark_leaving();
    hub.tick_presence(1_300).unwrap();
    let _ = hub.disconnect_client(s1, 1_310);
    hub.pump_until_idle(1_320, 8).unwrap();
    assert_eq!(hub.room().presence().active_count(), 0);
    assert_eq!(hub.client(s2).unwrap().presence().active_count(), 0);

    // Stale in-flight UDP datagram arriving right after PeerLeft must STILL be blocked!
    hub.client_mut(s2)
        .unwrap()
        .handle_presence_bytes(&stale_udp[..stale_len], 1_330)
        .unwrap();
    assert_eq!(
        hub.client(s2).unwrap().presence().active_count(),
        0,
        "stale post-PeerLeft UDP datagram must remain blocked before rejoin"
    );

    // Quick reload (+100 ms, well inside 15s TTL): brand-new SyncClient under SAME PeerId(41)
    // starts its PresenceThrottler back at `seq = 1`.
    let s1_reloaded = hub.add_client(SyncClient::with_peer_id(room_id, p1));
    hub.pump_until_idle(1_400, 16).unwrap();

    hub.client_mut(s1_reloaded)
        .unwrap()
        .set_presence_meta(b"reloaded")
        .unwrap();
    hub.client_mut(s1_reloaded).unwrap().set_cursor(42.0, 84.0);
    hub.tick_presence(1_450).unwrap();

    // Both Room and remote Peer 2 MUST observe seq=1 immediately (zero 15s stall)!
    let (room_slot, room_meta) = hub
        .room()
        .presence()
        .get(p1)
        .expect("Room must accept reloaded peer seq=1 immediately");
    assert_eq!(room_slot.seq, 1);
    assert_eq!(room_slot.cursor(), Some((42.0, 84.0)));
    assert_eq!(room_meta, b"reloaded");

    let (p2_slot, p2_meta) = hub
        .client(s2)
        .unwrap()
        .presence()
        .get(p1)
        .expect("Peer 2 must observe reloaded peer seq=1 immediately via reliable snapshot");
    assert_eq!(p2_slot.seq, 1);
    assert_eq!(p2_slot.cursor(), Some((42.0, 84.0)));
    assert_eq!(p2_meta, b"reloaded");

    // Subsequent normal UDP updates (`seq = 2`) must also propagate immediately!
    hub.client_mut(s1_reloaded).unwrap().set_cursor(99.0, 101.0);
    hub.tick_presence(1_500).unwrap();
    let (p2_slot2, _) = hub.client(s2).unwrap().presence().get(p1).unwrap();
    assert_eq!(p2_slot2.seq, 2);
    assert_eq!(p2_slot2.cursor(), Some((99.0, 101.0)));
}
