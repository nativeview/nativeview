//! Regression and adversarial edge-case suite covering every P0/P1/P2 review invariant:
//! - P0-1: Policy rejection causal frontier progression, empty-slot LWW non-fabrication,
//!   zero infinite `RgaInsert` re-send loops, and non-compensable op rollback/convergence
//! - P0-2: Out-of-order gap budget cap & `max_slots` cap fail-closed enforcement
//! - P1-1: Reserved peer ID (`server_peer_id` / `PeerId::SEED`) rejection & re-join cleanup
//! - P1-2: Control-lane protection under `outbox_cap = 1` & bounded `unjoined_outbox` ring
//! - P1-3: Atomic `SlotKindMismatch` validation & `handle_presence_bytes` pre-validation
//! - P1-4: Ghost cursor cleanup, stale post-`PeerLeft` filtering, `assigned_peer_id`, meta cap
//! - P1-6: `impl_sync_value_cbor!` hygiene without `nativeview_interop` import & with shadowed `Result`
//! - P2: Throttler leaving/short-buf guards, `room_epoch`, UTF-8 reject detail truncation,
//!   `rga_insert_after`, `gcounter_increment`, `PresenceFrame::to_wire_frame`, CBOR edge cases

use nativeview_sync::{
    encode_single_presence_into, validate_cbor_slice, AuthorityMode, CrdtRecord, CrdtValue,
    HlcTimestamp, MemorySyncHub, NvCrdtDelta, OpId, OutboundChannel, PeerId, PeerPrincipal,
    PeerRole, PresenceEntryHeader, PresenceEntryRef, PresenceFrame, PresenceFrameHeader,
    PresenceIngestOutcome, PresenceOp, PresenceTable, PresenceThrottler, Room, RoomConfig, RoomId,
    RoomPolicy, RoomStatus, SessionId, StateKey, SyncBody, SyncClient, SyncDoc, SyncError,
    SyncFrame, SyncRejectReason, SyncValue, VersionVector, MAX_PRESENCE_PAYLOAD_BYTES,
    MAX_REJECT_DETAIL_BYTES, MAX_SYNC_CBOR_COLLECTION_LEN, MAX_SYNC_CBOR_ITEMS,
    MAX_UNJOINED_OUTBOX, PRESENCE_SINGLE_UPDATE_BUF_LEN,
};

mod macro_hygiene_shadowed {
    #[allow(dead_code)]
    type Result<T> = core::option::Option<T>;

    #[derive(Debug, Clone, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
    #[cbor(map)]
    pub struct HygienicBlock {
        #[n(0)]
        pub id: u32,
        #[n(1)]
        pub label: String,
    }

    nativeview_sync::impl_sync_value_cbor!(HygienicBlock);
}

#[test]
fn p1_6_impl_sync_value_cbor_macro_hygiene_with_shadowed_result() {
    let val = macro_hygiene_shadowed::HygienicBlock {
        id: 7,
        label: "hygienic".into(),
    };
    let encoded = val.to_crdt_value().expect("encode hygienic block");
    let decoded =
        macro_hygiene_shadowed::HygienicBlock::from_crdt_value(&encoded).expect("decode block");
    assert_eq!(decoded, val);
}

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
            record: &CrdtRecord,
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
    let s_admin = hub.add_client(SyncClient::new(room_id, admin));
    let s_user = hub.add_client(SyncClient::new(room_id, user));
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
        let _ = u.set_lww(ok_key, &"valid-after-reject".to_owned(), 1_210).unwrap();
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
    assert_eq!(hub.client(s_user).unwrap().doc().read_lww_scalar(empty_locked), None);

    // (a) Causal VersionVector on server MUST advance past ALL ops (rejected + valid = 8 ops)!
    let user_vv_on_room = hub.room().doc().version_vector().get(user);
    let user_vv_local = hub.client(s_user).unwrap().doc().version_vector().get(user);
    assert_eq!(
        user_vv_on_room, user_vv_local,
        "server frontier must advance past rejected ops without freezing"
    );
    assert_eq!(user_vv_on_room, 8);
    assert_eq!(hub.room().doc().read_lww_str(ok_key), Some("valid-after-reject"));

    // (d) All 4 non-compensable ops rolled back cleanly on user and match room & admin!
    let u = hub.client(s_user).unwrap();
    assert_eq!(u.rejections().len(), 6);
    assert_eq!(u.doc().read_g_counter(gcounter_key), Some(5));
    assert_eq!(u.doc().read_pn_counter(pncounter_key), Some(10));
    assert!(u.doc().read_orset_string(NS).unwrap().contains(&"keep-me".to_owned()));
    assert_eq!(u.doc().read_rga_visible_ids(rga_key).unwrap().len(), 2);
    assert_eq!(u.doc().canonical_digest(), hub.room().doc().canonical_digest());
    assert_eq!(
        hub.client(s_admin).unwrap().doc().canonical_digest(),
        hub.room().doc().canonical_digest()
    );

    // (b) Subsequent SyncDigest & reconnect must NOT re-send rejected RgaInsert or trigger infinite loops!
    let rejects_before = hub.client(s_user).unwrap().rejections().len();
    hub.trigger_anti_entropy();
    let digest_frames = hub.pump_until_idle(1_400, 16).unwrap();
    assert!(
        digest_frames <= 4,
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
    );
    let s1 = SessionId::new(1).unwrap();
    let p1 = PeerId::new(10);

    room.handle_sync_frame(
        s1,
        SyncFrame::new(
            room_id,
            SyncBody::JoinRoom {
                peer_id: p1,
                role: PeerRole::CrdtPeer,
                token: String::new(),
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
    let gap_records: Vec<CrdtRecord> = (10..=15u64)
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
                room_epoch: 1,
                delta: NvCrdtDelta::new(p1, VersionVector::new(), gap_records),
            },
        ),
        1_050,
    );
    assert!(matches!(err, Err(SyncError::OutOfOrderGapLimitExceeded { max_gaps: 4, .. })));
    assert_eq!(room.doc().slot_count(), 0, "atomic reject must not allocate slots");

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
                room_epoch: 1,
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
    let mut room = Room::new(cfg);
    let s1 = SessionId::new(1).unwrap();
    let s2 = SessionId::new(2).unwrap();

    // Reject both `server_peer_id` and `PeerId::SEED`.
    for reserved in [server_peer, PeerId::SEED] {
        let res = room.handle_sync_frame(
            s1,
            SyncFrame::new(
                room_id,
                SyncBody::JoinRoom {
                    peer_id: reserved,
                    role: PeerRole::CrdtPeer,
                    token: String::new(),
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
                peer_id: p10,
                role: PeerRole::CrdtPeer,
                token: String::new(),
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
                peer_id: p11,
                role: PeerRole::CrdtPeer,
                token: String::new(),
                version_vector: VersionVector::new(),
            },
        ),
        1_020,
    )
    .unwrap();
    assert_eq!(room.presence().active_count(), 0, "old peer presence must be evicted on re-join");

    // s2 can now cleanly claim PeerId(10) (proving peer_id_to_session did not leak).
    room.handle_sync_frame(
        s2,
        SyncFrame::new(
            room_id,
            SyncBody::JoinRoom {
                peer_id: p10,
                role: PeerRole::CrdtPeer,
                token: String::new(),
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
    let mut room = Room::new(RoomConfig::new(room_id).with_outbox_cap(1));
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
                    peer_id: PeerId::new(pid),
                    role: PeerRole::CrdtPeer,
                    token: String::new(),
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
                    room_epoch: 1,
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
    assert!(saw_digest, "coalesced SyncDigest must be emitted after delta drop");

    // Unjoined outbox flood stays bounded at MAX_UNJOINED_OUTBOX.
    for i in 100..(100 + MAX_UNJOINED_OUTBOX as u32 + 64) {
        let _ = room.handle_sync_frame(
            SessionId::new(i).unwrap(),
            SyncFrame::new(
                room_id,
                SyncBody::JoinRoom {
                    peer_id: PeerId::SEED,
                    role: PeerRole::CrdtPeer,
                    token: String::new(),
                    version_vector: VersionVector::new(),
                },
            ),
            1_300,
        );
    }
    assert!(room.unjoined_outbox_len() <= MAX_UNJOINED_OUTBOX);
}

#[test]
fn p1_3_atomic_slot_kind_mismatch_and_presence_prevalidation() {
    let p1 = PeerId::new(1);
    let p2 = PeerId::new(2);
    let key = StateKey::of("typed.slot");
    let mut doc = SyncDoc::new(p1);
    doc.set_lww(key, &42u64, 1_000).unwrap();
    let vv_before = doc.version_vector().clone();

    // Local writer mismatch must NOT increment next_seq or version_vector.
    assert!(matches!(
        doc.rga_push(key, &"bad".to_owned()),
        Err(SyncError::SlotKindMismatch { .. })
    ));
    assert_eq!(doc.version_vector(), &vv_before);

    // Remote apply_record mismatch must NOT advance version_vector or out_of_order_seqs.
    let bad_remote = CrdtRecord::RgaInsert {
        namespace: 0,
        list_id: key.raw(),
        id: OpId::new(p2, 5),
        after_id: None,
        value: CrdtValue::U32(1),
    };
    assert!(matches!(
        doc.apply_record(&bad_remote, 1_010),
        Err(SyncError::SlotKindMismatch { .. })
    ));
    assert_eq!(doc.version_vector().get(p2), 0);

    // In `Room::handle_delta`, SlotKindMismatch converts into per-record SyncReject::InvalidSchema
    // without aborting sibling valid records in the same batch.
    let room_id = RoomId::of("p1_3.room");
    let mut room = Room::new(RoomConfig::new(room_id).with_max_presence_bytes(8));
    let s1 = SessionId::new(1).unwrap();
    room.handle_sync_frame(
        s1,
        SyncFrame::new(
            room_id,
            SyncBody::JoinRoom {
                peer_id: p1,
                role: PeerRole::CrdtPeer,
                token: String::new(),
                version_vector: VersionVector::new(),
            },
        ),
        1_000,
    )
    .unwrap();
    let mut out = Vec::new();
    room.drain_peer_outbound(s1, &mut out);

    let ok_key = StateKey::of("valid.sibling");
    let batch = vec![
        CrdtRecord::LwwSet {
            namespace: 0,
            entity_id: key.raw(),
            field_id: 0,
            op_id: OpId::new(p1, 1),
            timestamp: HlcTimestamp::new(1_010, 0, p1.as_u64()),
            value: CrdtValue::U64(1),
        },
        CrdtRecord::RgaInsert {
            namespace: 0,
            list_id: key.raw(),
            id: OpId::new(p1, 2),
            after_id: None,
            value: CrdtValue::U32(9),
        },
        CrdtRecord::LwwSet {
            namespace: 0,
            entity_id: ok_key.raw(),
            field_id: 0,
            op_id: OpId::new(p1, 3),
            timestamp: HlcTimestamp::new(1_020, 0, p1.as_u64()),
            value: CrdtValue::U64(77),
        },
    ];
    room.handle_sync_frame(
        s1,
        SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: 1,
                delta: NvCrdtDelta::new(p1, VersionVector::new(), batch),
            },
        ),
        1_030,
    )
    .unwrap();
    assert_eq!(room.doc().read_lww_u64(ok_key), Some(77));
    assert_eq!(room.doc().version_vector().get(p1), 3);
    out.clear();
    room.drain_peer_outbound(s1, &mut out);
    assert!(out.iter().any(|p| {
        matches!(
            SyncFrame::decode(&p.payload, 1024 * 1024).unwrap().body,
            SyncBody::SyncReject {
                rejected_op,
                reason: SyncRejectReason::InvalidSchema,
                ..
            } if rejected_op == OpId::new(p1, 2)
        )
    }));

    // Client-sent PresenceOp::BatchSnapshot MUST be rejected cleanly.
    let mut pbuf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let snap_n = encode_single_presence_into(
        room_id,
        PresenceOp::BatchSnapshot,
        1_040,
        PresenceEntryRef::new(p1, 1, Some((1.0, 2.0)), false, b"ok").unwrap(),
        &mut pbuf,
    )
    .unwrap();
    assert!(matches!(
        room.handle_presence_bytes(s1, &pbuf[..snap_n], 1_040),
        Err(SyncError::InvalidOp(_))
    ));
    assert_eq!(room.presence().active_count(), 0);

    // Multi-entry presence frame where entry #1 is valid and entry #2 exceeds `max_presence_bytes`
    // (or spoofs peer) MUST fail atomically with ZERO mutation to `room.presence()`.
    let mut mbuf = [0u8; 512];
    let e_ok = PresenceEntryRef::new(p1, 1, Some((1.0, 2.0)), false, b"ok").unwrap();
    let e_big = PresenceEntryRef::new(p1, 2, Some((3.0, 4.0)), false, b"too-long-meta-123").unwrap();
    let hdr = PresenceFrameHeader::new(PresenceOp::Update, 2, room_id, 1_050);
    let mn = nativeview_sync::encode_presence_frame_into(hdr, &[e_ok, e_big], &mut mbuf).unwrap();
    assert!(matches!(
        room.handle_presence_bytes(s1, &mbuf[..mn], 1_050),
        Err(SyncError::PayloadTooLarge {
            kind: "presence_meta",
            max: 8,
            ..
        })
    ));
    assert_eq!(room.presence().active_count(), 0, "multi-entry presence error must be atomic");
}

#[test]
fn p1_4_client_ghost_cursors_stale_post_leave_assigned_peer_and_negotiated_meta_cap() {
    let room_id = RoomId::of("p1_4.client");
    let mut hub = MemorySyncHub::new(RoomConfig::new(room_id).with_max_presence_bytes(16));
    let sa = hub.add_client(SyncClient::new(room_id, PeerId::new(1)));
    let sb = hub.add_client(SyncClient::new(room_id, PeerId::new(2)));
    hub.pump_until_idle(1_000, 16).unwrap();

    // Negotiated `max_presence_bytes = 16` enforced on `SyncClient` / `PresenceThrottler`.
    assert!(hub.client_mut(sa).unwrap().set_presence_meta(&[0u8; 17]).is_err());
    hub.client_mut(sa).unwrap().set_presence_meta(b"16-bytes-exact!!").unwrap();
    hub.client_mut(sa).unwrap().set_cursor(10.0, 20.0);
    hub.tick_presence(1_050).unwrap();
    assert_eq!(hub.client(sb).unwrap().presence().active_count(), 1);

    // Capture a stale UDP presence frame for Peer 1 (seq=1), then disconnect Peer 1.
    let mut stale_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let stale_n = encode_single_presence_into(
        room_id,
        PresenceOp::Update,
        1_050,
        PresenceEntryRef::new(PeerId::new(1), 1, Some((10.0, 20.0)), false, b"stale").unwrap(),
        &mut stale_buf,
    )
    .unwrap();
    let _ = hub.disconnect_client(sa, 1_100);
    hub.pump_until_idle(1_110, 8).unwrap();
    assert_eq!(hub.client(sb).unwrap().presence().active_count(), 0);

    // Delivering the stale in-flight UDP frame after PeerLeft must NOT resurrect a ghost cursor!
    let _ = hub
        .client_mut(sb)
        .unwrap()
        .handle_presence_bytes(&stale_buf[..stale_n], 1_120)
        .unwrap();
    assert_eq!(
        hub.client(sb).unwrap().presence().active_count(),
        0,
        "stale post-PeerLeft datagram must be ignored"
    );

    // Client local sweep_presence & disconnect clear ghost cursors cleanly.
    let mut c = SyncClient::new(room_id, PeerId::new(5));
    let mut ubuf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let un = encode_single_presence_into(
        room_id,
        PresenceOp::Update,
        2_000,
        PresenceEntryRef::new(PeerId::new(9), 1, Some((1.0, 1.0)), false, &[]).unwrap(),
        &mut ubuf,
    )
    .unwrap();
    c.handle_presence_bytes(&ubuf[..un], 2_000).unwrap();
    assert_eq!(c.presence().active_count(), 1);
    let mut expired = Vec::new();
    assert_eq!(c.sweep_presence(20_000, &mut expired), 1);
    assert_eq!(expired, vec![PeerId::new(9)]);

    // `assigned_peer_id` change on non-empty local doc fails closed instead of desyncing.
    let mut dirty_client = SyncClient::new(room_id, PeerId::new(50));
    dirty_client
        .set_lww(StateKey::of("offline.edit"), &1u64, 1_000)
        .unwrap();
    let mismatch_ack = SyncFrame::new(
        room_id,
        SyncBody::JoinAck {
            assigned_peer_id: PeerId::new(51),
            authority_mode: AuthorityMode::CrdtPeer,
            presence_hz: 30,
            max_presence_bytes: 256,
            room_epoch: 1,
            version_vector: VersionVector::new(),
        },
    );
    assert!(matches!(
        dirty_client.handle_sync_frame(mismatch_ack, 1_050),
        Err(SyncError::PeerSpoofing { .. })
    ));
}

#[test]
fn p2_edge_cases_throttler_epoch_utf8_detail_cbor_and_presence_wire_envelope() {
    let room_id = RoomId::of("p2.edges");
    let p1 = PeerId::new(1);

    // P2-2: PresenceThrottler stops emitting heartbeats once leaving, and does NOT bump seq on error.
    let mut th = PresenceThrottler::new(33, 5_000);
    let mut tiny = [0u8; 8];
    th.set_cursor(1.0, 2.0);
    assert!(th.poll_flush_into(room_id, p1, 1_000, &mut tiny).is_err());
    let mut full = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let n = th.poll_flush_into(room_id, p1, 1_000, &mut full).unwrap().unwrap();
    let v = nativeview_sync::PresenceFrameView::decode(&full[..n]).unwrap();
    assert_eq!(v.entries().next().unwrap().header.seq, 1, "failed encode must not burn seq");

    th.mark_leaving();
    let n_leave = th.poll_flush_into(room_id, p1, 1_010, &mut full).unwrap().unwrap();
    assert_eq!(
        nativeview_sync::PresenceFrameView::decode(&full[..n_leave]).unwrap().header.op,
        PresenceOp::PeerLeft
    );
    assert!(
        th.poll_flush_into(room_id, p1, 10_000, &mut full).unwrap().is_none(),
        "leaving throttler must not emit idle heartbeats"
    );

    // P2-1: `PresenceTable::evict_slot` guards `session_to_slot` against removing a reused session.
    let mut table = PresenceTable::new(8, 15_000);
    let s1 = SessionId::new(1).unwrap();
    let e1 = PresenceEntryRef::new(PeerId::new(1), 1, Some((0.0, 0.0)), false, &[]).unwrap();
    let e2 = PresenceEntryRef::new(PeerId::new(2), 1, Some((1.0, 1.0)), false, &[]).unwrap();
    assert_eq!(table.ingest_update(Some(s1), e1, 100).unwrap(), PresenceIngestOutcome::Joined);
    assert_eq!(table.ingest_update(Some(s1), e2, 101).unwrap(), PresenceIngestOutcome::Joined);
    assert!(table.remove_peer(PeerId::new(1)));
    assert!(
        table.get_by_session(s1).is_some(),
        "evicting stale peer must not erase session_to_slot now owned by PeerId(2)"
    );

    // P2-4: Custom RoomPolicy returning oversized multibyte UTF-8 detail truncates cleanly on char boundary.
    struct LongDetailPolicy;
    impl RoomPolicy for LongDetailPolicy {
        fn validate_record(
            &self,
            _principal: &PeerPrincipal,
            _record: &CrdtRecord,
        ) -> Result<(), (SyncRejectReason, &'static str)> {
            // 100 four-byte emoji = 400 bytes (> MAX_REJECT_DETAIL_BYTES = 256).
            Err((
                SyncRejectReason::Unauthorized,
                "🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥",
            ))
        }
    }
    let mut room = Room::with_policy(RoomConfig::new(room_id), LongDetailPolicy);
    room.handle_sync_frame(
        s1,
        SyncFrame::new(
            room_id,
            SyncBody::JoinRoom {
                peer_id: p1,
                role: PeerRole::CrdtPeer,
                token: String::new(),
                version_vector: VersionVector::new(),
            },
        ),
        1_000,
    )
    .unwrap();
    let mut out = Vec::new();
    room.drain_peer_outbound(s1, &mut out);
    let mut doc = SyncDoc::new(p1);
    let rec = doc.set_lww(StateKey::of("x"), &1u64, 1_010).unwrap();
    room.handle_sync_frame(
        s1,
        SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: 1,
                delta: NvCrdtDelta::new(p1, doc.version_vector().clone(), vec![rec]),
            },
        ),
        1_010,
    )
    .unwrap();
    out.clear();
    room.drain_peer_outbound(s1, &mut out);
    let rej = out
        .iter()
        .find_map(|p| match SyncFrame::decode(&p.payload, 1024 * 1024).unwrap().body {
            SyncBody::SyncReject { detail, .. } => Some(detail),
            _ => None,
        })
        .expect("SyncReject emitted with truncated UTF-8 detail");
    assert!(rej.len() <= MAX_REJECT_DETAIL_BYTES && !rej.is_empty());

    // P2-6: PresenceFrame::to_wire_frame envelope round-trip (datagram for Update, reliable for PeerLeft).
    let pf = PresenceFrame {
        header: PresenceFrameHeader::new(PresenceOp::Update, 1, room_id, 500),
        entries: vec![nativeview_sync::PresenceEntry {
            header: PresenceEntryHeader::new(p1, 9, Some((3.5, 4.5)), false, 3),
            meta: b"abc".to_vec(),
        }],
    };
    let wf = pf.to_wire_frame(7).unwrap();
    let wf_bytes = wf.encode().unwrap();
    let wf_ref = nativeview_wire_core::NvWireFrameRef::decode(&wf_bytes, 4096).unwrap();
    assert_eq!(wf_ref.header.channel, nativeview_wire_core::NvWireChannel::Presence);
    assert_eq!(wf_ref.header.kind, nativeview_wire_core::NvWireKind::Presence);
    assert!(wf_ref.header.is_datagram());
    let pf_view = nativeview_sync::PresenceFrameView::decode(wf_ref.payload).unwrap();
    assert_eq!(pf_view.header.room_id, room_id);
    assert_eq!(pf_view.entries().next().unwrap().meta, b"abc");

    let pf_left = PresenceFrame {
        header: PresenceFrameHeader::new(PresenceOp::PeerLeft, 1, room_id, 501),
        entries: vec![nativeview_sync::PresenceEntry {
            header: PresenceEntryHeader::new(p1, 10, None, true, 0),
            meta: Vec::new(),
        }],
    };
    let wf_left = pf_left.to_wire_frame(8).unwrap();
    let wf_left_bytes = wf_left.encode().unwrap();
    let wf_left_ref = nativeview_wire_core::NvWireFrameRef::decode(&wf_left_bytes, 4096).unwrap();
    assert!(!wf_left_ref.header.is_datagram());
    let pf_left_view = nativeview_sync::PresenceFrameView::decode(wf_left_ref.payload).unwrap();
    assert_eq!(pf_left_view.header.op, PresenceOp::PeerLeft);

    // P2-6: validate_cbor_slice comprehensive RFC 8949 edge cases.
    // Valid indefinite array [1, 2]
    assert!(validate_cbor_slice(&[0x9f, 0x01, 0x02, 0xff], 64).is_ok());
    // Valid indefinite map {1: 2}
    assert!(validate_cbor_slice(&[0xbf, 0x01, 0x02, 0xff], 64).is_ok());
    // Invalid odd-key indefinite map {1: <break>}
    assert!(validate_cbor_slice(&[0xbf, 0x01, 0xff], 64).is_err());
    // Valid indefinite text string ("a" + "b")
    assert!(validate_cbor_slice(&[0x7f, 0x61, b'a', 0x61, b'b', 0xff], 64).is_ok());
    // Invalid UTF-8 in definite & indefinite text string
    assert!(validate_cbor_slice(&[0x62, 0xff, 0xfe], 64).is_err());
    assert!(validate_cbor_slice(&[0x7f, 0x62, 0xff, 0xfe, 0xff], 64).is_err());
    // Nested indefinite chunk inside indefinite text string rejected
    assert!(validate_cbor_slice(&[0x7f, 0x7f, 0xff, 0xff], 64).is_err());
    // Major 7 ai=24 simple value: < 32 invalid, >= 32 valid
    assert!(validate_cbor_slice(&[0xf8, 31], 64).is_err());
    assert!(validate_cbor_slice(&[0xf8, 32], 64).is_ok());
    // Trailing byte after valid root item rejected
    assert!(validate_cbor_slice(&[0x01, 0x02], 64).is_err());
    // Definite array exceeding MAX_SYNC_CBOR_COLLECTION_LEN rejected without allocating
    let over_col = (MAX_SYNC_CBOR_COLLECTION_LEN as u32 + 1).to_be_bytes();
    assert!(validate_cbor_slice(&[0x9a, over_col[0], over_col[1], over_col[2], over_col[3]], 64).is_err());
    // Indefinite array exceeding MAX_SYNC_CBOR_COLLECTION_LEN rejected
    let mut over_indef = Vec::with_capacity(MAX_SYNC_CBOR_COLLECTION_LEN + 3);
    over_indef.push(0x9f);
    over_indef.resize(MAX_SYNC_CBOR_COLLECTION_LEN + 2, 0x00);
    over_indef.push(0xff);
    assert!(validate_cbor_slice(&over_indef, over_indef.len()).is_err());
    // Total item budget > MAX_SYNC_CBOR_ITEMS rejected (3 arrays of 50_000 zeros = 150_004 items)
    let mut over_items = Vec::with_capacity(MAX_SYNC_CBOR_ITEMS + 32);
    over_items.push(0x83); // outer 3-element array
    for _ in 0..3 {
        over_items.push(0x99); // u16 array len = 50_000
        over_items.extend_from_slice(&50_000u16.to_be_bytes());
        over_items.resize(over_items.len() + 50_000, 0x00);
    }
    assert!(validate_cbor_slice(&over_items, over_items.len()).is_err());

    // Keep MAX_PRESENCE_PAYLOAD_BYTES referenced cleanly.
    assert_eq!(MAX_PRESENCE_PAYLOAD_BYTES, 256);
    assert_eq!(
        RoomConfig::new(room_id).with_max_presence_bytes(64).max_presence_bytes,
        64
    );
    assert_eq!(
        SyncClient::new(room_id, p1).status(),
        RoomStatus::Offline
    );
}

#[test]
fn r2_p0_1_offline_coalesced_lww_counter_reconnect_exceeds_gap_cap() {
    let room_id = RoomId::of("r2.p0_1.coalesced_reconnect");
    let p_a = PeerId::new(11);
    let p_b = PeerId::new(12);

    // Tight gap cap = 4; offline client will coalesce writes and create 10+ distinct slots.
    let mut hub = MemorySyncHub::new(RoomConfig::new(room_id).with_max_out_of_order_gaps(4));
    let sa = hub.add_client(SyncClient::new(room_id, p_a));
    let sb = hub.add_client(SyncClient::new(room_id, p_b));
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
        hub.room().doc().read_g_counter(StateKey::of("coalesced.gc")),
        Some(10)
    );
    assert_eq!(
        hub.room().doc().read_pn_counter(StateKey::of("coalesced.pn")),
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
    let mut room = Room::new(RoomConfig::new(room_id).with_max_out_of_order_gaps(4));
    let s1 = SessionId::new(1).unwrap();
    let s2 = SessionId::new(2).unwrap();
    for (sid, pid) in [(s1, p1), (s2, p2)] {
        room.handle_sync_frame(
            sid,
            SyncFrame::new(
                room_id,
                SyncBody::JoinRoom {
                    peer_id: pid,
                    role: PeerRole::CrdtPeer,
                    token: String::new(),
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
                room_epoch: 1,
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
                peer2_doc.apply_delta_with_frontier(&delta, 1_060, false).unwrap();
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
    assert_eq!(atomic_doc.slot_count(), 0, "mid-delta SlotKindMismatch must be atomic");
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
    assert_eq!(atomic_doc.slot_count(), 0, "mid-delta SlotLimitExceeded must be atomic");
    assert_eq!(atomic_doc.version_vector().get(p1), 0);

    // 3. P2-3: Failed SyncDelta on SyncClient must NOT pollute `optimistic_backups`.
    let mut client = SyncClient::new(room_id, p2);
    let my_key = StateKey::of("client.optimistic");
    let local_op = client.set_lww(my_key, &42u64, 1_000).unwrap();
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
                    rejected_op: local_op,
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
            record: &CrdtRecord,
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
    let mut room = Room::with_policy(cfg, RejectRgaAndOrSet { blocked: user });

    let s_admin = SessionId::new(1).unwrap();
    let s_user = SessionId::new(2).unwrap();
    for (sid, pid) in [(s_admin, admin), (s_user, user)] {
        room.handle_sync_frame(
            sid,
            SyncFrame::new(
                room_id,
                SyncBody::JoinRoom {
                    peer_id: pid,
                    role: PeerRole::CrdtPeer,
                    token: String::new(),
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
                room_epoch: 1,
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
                room_epoch: 1,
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
                SyncBody::SyncDelta { delta, .. } if delta.records.len() == 2
            )
        }),
        "accepted sibling records must fan out cleanly to admin"
    );

    let mut user_out = Vec::new();
    room.drain_peer_outbound(s_user, &mut user_out);
    let reject_count = user_out
        .iter()
        .filter(|p| {
            matches!(
                SyncFrame::decode(&p.payload, 1024 * 1024).unwrap().body,
                SyncBody::SyncReject { .. }
            )
        })
        .count();
    assert_eq!(reject_count, 4);
}

#[test]
fn r2_p1_2_quick_peer_reload_rejoin_same_peer_id_propagates_immediately() {
    let room_id = RoomId::of("r2.p1_2.quick_rejoin");
    let p1 = PeerId::new(41);
    let p2 = PeerId::new(42);

    let mut hub = MemorySyncHub::new(RoomConfig::new(room_id));
    let s1 = hub.add_client(SyncClient::new(room_id, p1));
    let s2 = hub.add_client(SyncClient::new(room_id, p2));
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
    let s1_reloaded = hub.add_client(SyncClient::new(room_id, p1));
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
    hub.client_mut(s1_reloaded)
        .unwrap()
        .set_cursor(99.0, 101.0);
    hub.tick_presence(1_500).unwrap();
    let (p2_slot2, _) = hub.client(s2).unwrap().presence().get(p1).unwrap();
    assert_eq!(p2_slot2.seq, 2);
    assert_eq!(p2_slot2.cursor(), Some((99.0, 101.0)));
}

#[test]
fn r3_p0_1_server_validated_compensating_ops_advance_server_vv_and_doc_mut() {
    struct RejectBlockedUser {
        blocked: PeerId,
    }
    impl RoomPolicy for RejectBlockedUser {
        fn validate_record(
            &self,
            principal: &PeerPrincipal,
            _record: &CrdtRecord,
        ) -> Result<(), (SyncRejectReason, &'static str)> {
            if principal.peer_id == self.blocked {
                Err((SyncRejectReason::Unauthorized, "blocked user"))
            } else {
                Ok(())
            }
        }
    }

    let room_id = RoomId::of("r3.p0_1.server_vv");
    let admin = PeerId::new(51);
    let user = PeerId::new(52);
    let cfg = RoomConfig::new(room_id)
        .with_authority_mode(AuthorityMode::ServerValidated)
        .with_max_out_of_order_gaps(3);
    let server_peer = cfg.server_peer_id;
    let mut room = Room::with_policy(cfg, RejectBlockedUser { blocked: user });

    let s_admin = SessionId::new(1).unwrap();
    let s_user = SessionId::new(2).unwrap();
    for (sid, pid) in [(s_admin, admin), (s_user, user)] {
        room.handle_sync_frame(
            sid,
            SyncFrame::new(
                room_id,
                SyncBody::JoinRoom {
                    peer_id: pid,
                    role: PeerRole::CrdtPeer,
                    token: String::new(),
                    version_vector: VersionVector::new(),
                },
            ),
            1_000,
        )
        .unwrap();
    }

    // Seed existing Lww, RgaList, and OrSet slots so all 3 rejected ops emit compensating records.
    let k_lww = StateKey::of("r3.lww");
    let k_rga = StateKey::of("r3.rga");
    const NS: u16 = 7;
    let mut admin_doc = SyncDoc::new(admin);
    let seed_lww = admin_doc.set_lww(k_lww, &100u64, 1_010).unwrap();
    let (_, seed_rga) = admin_doc.rga_push(k_rga, &"seed".to_owned()).unwrap();
    let (_, seed_orset) = admin_doc.orset_add_string(NS, "seed".into()).unwrap();
    room.handle_sync_frame(
        s_admin,
        SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: 1,
                delta: NvCrdtDelta::new(
                    admin,
                    admin_doc.version_vector().clone(),
                    vec![seed_lww, seed_rga, seed_orset],
                ),
            },
        ),
        1_020,
    )
    .unwrap();

    // User sends 3 rejected ops -> Room emits 3 compensating overrides (LwwSet, RgaDelete, OrSetRemove).
    let rejected_batch = vec![
        CrdtRecord::LwwSet {
            namespace: 0,
            entity_id: k_lww.raw(),
            field_id: 0,
            op_id: OpId::new(user, 1),
            timestamp: HlcTimestamp::new(1_100, 0, user.as_u64()),
            value: CrdtValue::U64(999),
        },
        CrdtRecord::RgaInsert {
            namespace: 0,
            list_id: k_rga.raw(),
            id: OpId::new(user, 2),
            after_id: None,
            value: CrdtValue::Utf8("nope".into()),
        },
        CrdtRecord::OrSetAddString {
            namespace: NS,
            key: "nope".into(),
            op_id: OpId::new(user, 3),
        },
    ];
    room.handle_sync_frame(
        s_user,
        SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: 1,
                delta: NvCrdtDelta::new(user, VersionVector::new(), rejected_batch),
            },
        ),
        1_110,
    )
    .unwrap();

    assert_eq!(
        room.doc().version_vector().get(server_peer),
        3,
        "server_peer causal frontier must equal emitted compensating record count"
    );

    // Subsequent `room.doc_mut().set_lww(...)` calls well past `max_out_of_order_gaps = 3`
    // must advance `server_peer` contiguously with zero out-of-order gaps or errors.
    for i in 1..=6u64 {
        room.doc_mut()
            .set_lww(k_lww, &(200 + i), 1_200 + i)
            .expect("server doc_mut write after compensating records must not stall");
    }
    assert_eq!(room.doc().version_vector().get(server_peer), 9);
    assert_eq!(room.doc().read_lww_u64(k_lww), Some(206));
}

#[test]
fn r3_p2_1_observe_ops_batch_two_pass_drain_before_insert_at_tracked_peer_cap() {
    // `MAX_TRACKED_OUT_OF_ORDER_PEERS` is 4,096; fill it with PeerId(2)..=PeerId(4097),
    // each holding a single gap at seq=2 on one shared LWW key.
    const MAX_PEERS: u64 = 4_096;
    let mut doc = SyncDoc::with_limits(PeerId::new(99_999), 64, 4);
    let key = StateKey::of("r3.p2_1.cap");
    for p in 2..=(MAX_PEERS + 1) {
        let peer = PeerId::new(p);
        doc.apply_record(
            &CrdtRecord::LwwSet {
                namespace: 0,
                entity_id: key.raw(),
                field_id: 0,
                op_id: OpId::new(peer, 2),
                timestamp: HlcTimestamp::new(1_000, 0, peer.as_u64()),
                value: CrdtValue::U64(p),
            },
            1_000,
        )
        .unwrap();
    }

    // Confirm we are strictly at `MAX_TRACKED_OUT_OF_ORDER_PEERS`: PeerId(1) seq=2 alone fails closed.
    let low_peer = PeerId::new(1);
    let high_peer = PeerId::new(MAX_PEERS + 1);
    let solo_low = CrdtRecord::LwwSet {
        namespace: 0,
        entity_id: key.raw(),
        field_id: 0,
        op_id: OpId::new(low_peer, 2),
        timestamp: HlcTimestamp::new(1_010, 0, low_peer.as_u64()),
        value: CrdtValue::U64(1),
    };
    assert!(matches!(
        doc.apply_record(&solo_low, 1_010),
        Err(SyncError::OutOfOrderGapLimitExceeded { .. })
    ));

    // One delta pairing lower `PeerId(1)` (new gap seq=2) with higher `PeerId(4097)` (fills gap
    // seq=1 and drains its slot) must succeed AND preserve `PeerId(1)`'s `{2}` gap!
    let paired_delta = NvCrdtDelta::new(
        low_peer,
        VersionVector::new(),
        vec![
            solo_low,
            CrdtRecord::LwwSet {
                namespace: 0,
                entity_id: key.raw(),
                field_id: 0,
                op_id: OpId::new(high_peer, 1),
                timestamp: HlcTimestamp::new(1_011, 0, high_peer.as_u64()),
                value: CrdtValue::U64(4_097),
            },
        ],
    );
    doc.apply_delta_with_frontier(&paired_delta, 1_020, false)
        .expect("draining higher peer in same batch must free slot for lower peer");
    assert_eq!(doc.version_vector().get(high_peer), 2);
    assert_eq!(doc.version_vector().get(low_peer), 0);

    // Delivering `PeerId(1)` seq=1 now must advance `version_vector[PeerId(1)]` directly to 2,
    // proving `PeerId(1)`'s seq=2 was inserted after `PeerId(4097)` drained (not silently dropped).
    doc.apply_record(
        &CrdtRecord::LwwSet {
            namespace: 0,
            entity_id: key.raw(),
            field_id: 0,
            op_id: OpId::new(low_peer, 1),
            timestamp: HlcTimestamp::new(1_025, 0, low_peer.as_u64()),
            value: CrdtValue::U64(10),
        },
        1_025,
    )
    .unwrap();
    assert_eq!(
        doc.version_vector().get(low_peer),
        2,
        "lower PeerId gap must have been recorded after higher PeerId drained"
    );
}
