use super::*;

#[test]
fn p0_1_policy_rejection_frontier_rollback_empty_slot_and_non_compensable_convergence() {
    struct SelectiveRejectPolicy {
        empty_locked: StateKey,
        gcounter_key: StateKey,
        pncounter_key: StateKey,
        rga_key: StateKey,
        blocked_peer: PeerId,
    }

    impl RoomPolicy for SelectiveRejectPolicy {
        fn validate_record(
            &self,
            principal: &PeerPrincipal,
            _doc: &nativeview_sync::SyncDoc,
            record: &CrdtRecord,
            _people: &nativeview_sync::People,
        ) -> Result<(), (SyncRejectReason, &'static str)> {
            if principal.peer_id != self.blocked_peer {
                return Ok(());
            }
            match record {
                CrdtRecord::LwwSet { entity_id, .. } if *entity_id == self.empty_locked.raw() => {
                    Err((SyncRejectReason::Unauthorized, "locked empty slot"))
                }
                CrdtRecord::RgaInsert {
                    value: CrdtValue::Utf8(s),
                    ..
                } if s == "FORBIDDEN" => {
                    Err((SyncRejectReason::ConflictRejected, "forbidden rga insert"))
                }
                CrdtRecord::RgaDelete { list_id, .. } if *list_id == self.rga_key.raw() => {
                    Err((SyncRejectReason::Unauthorized, "cannot delete rga item"))
                }
                CrdtRecord::GCounterSet { entity_id, .. }
                    if *entity_id == self.gcounter_key.raw() =>
                {
                    Err((SyncRejectReason::Unauthorized, "gcounter locked"))
                }
                CrdtRecord::PnCounterSet { entity_id, .. }
                    if *entity_id == self.pncounter_key.raw() =>
                {
                    Err((SyncRejectReason::Unauthorized, "pncounter locked"))
                }
                CrdtRecord::OrSetRemove { .. } => {
                    Err((SyncRejectReason::Unauthorized, "cannot remove orset tag"))
                }
                _ => Ok(()),
            }
        }
    }

    let room_id = RoomId::of("p0_1.rejection");
    let empty_locked = StateKey::of("empty.locked");
    let ok_key = StateKey::of("allowed.title");
    let gcounter_key = StateKey::of("gcounter.views");
    let pncounter_key = StateKey::of("pncounter.votes");
    let rga_key = StateKey::of("rga.items");
    const NS: u16 = 5;

    let admin = PeerId::new(1);
    let user = PeerId::new(2);

    let mut hub = MemorySyncHub::with_policy(
        RoomConfig::new(room_id).with_authority_mode(AuthorityMode::ServerValidated),
        SelectiveRejectPolicy {
            empty_locked,
            gcounter_key,
            pncounter_key,
            rga_key,
            blocked_peer: user,
        },
        777,
    );
    let s_admin = hub.add_client(SyncClient::with_peer_id(room_id, admin));
    let s_user = hub.add_client(SyncClient::with_peer_id(room_id, user));
    hub.pump_until_idle(1_000, 16).unwrap();

    // Seed confirmed baseline across GCounter, PnCounter, OrSet, and RgaList from admin.
    let seeded_rga_id = {
        let a = hub.client_mut(s_admin).unwrap();
        let _ = a.gcounter_increment(gcounter_key, 5).unwrap();
        let _ = a.pn_increment(pncounter_key, 10).unwrap();
        let _ = a.orset_add_string(NS, "keep-me".into()).unwrap();
        a.rga_push(rga_key, &"seed-item".to_owned()).unwrap()
    };
    hub.pump_until_idle(1_100, 16).unwrap();

    // (a)-(d) User executes:
    //  1. Rejected LwwSet on EMPTY slot (must NOT fabricate CrdtValue::Unit on room!)
    //  2. Rejected RgaInsert ("FORBIDDEN")
    //  3. Valid LwwSet on allowed key AFTER the rejected ops (tests frontier doesn't freeze!)
    //  4. Rejected non-compensable ops: GCounterSet, PnCounterSet, OrSetRemove, RgaDelete
    //  5. Valid RgaInsert ("allowed-item") on the SAME RGA slot as the rejected ops!
    {
        let u = hub.client_mut(s_user).unwrap();
        let _ = u.set_lww(empty_locked, &"spoof".to_owned(), 1_200).unwrap();
        let _ = u.rga_push(rga_key, &"FORBIDDEN".to_owned()).unwrap();
        let _ = u
            .set_lww(ok_key, &"valid-after-reject".to_owned(), 1_210)
            .unwrap();
        let _ = u.gcounter_increment(gcounter_key, 99).unwrap();
        let _ = u.pn_decrement(pncounter_key, 4).unwrap();
        u.orset_remove_string(NS, "keep-me").unwrap();
        let _ = u.rga_delete(rga_key, seeded_rga_id).unwrap();
        let _ = u
            .rga_insert_after(rga_key, Some(seeded_rga_id), &"allowed-item".to_owned())
            .unwrap();
    }
    hub.pump_until_idle(1_300, 32).unwrap();

    // (c) Room empty slot MUST remain None (zero fabricated CrdtValue::Unit!), and client rolled back to None!
    assert_eq!(hub.room().doc().read_lww_scalar(empty_locked), None);
    assert_eq!(
        hub.client(s_user)
            .unwrap()
            .doc()
            .read_lww_scalar(empty_locked),
        None
    );

    // (a) Causal VersionVector on server MUST advance past ALL ops (rejected + valid = 8 ops)!
    let user_vv_on_room = hub.room().doc().version_vector().get(user);
    let user_vv_local = hub.client(s_user).unwrap().doc().version_vector().get(user);
    assert_eq!(
        user_vv_on_room, user_vv_local,
        "server frontier must advance past rejected ops without freezing"
    );
    assert_eq!(user_vv_on_room, 8);
    assert_eq!(
        hub.room().doc().read_lww_str(ok_key),
        Some("valid-after-reject")
    );

    // (d) All 4 non-compensable ops rolled back cleanly on user and match room & admin!
    let u = hub.client(s_user).unwrap();
    assert_eq!(u.rejections().len(), 6);
    assert_eq!(u.doc().read_g_counter(gcounter_key), Some(5));
    assert_eq!(u.doc().read_pn_counter(pncounter_key), Some(10));
    assert!(
        u.doc()
            .read_orset_string(NS)
            .unwrap()
            .contains(&"keep-me".to_owned())
    );
    assert_eq!(u.doc().read_rga_visible_ids(rga_key).unwrap().len(), 2);
    assert_eq!(
        u.doc().canonical_digest(),
        hub.room().doc().canonical_digest()
    );
    assert_eq!(
        hub.client(s_admin).unwrap().doc().canonical_digest(),
        hub.room().doc().canonical_digest()
    );

    // (b) Subsequent SyncDigest & reconnect must NOT re-send rejected RgaInsert or trigger infinite loops!
    let rejects_before = hub.client(s_user).unwrap().rejections().len();
    hub.trigger_anti_entropy();
    let digest_frames = hub.pump_until_idle(1_400, 16).unwrap();
    assert!(
        // Two digests, two acknowledgements, and the room's refusals once more (the author ignores
        // those it handled); nothing is sent back.
        digest_frames <= 7,
        "anti-entropy after rejection must quiesce immediately (delivered {digest_frames} frames)"
    );
    assert_eq!(
        hub.client(s_user).unwrap().rejections().len(),
        rejects_before,
        "rejected ops must never loop on SyncDigest"
    );

    hub.client_mut(s_user).unwrap().on_reconnect();
    let reconnect_frames = hub.pump_until_idle(1_500, 16).unwrap();
    assert!(reconnect_frames <= 6);
    assert_eq!(
        hub.client(s_user).unwrap().rejections().len(),
        rejects_before,
        "rejected RgaInsert must never re-send on reconnect"
    );
    assert_eq!(
        hub.client(s_user).unwrap().doc().canonical_digest(),
        hub.room().doc().canonical_digest()
    );
}

#[test]
fn p0_2_dos_caps_out_of_order_gaps_and_max_slots_fail_closed() {
    let room_id = RoomId::of("p0_2.dos");
    let mut room = Room::new(
        RoomConfig::new(room_id)
            .with_max_slots(3)
            .with_max_out_of_order_gaps(4),
        &ManualSyncRandom::new(1),
    )
    .expect("room");
    let s1 = SessionId::new(1).unwrap();
    let p1 = PeerId::new(10);

    room.handle_sync_frame(
        s1,
        SyncFrame::new(
            room_id,
            SyncBody::JoinRoom {
                last_seq: 0,
                room_epoch: 0,
                accept_less: false,
                peer_id: p1,
                role: PeerRole::CrdtPeer,
                version_vector: VersionVector::new(),
            },
        ),
        1_000,
    )
    .unwrap();
    let mut out = Vec::new();
    room.drain_peer_outbound(s1, &mut out);
    out.clear();

    // 1. Out-of-order gap flood (> 4 buffered gaps) must fail closed atomically without mutation.
    let gap_records: Vec<CrdtRecord> = (10..=20u64)
        .step_by(2)
        .map(|seq| CrdtRecord::LwwSet {
            namespace: 0,
            entity_id: StateKey::of("k0").raw(),
            field_id: 0,
            op_id: OpId::new(p1, seq),
            timestamp: HlcTimestamp::new(1_000 + seq, 0, p1.as_u64()),
            value: CrdtValue::U64(seq),
        })
        .collect();
    let err = room.handle_sync_frame(
        s1,
        SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: room.room_epoch(),
                delta: NvCrdtDelta::new(p1, VersionVector::new(), gap_records),
            },
        ),
        1_050,
    );
    assert!(matches!(
        err,
        Err(SyncError::OutOfOrderGapLimitExceeded { max_gaps: 4, .. })
    ));
    assert_eq!(
        room.doc().slot_count(),
        0,
        "atomic reject must not allocate slots"
    );

    // 2. Slot cap (`max_slots = 3`): first 3 slots succeed; 4th is rejected cleanly via SyncReject.
    let mut cdoc = SyncDoc::new(p1);
    let mut recs = Vec::new();
    for i in 1..=4u64 {
        recs.push(
            cdoc.set_lww(StateKey::scoped(1, i, 0), &i, 1_100 + i)
                .unwrap(),
        );
    }
    room.handle_sync_frame(
        s1,
        SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: room.room_epoch(),
                delta: NvCrdtDelta::new(p1, cdoc.version_vector().clone(), recs),
            },
        ),
        1_110,
    )
    .unwrap();
    assert_eq!(room.doc().slot_count(), 3);
    out.clear();
    room.drain_peer_outbound(s1, &mut out);
    let decoded: Vec<SyncFrame> = out
        .iter()
        .filter(|p| p.channel == OutboundChannel::ReliableSync)
        .map(|p| SyncFrame::decode(&p.payload, 1024 * 1024).unwrap())
        .collect();
    assert!(decoded.iter().any(|f| matches!(
        f.body,
        SyncBody::SyncReject {
            reason: SyncRejectReason::RateLimited,
            ..
        }
    )));

    // Direct `SyncDoc::with_limits` also enforces `SlotLimitExceeded` without burning `next_seq`.
    let mut capped = SyncDoc::with_limits(p1, 1, 2);
    capped.set_lww(StateKey::of("a"), &1u64, 100).unwrap();
    assert!(matches!(
        capped.set_lww(StateKey::of("b"), &2u64, 101),
        Err(SyncError::SlotLimitExceeded { max_slots: 1 })
    ));
    assert_eq!(capped.version_vector().get(p1), 1);
}

#[test]
fn p1_1_join_blocks_reserved_peers_and_rejoin_evicts_old_bindings() {
    let room_id = RoomId::of("p1_1.join");
    let cfg = RoomConfig::new(room_id);
    let server_peer = cfg.server_peer_id;
    let mut room = Room::new(cfg, &ManualSyncRandom::new(1)).expect("room");
    let s1 = SessionId::new(1).unwrap();
    let s2 = SessionId::new(2).unwrap();

    // Reject both `server_peer_id` and `PeerId::SEED`.
    for reserved in [server_peer, PeerId::SEED] {
        let res = room.handle_sync_frame(
            s1,
            SyncFrame::new(
                room_id,
                SyncBody::JoinRoom {
                    last_seq: 0,
                    room_epoch: 0,
                    accept_less: false,
                    peer_id: reserved,
                    role: PeerRole::CrdtPeer,
                    version_vector: VersionVector::new(),
                },
            ),
            1_000,
        );
        assert!(matches!(
            res,
            Err(SyncError::Unauthorized(SyncRejectReason::Unauthorized))
        ));
    }
    assert_eq!(room.peer_count(), 0);

    // Join s1 as PeerId(10), add presence, then re-join SAME s1 as PeerId(11):
    // old PeerId(10) must be unbound so s2 can now claim PeerId(10), and old presence evicted.
    let p10 = PeerId::new(10);
    let p11 = PeerId::new(11);
    room.handle_sync_frame(
        s1,
        SyncFrame::new(
            room_id,
            SyncBody::JoinRoom {
                last_seq: 0,
                room_epoch: 0,
                accept_less: false,
                peer_id: p10,
                role: PeerRole::CrdtPeer,
                version_vector: VersionVector::new(),
            },
        ),
        1_000,
    )
    .unwrap();
    let mut pbuf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let n = encode_single_presence_into(
        room_id,
        PresenceOp::Update,
        1_010,
        PresenceEntryRef::new(p10, 1, Some((1.0, 2.0)), false, b"hi").unwrap(),
        &mut pbuf,
    )
    .unwrap();
    room.handle_presence_bytes(s1, &pbuf[..n], 1_010).unwrap();
    assert_eq!(room.presence().active_count(), 1);

    room.handle_sync_frame(
        s1,
        SyncFrame::new(
            room_id,
            SyncBody::JoinRoom {
                last_seq: 0,
                room_epoch: 0,
                accept_less: false,
                peer_id: p11,
                role: PeerRole::CrdtPeer,
                version_vector: VersionVector::new(),
            },
        ),
        1_020,
    )
    .unwrap();
    assert_eq!(
        room.presence().active_count(),
        0,
        "old peer presence must be evicted on re-join"
    );

    // s2 can now cleanly claim PeerId(10) (proving peer_id_to_session did not leak).
    room.handle_sync_frame(
        s2,
        SyncFrame::new(
            room_id,
            SyncBody::JoinRoom {
                last_seq: 0,
                room_epoch: 0,
                accept_less: false,
                peer_id: p10,
                role: PeerRole::CrdtPeer,
                version_vector: VersionVector::new(),
            },
        ),
        1_030,
    )
    .unwrap();
    assert_eq!(room.peer_count(), 2);
}

#[test]
fn p1_2_outbox_cap_1_preserves_control_frames_and_bounds_unjoined_ring() {
    let room_id = RoomId::of("p1_2.control_lane");
    let mut room = Room::new(
        RoomConfig::new(room_id).with_outbox_cap(1),
        &ManualSyncRandom::new(1),
    )
    .expect("room");
    let s_fast = SessionId::new(1).unwrap();
    let s_slow = SessionId::new(2).unwrap();
    let s_leaving = SessionId::new(3).unwrap();

    // Join all 3 peers; intentionally DO NOT drain `s_slow` yet so its `JoinAck` sits in outbox!
    for (sid, pid) in [(s_fast, 1u64), (s_slow, 2), (s_leaving, 3)] {
        room.handle_sync_frame(
            sid,
            SyncFrame::new(
                room_id,
                SyncBody::JoinRoom {
                    last_seq: 0,
                    room_epoch: 0,
                    accept_less: false,
                    peer_id: PeerId::new(pid),
                    role: PeerRole::CrdtPeer,
                    version_vector: VersionVector::new(),
                },
            ),
            1_000,
        )
        .unwrap();
    }

    // Flood 20 deltas from s_fast + trigger a SyncReject on s_slow + disconnect s_leaving (PeerLeft).
    let mut fast_doc = SyncDoc::new(PeerId::new(1));
    for i in 1..=20u64 {
        let rec = fast_doc
            .set_lww(StateKey::scoped(2, i, 0), &i, 1_100 + i)
            .unwrap();
        room.handle_sync_frame(
            s_fast,
            SyncFrame::new(
                room_id,
                SyncBody::SyncDelta {
                    room_epoch: room.room_epoch(),
                    delta: NvCrdtDelta::new(
                        PeerId::new(1),
                        fast_doc.version_vector().clone(),
                        vec![rec],
                    ),
                },
            ),
            1_100 + i,
        )
        .unwrap();
    }
    // Trigger SyncReject on s_slow (bad epoch).
    let _ = room.handle_sync_frame(
        s_slow,
        SyncFrame::new(
            room_id,
            SyncBody::SyncDigest {
                sender: PeerId::new(2),
                room_epoch: 99,
                version_vector: VersionVector::new(),
                people: 0,
            },
        ),
        1_200,
    );
    // Disconnect s_leaving -> broadcasts reliable PeerLeft to s_slow.
    let _ = room.on_peer_disconnected(s_leaving, 1_210);

    // Delta lane stayed strictly <= 1 while control lane preserved JoinAck, SyncReject, PeerLeft!
    assert!(room.peer_outbox_len(s_slow) <= 1);
    assert!(room.peer_dropped_deltas(s_slow) >= 18);

    let mut out = Vec::new();
    room.drain_peer_outbound(s_slow, &mut out);
    let mut saw_join_ack = false;
    let mut saw_reject = false;
    let mut saw_peer_left = false;
    let mut saw_digest = false;
    for pkt in &out {
        match pkt.channel {
            OutboundChannel::ReliableSync => {
                match SyncFrame::decode(&pkt.payload, 1024 * 1024).unwrap().body {
                    SyncBody::JoinAck { .. } => saw_join_ack = true,
                    SyncBody::SyncReject { .. } => saw_reject = true,
                    SyncBody::SyncDigest { .. } => saw_digest = true,
                    _ => {}
                }
            }
            OutboundChannel::ReliablePresence => {
                let v = nativeview_sync::PresenceFrameView::decode(&pkt.payload).unwrap();
                if v.header.op == PresenceOp::PeerLeft {
                    saw_peer_left = true;
                }
            }
            OutboundChannel::PresenceDatagram => {}
        }
    }
    assert!(saw_join_ack, "JoinAck must survive delta backpressure");
    assert!(saw_reject, "SyncReject must survive delta backpressure");
    assert!(saw_peer_left, "PeerLeft must survive delta backpressure");
    assert!(
        saw_digest,
        "coalesced SyncDigest must be emitted after delta drop"
    );

    // Unjoined outbox flood stays bounded at MAX_UNJOINED_OUTBOX.
    for i in 100..(100 + MAX_UNJOINED_OUTBOX as u32 + 64) {
        let _ = room.handle_sync_frame(
            SessionId::new(i).unwrap(),
            SyncFrame::new(
                room_id,
                SyncBody::JoinRoom {
                    last_seq: 0,
                    room_epoch: 0,
                    accept_less: false,
                    peer_id: PeerId::SEED,
                    role: PeerRole::CrdtPeer,
                    version_vector: VersionVector::new(),
                },
            ),
            1_300,
        );
    }
    assert!(room.unjoined_outbox_len() <= MAX_UNJOINED_OUTBOX);
}
