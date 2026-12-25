use super::*;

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
    let mut room = Room::new(
        RoomConfig::new(room_id).with_max_presence_bytes(8),
        &ManualSyncRandom::new(1),
    )
    .expect("room");
    let s1 = SessionId::new(1).unwrap();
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
                room_epoch: room.room_epoch(),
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
                rejected,
                reason: SyncRejectReason::InvalidSchema,
                ..
            } if rejected.id == OpId::new(p1, 2)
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
    let e_big =
        PresenceEntryRef::new(p1, 2, Some((3.0, 4.0)), false, b"too-long-meta-123").unwrap();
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
    assert_eq!(
        room.presence().active_count(),
        0,
        "multi-entry presence error must be atomic"
    );
}

#[test]
fn p1_4_client_ghost_cursors_stale_post_leave_assigned_peer_and_negotiated_meta_cap() {
    let room_id = RoomId::of("p1_4.client");
    let mut hub = MemorySyncHub::new(RoomConfig::new(room_id).with_max_presence_bytes(16));
    let sa = hub.add_client(SyncClient::with_peer_id(room_id, PeerId::new(1)));
    let sb = hub.add_client(SyncClient::with_peer_id(room_id, PeerId::new(2)));
    hub.pump_until_idle(1_000, 16).unwrap();

    // Negotiated `max_presence_bytes = 16` enforced on `SyncClient` / `PresenceThrottler`.
    assert!(
        hub.client_mut(sa)
            .unwrap()
            .set_presence_meta(&[0u8; 17])
            .is_err()
    );
    hub.client_mut(sa)
        .unwrap()
        .set_presence_meta(b"16-bytes-exact!!")
        .unwrap();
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
    let mut c = SyncClient::with_peer_id(room_id, PeerId::new(5));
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
    let n = th
        .poll_flush_into(room_id, p1, 1_000, &mut full)
        .unwrap()
        .unwrap();
    let v = nativeview_sync::PresenceFrameView::decode(&full[..n]).unwrap();
    assert_eq!(
        v.entries().next().unwrap().header.seq,
        1,
        "failed encode must not burn seq"
    );

    th.mark_leaving();
    let n_leave = th
        .poll_flush_into(room_id, p1, 1_010, &mut full)
        .unwrap()
        .unwrap();
    assert_eq!(
        nativeview_sync::PresenceFrameView::decode(&full[..n_leave])
            .unwrap()
            .header
            .op,
        PresenceOp::PeerLeft
    );
    assert!(
        th.poll_flush_into(room_id, p1, 10_000, &mut full)
            .unwrap()
            .is_none(),
        "leaving throttler must not emit idle heartbeats"
    );

    // P2-1: `PresenceTable::evict_slot` guards `session_to_slot` against removing a reused session.
    let mut table = PresenceTable::new(8, 15_000);
    let s1 = SessionId::new(1).unwrap();
    let e1 = PresenceEntryRef::new(PeerId::new(1), 1, Some((0.0, 0.0)), false, &[]).unwrap();
    let e2 = PresenceEntryRef::new(PeerId::new(2), 1, Some((1.0, 1.0)), false, &[]).unwrap();
    assert_eq!(
        table.ingest_update(Some(s1), e1, 100).unwrap(),
        PresenceIngestOutcome::Joined
    );
    assert_eq!(
        table.ingest_update(Some(s1), e2, 101).unwrap(),
        PresenceIngestOutcome::Joined
    );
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
            _doc: &nativeview_sync::SyncDoc,
            _record: &CrdtRecord,
            _people: &nativeview_sync::People,
        ) -> Result<(), (SyncRejectReason, &'static str)> {
            // 100 four-byte emoji = 400 bytes (> MAX_REJECT_DETAIL_BYTES = 256).
            Err((
                SyncRejectReason::Unauthorized,
                "🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥🚀🔥",
            ))
        }
    }
    let mut room = Room::with_policy(
        RoomConfig::new(room_id),
        LongDetailPolicy,
        &ManualSyncRandom::new(1),
    )
    .expect("room");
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
    let mut doc = SyncDoc::new(p1);
    let rec = doc.set_lww(StateKey::of("x"), &1u64, 1_010).unwrap();
    room.handle_sync_frame(
        s1,
        SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: room.room_epoch(),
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
        .find_map(
            |p| match SyncFrame::decode(&p.payload, 1024 * 1024).unwrap().body {
                SyncBody::SyncReject { detail, .. } => Some(detail),
                _ => None,
            },
        )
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
    assert_eq!(
        wf_ref.header.channel,
        nativeview_wire_core::NvWireChannel::Presence
    );
    assert_eq!(
        wf_ref.header.kind,
        nativeview_wire_core::NvWireKind::Presence
    );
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
    assert!(
        validate_cbor_slice(
            &[0x9a, over_col[0], over_col[1], over_col[2], over_col[3]],
            64
        )
        .is_err()
    );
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
        RoomConfig::new(room_id)
            .with_max_presence_bytes(64)
            .max_presence_bytes,
        64
    );
    assert_eq!(
        SyncClient::with_peer_id(room_id, p1).status(),
        RoomStatus::Offline
    );
}
