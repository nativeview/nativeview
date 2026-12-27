use super::*;

// ============================================================================
// 1. Binary `NVSB` v1 codec round-trip & strict malformed rejection
// ============================================================================

#[test]
fn nvsb_codec_roundtrip_and_strict_rejections() {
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
    let resync_wire =
        encode_room_packet(RoomBrokerKind::ResyncRequest, 5, room_id, &[]).expect("empty resync");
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

    let valid = encode_room_packet(RoomBrokerKind::CrdtDelta, 7, room_id, b"hello").expect("valid");

    // Bad magic.
    let mut bad_magic = valid.clone();
    bad_magic[0] = b'X';
    assert_eq!(
        RoomBrokerPacketView::decode(&bad_magic),
        Err(RoomBrokerCodecError::Codec(CodecError::BadMagic))
    );

    // Bad version.
    for bad_ver in [0u8, ROOM_BROKER_VERSION - 1, ROOM_BROKER_VERSION + 1, 255] {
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
    for bad_kind in [0u8, 7, 99, 255] {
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
        encode_room_packet_into(RoomBrokerKind::CrdtDelta, 1, room_id, b"abc", &mut tiny_dst,),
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
    ).expect("create room");
    node2.create_default_room(
        RoomConfig::new(room_id)
            .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 2)),
    ).expect("create room");
    node3.create_default_room(
        RoomConfig::new(room_id)
            .with_server_peer_id(PeerId::new(RESERVED_SERVER_NODE_PEER_MIN + 3)),
    ).expect("create room");

    assert!(
        node1
            .attach_broker_with_node_id(0, Arc::clone(&broker) as Arc<dyn RoomBroker>)
            .is_err()
    );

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
        .open_ui_subscription(
            room_id,
            &nativeview_sync::Person::anonymous(),
            PresenceSubscription::MetaOnly,
            1_000,
        )
        .expect("meta_only ui sub");
    let mut ui_full = node3
        .open_ui_subscription(
            room_id,
            &nativeview_sync::Person::anonymous(),
            PresenceSubscription::Full,
            1_000,
        )
        .expect("full ui sub");

    let mut out = Vec::new();
    node1
        .mutate_room_doc(
            room_id,
            |doc| {
                Ok(vec![doc.set_lww(
                    TITLE_KEY.state_key(),
                    &"Shared Board".to_owned(),
                    1_000,
                )?])
            },
            &mut out,
        )
        .expect("node1 lww");
    assert_eq!(delta_packets.load(Ordering::Relaxed), 1);

    node2
        .mutate_room_doc(
            room_id,
            |doc| {
                Ok(vec![
                    doc.rga_push(ITEMS_KEY.state_key(), &"item-n2".to_owned())?
                        .1,
                ])
            },
            &mut out,
        )
        .expect("node2 rga");
    node3
        .mutate_room_doc(
            room_id,
            |doc| {
                Ok(vec![
                    doc.rga_push(ITEMS_KEY.state_key(), &"item-n3".to_owned())?
                        .1,
                ])
            },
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

    let d1 = node1
        .with_room_doc(room_id, |d| d.canonical_digest())
        .unwrap();
    let d2 = node2
        .with_room_doc(room_id, |d| d.canonical_digest())
        .unwrap();
    let d3 = node3
        .with_room_doc(room_id, |d| d.canonical_digest())
        .unwrap();
    assert_eq!(d1, d2);
    assert_eq!(d2, d3);

    for node in [&node1, &node2, &node3] {
        assert_eq!(
            node.with_room_doc(room_id, |d| d
                .read_lww_str(TITLE_KEY.state_key())
                .map(str::to_owned))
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
        assert!(
            !node
                .with_room_doc(room_id, |d| d
                    .read_orset_string(TAGS_NS)
                    .is_some_and(|s| s.contains(&"alpha".to_owned())))
                .unwrap()
        );
        assert!(
            node.with_room_doc(room_id, |d| d
                .read_orset_string(TAGS_NS)
                .is_some_and(|s| s.contains(&"beta".to_owned())))
                .unwrap()
        );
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

    let p_join = encode_presence_update(
        room_id,
        peer_a,
        1,
        Some((10.0, 20.0)),
        false,
        b"alice",
        2_010,
    );
    out.clear();
    node1
        .handle_presence_bytes(sid_a, &p_join, 2_010, &mut out)
        .expect("peer A presence join");
    // Who joined, the sessions hear before that, as frames of the document channel.
    let next = |ui: &mut nativeview_sync_server::UiRoomSubscription| loop {
        match ui.rx.try_recv() {
            Ok(RoomUiEvent::SyncDelta(_)) => {}
            other => break other,
        }
    };
    assert!(matches!(
        next(&mut ui_meta_only),
        Ok(RoomUiEvent::Presence(_))
    ));
    assert!(matches!(next(&mut ui_full), Ok(RoomUiEvent::Presence(_))));

    let p_move = encode_presence_update(
        room_id,
        peer_a,
        2,
        Some((99.0, 144.0)),
        false,
        b"alice",
        2_050,
    );
    out.clear();
    node1
        .handle_presence_bytes(sid_a, &p_move, 2_050, &mut out)
        .expect("peer A cursor move");
    assert!(ui_meta_only.rx.try_recv().is_err());
    assert!(matches!(
        ui_full.rx.try_recv(),
        Ok(RoomUiEvent::Presence(_))
    ));

    node2.drain_room_outbound(room_id, &mut out);
    out.clear();
    assert_eq!(
        node1.on_peer_disconnected(sid_a, 2_100, &mut out),
        Some(room_id)
    );
    assert!(
        node2
            .with_room_presence(room_id, |p| p.get(peer_a).is_none())
            .unwrap()
    );
    assert!(
        node3
            .with_room_presence(room_id, |p| p.get(peer_a).is_none())
            .unwrap()
    );
    let mut node2_out = Vec::new();
    node2.drain_room_outbound(room_id, &mut node2_out);
    assert!(node2_out.iter().any(
        |(sid, pkt)| *sid == sid_b && pkt.payload.get(1) == Some(&(PresenceOp::PeerLeft as u8))
    ));

    // Simulated partition + trigger_resync_all().
    broker.set_partitioned(true);
    node1
        .mutate_room_doc(
            room_id,
            |doc| {
                Ok(vec![doc.set_lww(
                    KEY_A.state_key(),
                    &"split-1".to_owned(),
                    3_000,
                )?])
            },
            &mut out,
        )
        .expect("split node1");
    node2
        .mutate_room_doc(
            room_id,
            |doc| {
                Ok(vec![doc.set_lww(
                    KEY_B.state_key(),
                    &"split-2".to_owned(),
                    3_000,
                )?])
            },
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
            |doc| {
                Ok(vec![doc.set_lww(
                    TITLE_KEY.state_key(),
                    &"After Detach".to_owned(),
                    4_000,
                )?])
            },
            &mut out,
        )
        .expect("post detach write");
    assert_eq!(
        node3
            .with_room_doc(room_id, |d| d
                .read_lww_str(TITLE_KEY.state_key())
                .map(str::to_owned))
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
