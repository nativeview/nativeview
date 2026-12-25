use super::*;

#[test]
fn r3_p0_1_server_validated_compensating_ops_advance_server_vv_and_doc_mut() {
    struct RejectBlockedUser {
        blocked: PeerId,
    }
    impl RoomPolicy for RejectBlockedUser {
        fn validate_record(
            &self,
            principal: &PeerPrincipal,
            _doc: &nativeview_sync::SyncDoc,
            _record: &CrdtRecord,
            _people: &nativeview_sync::People,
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
    let mut room = Room::with_policy(
        cfg,
        RejectBlockedUser { blocked: user },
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
                room_epoch: room.room_epoch(),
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
                room_epoch: room.room_epoch(),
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
