//! Comprehensive unit, security, backpressure, adversarial wire fuzzing, and randomized
//! multi-peer convergence property tests for `nativeview-sync`.

use nativeview_sync::text::IdSpan;
use nativeview_sync::{
    AuthorityMode, CborSync, CrdtRecord, CrdtValue, HlcTimestamp, MAX_PRESENCE_ENTRIES,
    MAX_PRESENCE_FRAME_BYTES, MAX_PRESENCE_PAYLOAD_BYTES, ManualSyncRandom, MemorySyncHub,
    NetworkFaults, OpId, OutboundChannel, PRESENCE_FLAG_HAS_CURSOR, PRESENCE_FLAG_HAS_META,
    PRESENCE_SINGLE_UPDATE_BUF_LEN, PeerId, PeerPrincipal, PeerRole, Person, PresenceEntryHeader,
    PresenceEntryRef, PresenceFrameHeader, PresenceFrameView, PresenceIngestOutcome, PresenceOp,
    PresenceTable, PresenceThrottler, PresenceTickScratch, Room, RoomConfig, RoomId, RoomPolicy,
    RoomStatus, SessionId, StateKey, SyncBody, SyncClient, SyncDoc, SyncError, SyncFrame,
    SyncKeyScope, SyncRejectReason, SyncValue, VersionVector, decode_cbor_bounded,
    encode_presence_frame_into, encode_single_presence_into, impl_sync_value_cbor, seq_is_newer,
    validate_cbor_slice,
};

#[derive(Debug, Clone, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct DocBlock {
    #[n(0)]
    heading: String,
    #[n(1)]
    votes: u32,
}

impl_sync_value_cbor!(DocBlock);

#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn range(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }
}

#[test]
fn handles_and_sync_value_primitives_and_cbor_roundtrip() {
    assert_eq!(RoomId::of("alpha"), RoomId::of("alpha"));
    assert_ne!(RoomId::of("alpha"), RoomId::of("beta"));
    assert_eq!(SessionId::new(0), None);
    let sid = SessionId::new(7).expect("non-zero session");
    let sid_bytes = nativeview_codec::NvEncode::encode_to_vec(&sid).expect("encode sid");
    assert_eq!(
        <SessionId as nativeview_codec::NvDecode>::decode_exact(&sid_bytes).expect("decode sid"),
        sid
    );
    assert!(<SessionId as nativeview_codec::NvDecode>::decode_exact(&0u32.to_le_bytes()).is_err());

    let k = StateKey::of("doc.title");
    assert_eq!(StateKey::scoped(0, k.raw(), 0), k);
    assert_ne!(StateKey::scoped(1, k.raw(), 0), k);
    let scope: SyncKeyScope<String> = SyncKeyScope::of("doc.block");
    assert_ne!(
        scope.at(OpId::new(PeerId::new(1), 1)),
        scope.at(OpId::new(PeerId::new(1), 2))
    );

    // Primitives map directly to CrdtValue variants (including canonical -0.0 and NaN floats).
    assert_eq!(true.to_crdt_value().unwrap(), CrdtValue::Bool(true));
    assert_eq!(42u32.to_crdt_value().unwrap(), CrdtValue::U32(42));
    assert_eq!((-9i64).to_crdt_value().unwrap(), CrdtValue::I64(-9));
    assert_eq!(
        (-0.0f32).to_crdt_value().unwrap(),
        (0.0f32).to_crdt_value().unwrap()
    );
    assert_eq!(
        f64::NAN.to_crdt_value().unwrap(),
        (-f64::NAN).to_crdt_value().unwrap()
    );

    // User struct via CBOR into SyncDoc with Shared<T> cache invalidation on write.
    let mut doc = SyncDoc::new(PeerId::new(1));
    let bk = StateKey::of("doc.block.0");
    let b1 = DocBlock {
        heading: "Intro".into(),
        votes: 3,
    };
    doc.set_lww(bk, &b1, 100).unwrap();
    let r1 = doc.read_lww_typed::<DocBlock>(bk).unwrap().unwrap();
    let r2 = doc.read_lww_typed::<DocBlock>(bk).unwrap().unwrap();
    assert_eq!(&*r1, &b1);
    assert!(
        std::sync::Arc::ptr_eq(&r1, &r2),
        "cached Shared<T> must reuse same allocation"
    );

    let b2 = DocBlock {
        heading: "Updated".into(),
        votes: 9,
    };
    doc.set_lww(bk, &CborSync(b2.clone()), 200).unwrap();
    let r3 = doc.read_lww_typed::<DocBlock>(bk).unwrap().unwrap();
    assert_eq!(&*r3, &b2);

    // Adversarial deeply-nested CBOR (> 64 depth) must be rejected cleanly before decode.
    let deep_arrays = vec![0x81u8; 80]; // 80 nested 1-element arrays
    assert!(validate_cbor_slice(&deep_arrays, 1024).is_err());
    assert!(decode_cbor_bounded::<DocBlock>(&deep_arrays, 1024).is_err());
    assert!(validate_cbor_slice(&[], 1024).is_err());
}

#[test]
fn randomized_multi_peer_convergence_with_drop_reorder_duplicate_partition_heal() {
    let room_id = RoomId::of("prop.multi.peer");
    let lww_keys = [
        StateKey::of("title"),
        StateKey::of("status"),
        StateKey::of("score"),
    ];
    let rga_key = StateKey::of("blocks");
    let counter_key = StateKey::of("likes");
    const ORSET_NS: u16 = 7;

    let mut rng = Rng::new(0xA1B2_C3D4_E5F6_0708);

    for round in 0..8u64 {
        let mut hub = MemorySyncHub::with_policy(
            RoomConfig::new(room_id),
            nativeview_sync::AllowAllPolicy,
            0x1234_5678_0000 + round,
        );
        let sids: Vec<SessionId> = (1..=5u64)
            .map(|p| hub.add_client(SyncClient::with_peer_id(room_id, PeerId::new(p))))
            .collect();

        // Initial clean join handshake.
        let mut now_ms = 10_000 + round * 1_000;
        hub.pump_until_idle(now_ms, 16).unwrap();
        for &sid in &sids {
            assert_eq!(hub.client(sid).unwrap().status(), RoomStatus::Connected);
        }

        // Enable drops, duplicates, and reordering mid-session!
        hub.set_faults(NetworkFaults {
            drop_sync_percent: 25,
            duplicate_sync_percent: 30,
            reorder_sync: true,
            drop_datagram_percent: 40,
        });

        // Partition peer 4 offline while others edit concurrently.
        hub.partition(sids[3]);

        for step in 0..36u64 {
            now_ms += 17;
            let p_idx = rng.range(sids.len());
            let sid = sids[p_idx];
            let client = hub.client_mut(sid).unwrap();
            match rng.range(6) {
                0 => {
                    let k = lww_keys[rng.range(lww_keys.len())];
                    client
                        .set_lww(k, &format!("r{round}-p{p_idx}-s{step}"), now_ms)
                        .unwrap();
                }
                1 => {
                    let _ = client.rga_push(rga_key, &(step as u32)).unwrap();
                }
                2 => {
                    let vis_id = client
                        .doc()
                        .read_rga_visible_ids(rga_key)
                        .and_then(|s| (!s.is_empty()).then(|| s[rng.range(s.len())]));
                    if let Some(target) = vis_id {
                        let _ = client.rga_delete(rga_key, target).unwrap();
                    } else {
                        let _ = client.rga_push(rga_key, &(step as u32)).unwrap();
                    }
                }
                3 => {
                    if rng.range(2) == 0 {
                        let _ = client
                            .pn_increment(counter_key, (rng.next_u64() % 5) + 1)
                            .unwrap();
                    } else {
                        let _ = client
                            .pn_decrement(counter_key, (rng.next_u64() % 3) + 1)
                            .unwrap();
                    }
                }
                4 => {
                    let elem = rng.next_u64() % 6;
                    if rng.range(2) == 0 {
                        let _ = client.orset_add_u64(ORSET_NS, elem).unwrap();
                    } else {
                        client.orset_remove_u64(ORSET_NS, elem).unwrap();
                    }
                }
                _ => {
                    let tag = format!("tag-{}", rng.range(5));
                    if rng.range(2) == 0 {
                        let _ = client.orset_add_string(ORSET_NS, tag).unwrap();
                    } else {
                        client.orset_remove_string(ORSET_NS, &tag).unwrap();
                    }
                }
            }

            if step % 6 == 0 {
                hub.pump_until_idle(now_ms, 8).unwrap();
            }
        }

        // Heal network faults + reconnect partitioned peer 4 + run anti-entropy digest exchange.
        hub.set_faults(NetworkFaults::default());
        hub.heal(sids[3]);
        hub.pump_until_idle(now_ms + 50, 32).unwrap();
        hub.trigger_anti_entropy();
        hub.pump_until_idle(now_ms + 100, 32).unwrap();

        let room_digest = hub.room().doc().canonical_digest();
        for &sid in &sids {
            let client = hub.client(sid).unwrap();
            assert_eq!(
                client.doc().canonical_digest(),
                room_digest,
                "peer {:?} failed to converge with room in round {round}",
                client.peer_id()
            );
            assert_eq!(
                client.doc().read_rga_visible_ids(rga_key),
                hub.room().doc().read_rga_visible_ids(rga_key)
            );
            assert_eq!(
                client.doc().read_pn_counter(counter_key),
                hub.room().doc().read_pn_counter(counter_key)
            );
            assert_eq!(
                client.doc().read_orset_u64(ORSET_NS),
                hub.room().doc().read_orset_u64(ORSET_NS)
            );
            assert_eq!(
                client.doc().read_orset_string(ORSET_NS),
                hub.room().doc().read_orset_string(ORSET_NS)
            );
        }
    }
}

#[test]
fn security_peer_spoofing_and_hlc_clock_drift_rejected_atomically() {
    let room_id = RoomId::of("sec.room");
    let mut room = Room::new(
        RoomConfig::new(room_id).with_max_clock_drift_ms(60_000),
        &ManualSyncRandom::new(1),
    )
    .expect("room");
    let s1 = SessionId::new(1).unwrap();
    let p1 = PeerId::new(10);
    let p2 = PeerId::new(20);
    let key = StateKey::of("secret.field");

    // Admit peer 10.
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
        10_000,
    )
    .unwrap();
    let mut out = Vec::new();
    room.drain_peer_outbound(s1, &mut out);

    // Seed an initial legitimate value.
    let mut legit_doc = SyncDoc::new(p1);
    let legit_rec = legit_doc.set_lww(key, &"legit".to_owned(), 10_000).unwrap();
    room.handle_sync_frame(
        s1,
        SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: room.room_epoch(),
                delta: nativeview_sync::NvCrdtDelta::new(
                    p1,
                    legit_doc.version_vector().clone(),
                    vec![legit_rec],
                ),
            },
        ),
        10_000,
    )
    .unwrap();
    let before_digest = room.doc().canonical_digest();

    // 1. Spoofed `delta.sender` must fail with zero state mutation.
    let spoof_sender = SyncFrame::new(
        room_id,
        SyncBody::SyncDelta {
            room_epoch: room.room_epoch(),
            delta: nativeview_sync::NvCrdtDelta::new(
                p2,
                VersionVector::new(),
                vec![CrdtRecord::LwwSet {
                    namespace: 0,
                    entity_id: key.raw(),
                    field_id: 0,
                    op_id: OpId::new(p1, 2),
                    timestamp: HlcTimestamp::new(10_500, 0, p1.as_u64()),
                    value: CrdtValue::Utf8("evil".into()),
                }],
            ),
        },
    );
    assert!(matches!(
        room.handle_sync_frame(s1, spoof_sender, 10_500),
        Err(SyncError::PeerSpoofing { .. })
    ));
    assert_eq!(room.doc().canonical_digest(), before_digest);

    // 2. Spoofed `op_id.peer` inside a mixed batch must reject ENTIRE batch atomically.
    let spoof_op = SyncFrame::new(
        room_id,
        SyncBody::SyncDelta {
            room_epoch: room.room_epoch(),
            delta: nativeview_sync::NvCrdtDelta::new(
                p1,
                VersionVector::new(),
                vec![
                    CrdtRecord::LwwSet {
                        namespace: 0,
                        entity_id: key.raw(),
                        field_id: 0,
                        op_id: OpId::new(p1, 3),
                        timestamp: HlcTimestamp::new(10_600, 0, p1.as_u64()),
                        value: CrdtValue::Utf8("would-partial-apply".into()),
                    },
                    CrdtRecord::LwwSet {
                        namespace: 0,
                        entity_id: StateKey::of("other").raw(),
                        field_id: 0,
                        op_id: OpId::new(p2, 1),
                        timestamp: HlcTimestamp::new(10_600, 0, p1.as_u64()),
                        value: CrdtValue::U64(99),
                    },
                ],
            ),
        },
    );
    assert!(matches!(
        room.handle_sync_frame(s1, spoof_op, 10_600),
        Err(SyncError::PeerSpoofing { .. })
    ));
    assert_eq!(room.doc().canonical_digest(), before_digest);

    // 3. Spoofed `timestamp.peer_id`.
    let spoof_ts_peer = SyncFrame::new(
        room_id,
        SyncBody::SyncDelta {
            room_epoch: room.room_epoch(),
            delta: nativeview_sync::NvCrdtDelta::new(
                p1,
                VersionVector::new(),
                vec![CrdtRecord::LwwSet {
                    namespace: 0,
                    entity_id: key.raw(),
                    field_id: 0,
                    op_id: OpId::new(p1, 4),
                    timestamp: HlcTimestamp::new(10_600, 0, p2.as_u64()),
                    value: CrdtValue::Utf8("spoof-ts".into()),
                }],
            ),
        },
    );
    assert!(matches!(
        room.handle_sync_frame(s1, spoof_ts_peer, 10_600),
        Err(SyncError::PeerSpoofing { .. })
    ));
    assert_eq!(room.doc().canonical_digest(), before_digest);

    // 4. Future HLC clock drift > 60_000 ms rejected; exact boundary == 60_000 ms accepted.
    let too_far = SyncFrame::new(
        room_id,
        SyncBody::SyncDelta {
            room_epoch: room.room_epoch(),
            delta: nativeview_sync::NvCrdtDelta::new(
                p1,
                VersionVector::new(),
                vec![CrdtRecord::LwwSet {
                    namespace: 0,
                    entity_id: key.raw(),
                    field_id: 0,
                    op_id: OpId::new(p1, 5),
                    timestamp: HlcTimestamp::new(10_000 + 60_001, 0, p1.as_u64()),
                    value: CrdtValue::Utf8("future-poison".into()),
                }],
            ),
        },
    );
    let mut out = Vec::new();
    room.drain_peer_outbound(s1, &mut out);
    out.clear();
    room.handle_sync_frame(s1, too_far, 10_000).unwrap();
    room.drain_peer_outbound(s1, &mut out);
    let refused = out.iter().any(|packet| {
        matches!(
            SyncFrame::decode(&packet.payload, 1024 * 1024).unwrap().body,
            SyncBody::SyncReject {
                rejected,
                reason: SyncRejectReason::ClockDriftExceeded,
                ..
            } if rejected.id == OpId::new(p1, 5)
        )
    });
    assert!(refused, "a clock too far ahead refuses the record");
    assert_eq!(room.doc().canonical_digest(), before_digest);

    let at_boundary = SyncFrame::new(
        room_id,
        SyncBody::SyncDelta {
            room_epoch: room.room_epoch(),
            delta: nativeview_sync::NvCrdtDelta::new(
                p1,
                VersionVector::new(),
                vec![CrdtRecord::LwwSet {
                    namespace: 0,
                    entity_id: key.raw(),
                    field_id: 0,
                    op_id: OpId::new(p1, 6),
                    timestamp: HlcTimestamp::new(10_000 + 60_000, 0, p1.as_u64()),
                    value: CrdtValue::Utf8("boundary-ok".into()),
                }],
            ),
        },
    );
    room.handle_sync_frame(s1, at_boundary, 10_000).unwrap();
    assert_eq!(room.doc().read_lww_str(key), Some("boundary-ok"));

    // 5. Spoofed PresenceFrame peer_id rejected.
    let mut pbuf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let bad_entry = PresenceEntryRef::new(p2, 1, Some((1.0, 2.0)), false, b"hi").unwrap();
    let n = encode_single_presence_into(room_id, PresenceOp::Update, 10_000, bad_entry, &mut pbuf)
        .unwrap();
    assert!(matches!(
        room.handle_presence_bytes(s1, &pbuf[..n], 10_000),
        Err(SyncError::PeerSpoofing { .. })
    ));
    assert_eq!(room.presence().active_count(), 0);
}

#[test]
fn server_validated_mode_emits_reject_and_monotone_compensating_crdt_convergence() {
    struct StrictPolicy {
        locked_key: StateKey,
        admin_peer: PeerId,
    }

    impl RoomPolicy for StrictPolicy {
        fn authorize(
            &self,
            _room_id: RoomId,
            person: &Person,
            _peer_id: PeerId,
            requested: PeerRole,
        ) -> Result<PeerRole, SyncRejectReason> {
            if person.id().as_str() == "banned" {
                Err(SyncRejectReason::Unauthorized)
            } else {
                Ok(requested)
            }
        }

        fn validate_record(
            &self,
            principal: &PeerPrincipal,
            _doc: &nativeview_sync::SyncDoc,
            record: &CrdtRecord,
            _people: &nativeview_sync::People,
        ) -> Result<(), (SyncRejectReason, &'static str)> {
            match record {
                CrdtRecord::LwwSet { entity_id, .. }
                    if *entity_id == self.locked_key.raw()
                        && principal.peer_id != self.admin_peer =>
                {
                    Err((
                        SyncRejectReason::Unauthorized,
                        "only admin may edit locked key",
                    ))
                }
                CrdtRecord::RgaInsert {
                    value: CrdtValue::Utf8(s),
                    ..
                } if s.contains("FORBIDDEN") => {
                    Err((SyncRejectReason::ConflictRejected, "forbidden block text"))
                }
                CrdtRecord::OrSetAddString { key, .. } if key == "admin-badge" => Err((
                    SyncRejectReason::Unauthorized,
                    "cannot self-assign admin badge",
                )),
                _ => Ok(()),
            }
        }
    }

    let room_id = RoomId::of("validated.room");
    let locked = StateKey::of("locked.title");
    let list_key = StateKey::of("chat.list");
    let admin_peer = PeerId::new(1);
    let user_peer = PeerId::new(2);

    let policy = StrictPolicy {
        locked_key: locked,
        admin_peer,
    };
    let mut hub = MemorySyncHub::with_policy(
        RoomConfig::new(room_id).with_authority_mode(AuthorityMode::ServerValidated),
        policy,
        99,
    );

    let s_admin = hub.add_client(SyncClient::with_peer_id(room_id, admin_peer));
    let s_user = hub.add_client(SyncClient::with_peer_id(room_id, user_peer));
    let banned = Person::new("banned", "Mallory").unwrap();
    let s_banned = hub.add_client_of(banned, SyncClient::with_peer_id(room_id, PeerId::new(99)));
    hub.pump_until_idle(1_000, 16).unwrap();

    // Banned peer was rejected and never admitted.
    assert_eq!(hub.room().peer_count(), 2);
    assert_eq!(hub.client(s_banned).unwrap().status(), RoomStatus::Refused);
    assert_eq!(
        hub.client(s_banned).unwrap().rejections()[0].reason,
        SyncRejectReason::Unauthorized
    );

    // Admin sets authoritative value on `locked`.
    hub.client_mut(s_admin)
        .unwrap()
        .set_lww(locked, &"Authoritative".to_owned(), 1_100)
        .unwrap();
    hub.pump_until_idle(1_150, 16).unwrap();
    assert_eq!(
        hub.client(s_user).unwrap().doc().read_lww_str(locked),
        Some("Authoritative")
    );

    // Non-admin user optimistically mutates locked key, inserts forbidden RGA block, and adds forbidden OrSet badge.
    {
        let u = hub.client_mut(s_user).unwrap();
        u.set_lww(locked, &"Hacked".to_owned(), 1_200).unwrap();
        let _ = u
            .rga_push(list_key, &"FORBIDDEN payload".to_owned())
            .unwrap();
        let _ = u.orset_add_string(3, "admin-badge".into()).unwrap();
        // Locally, user saw its optimistic state before server reply.
        assert_eq!(u.doc().read_lww_str(locked), Some("Hacked"));
    }

    hub.pump_until_idle(1_250, 16).unwrap();

    // Server rejected all 3 ops and emitted monotone compensating CRDT records so user & admin
    // converge back to authoritative server truth via normal CRDT merge!
    let u = hub.client(s_user).unwrap();
    assert_eq!(u.rejections().len(), 3);
    assert_eq!(u.doc().read_lww_str(locked), Some("Authoritative"));
    assert_eq!(u.doc().read_rga_visible_ids(list_key).unwrap().len(), 0);
    assert!(
        !u.doc()
            .read_orset_string(3)
            .unwrap()
            .contains(&"admin-badge".to_owned())
    );
    assert_eq!(
        u.doc().canonical_digest(),
        hub.room().doc().canonical_digest()
    );
    assert_eq!(
        hub.client(s_admin).unwrap().doc().canonical_digest(),
        hub.room().doc().canonical_digest()
    );
}

#[test]
fn presence_rfc1982_seq_wrap_ttl_sweep_and_reliable_disconnect_peer_left() {
    // RFC 1982 wrapping serial comparison across u32::MAX -> 0 boundary.
    assert!(seq_is_newer(2, 1));
    assert!(!seq_is_newer(1, 1));
    assert!(!seq_is_newer(1, 2));
    assert!(seq_is_newer(0, u32::MAX));
    assert!(seq_is_newer(5, u32::MAX - 2));
    assert!(!seq_is_newer(u32::MAX, 0));

    let room_id = RoomId::of("presence.lifecycle");
    let mut table = PresenceTable::new(16, 15_000);
    let p1 = PeerId::new(1);
    let s1 = SessionId::new(1).unwrap();

    // Initial update at u32::MAX - 1.
    let e0 = PresenceEntryRef::new(p1, u32::MAX - 1, Some((10.0, 20.0)), false, b"a").unwrap();
    assert_eq!(
        table.ingest_update(Some(s1), e0, 1_000).unwrap(),
        PresenceIngestOutcome::Joined
    );
    // Out-of-order stale seq (u32::MAX - 5) rejected.
    let e_stale = PresenceEntryRef::new(p1, u32::MAX - 5, Some((99.0, 99.0)), false, b"b").unwrap();
    assert_eq!(
        table.ingest_update(Some(s1), e_stale, 1_010).unwrap(),
        PresenceIngestOutcome::StaleIgnored
    );
    assert_eq!(table.get(p1).unwrap().0.cursor(), Some((10.0, 20.0)));

    // Wrap-around newer seq (0) accepted.
    let e_wrap = PresenceEntryRef::new(p1, 0, Some((30.0, 40.0)), false, b"a").unwrap();
    assert_eq!(
        table.ingest_update(Some(s1), e_wrap, 1_050).unwrap(),
        PresenceIngestOutcome::Updated {
            meta_changed: false,
            cursor_changed: true,
        }
    );

    // Oversized > 256 B metadata rejected.
    assert!(
        PresenceEntryRef::new(p1, 1, None, false, &[0u8; MAX_PRESENCE_PAYLOAD_BYTES + 1]).is_err()
    );

    // TTL expiration sweep: alive at 1_050 + 15_000, expired at 1_050 + 15_001.
    let mut expired = Vec::new();
    assert_eq!(table.sweep_expired(16_050, &mut expired), 0);
    assert_eq!(table.sweep_expired(16_051, &mut expired), 1);
    assert_eq!(expired, vec![p1]);
    assert_eq!(table.active_count(), 0);

    // Idle heartbeat keeps peer alive on PresenceThrottler every 5_000 ms.
    let mut th = PresenceThrottler::default();
    let mut buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    th.set_cursor(5.0, 6.0);
    assert!(
        th.poll_flush_into(room_id, p1, 1_000, &mut buf)
            .unwrap()
            .is_some()
    );
    assert!(
        th.poll_flush_into(room_id, p1, 5_999, &mut buf)
            .unwrap()
            .is_none()
    );
    assert!(
        th.poll_flush_into(room_id, p1, 6_000, &mut buf)
            .unwrap()
            .is_some()
    );

    // Disconnect cleanup over MemorySyncHub: even with 100% datagram loss, reliable PeerLeft
    // evicts the disconnected peer so zero ghost cursors remain!
    let mut hub = MemorySyncHub::new(RoomConfig::new(room_id));
    let sa = hub.add_client(SyncClient::with_peer_id(room_id, PeerId::new(1)));
    let sb = hub.add_client(SyncClient::with_peer_id(room_id, PeerId::new(2)));
    hub.pump_until_idle(1_000, 16).unwrap();

    hub.client_mut(sa).unwrap().set_cursor(120.0, 240.0);
    hub.tick_presence(1_050).unwrap();
    assert_eq!(hub.client(sb).unwrap().presence().active_count(), 1);
    assert_eq!(
        hub.client(sb)
            .unwrap()
            .presence()
            .get(PeerId::new(1))
            .unwrap()
            .0
            .cursor(),
        Some((120.0, 240.0))
    );

    // Drop 100% of unreliable datagrams and abruptly disconnect peer A.
    hub.set_faults(NetworkFaults {
        drop_datagram_percent: 100,
        ..NetworkFaults::default()
    });
    let _ = hub.disconnect_client(sa, 1_100);
    hub.pump_until_idle(1_110, 8).unwrap();
    assert_eq!(hub.room().presence().active_count(), 0);
    assert_eq!(
        hub.client(sb).unwrap().presence().active_count(),
        0,
        "reliable PeerLeft must clear ghost cursor even under 100% datagram loss"
    );
}

#[test]
fn bounded_outbox_backpressure_recovers_via_sync_digest_anti_entropy() {
    let room_id = RoomId::of("backpressure.room");
    let mut room = Room::new(
        RoomConfig::new(room_id).with_outbox_cap(4),
        &ManualSyncRandom::new(1),
    )
    .expect("room");

    let s_fast = SessionId::new(1).unwrap();
    let s_slow = SessionId::new(2).unwrap();
    let mut c_fast = SyncClient::with_peer_id(room_id, PeerId::new(1));
    let mut c_slow = SyncClient::with_peer_id(room_id, PeerId::new(2));
    c_fast.connect();
    c_slow.connect();

    // Complete initial join for both peers.
    room.handle_sync_frame(s_fast, c_fast.pop_sync_outbound().unwrap(), 1_000)
        .unwrap();
    room.handle_sync_frame(s_slow, c_slow.pop_sync_outbound().unwrap(), 1_000)
        .unwrap();
    let mut out = Vec::new();
    room.drain_peer_outbound(s_fast, &mut out);
    for pkt in out.drain(..) {
        c_fast
            .handle_sync_frame(
                SyncFrame::decode(&pkt.payload, 16 * 1024 * 1024).unwrap(),
                1_000,
            )
            .unwrap();
    }
    room.drain_peer_outbound(s_slow, &mut out);
    for pkt in out.drain(..) {
        c_slow
            .handle_sync_frame(
                SyncFrame::decode(&pkt.payload, 16 * 1024 * 1024).unwrap(),
                1_000,
            )
            .unwrap();
    }

    // Fast peer pushes 32 distinct updates while slow peer never drains its outbox.
    for i in 1..=32u64 {
        let k_i = StateKey::scoped(1, i, 0);
        let rec = c_fast.doc_mut().set_lww(k_i, &i, 2_000 + i).unwrap();
        let delta = nativeview_sync::NvCrdtDelta::new(
            PeerId::new(1),
            c_fast.doc().version_vector().clone(),
            vec![rec],
        );
        room.handle_sync_frame(
            s_fast,
            SyncFrame::new(
                room_id,
                SyncBody::SyncDelta {
                    room_epoch: room.room_epoch(),
                    delta,
                },
            ),
            2_000 + i,
        )
        .unwrap();
        let _ = room.drain_peer_outbound(s_fast, &mut out);
        out.clear();
        assert!(
            room.peer_outbox_len(s_slow) <= 4,
            "stalled peer outbox must stay strictly <= cap (4)"
        );
    }
    assert!(room.peer_dropped_deltas(s_slow) >= 20);

    // Slow peer drains: receives queued frames + automatic SyncDigest -> sends its digest -> catches up!
    for round in 0..4 {
        out.clear();
        room.drain_peer_outbound(s_slow, &mut out);
        for pkt in out.drain(..) {
            if pkt.channel == OutboundChannel::ReliableSync {
                c_slow
                    .handle_sync_frame(
                        SyncFrame::decode(&pkt.payload, 16 * 1024 * 1024).unwrap(),
                        3_000 + round,
                    )
                    .unwrap();
            }
        }
        while let Some(frame) = c_slow.pop_sync_outbound() {
            room.handle_sync_frame(s_slow, frame, 3_000 + round)
                .unwrap();
        }
    }

    assert_eq!(
        c_slow.doc().canonical_digest(),
        room.doc().canonical_digest(),
        "stalled peer must recover 100% of dropped state via automatic SyncDigest anti-entropy"
    );
}

#[test]
fn adversarial_sync_frame_and_presence_frame_wire_fuzzing() {
    let room_id = RoomId::of("fuzz.room");
    let mut vv = VersionVector::new();
    vv.set_max(PeerId::new(1), 5);
    let mut doc = SyncDoc::new(PeerId::new(1));
    let rec = doc
        .set_lww(StateKey::of("f"), &"hello".to_owned(), 5_000)
        .unwrap();

    let frames = vec![
        SyncFrame::new(
            room_id,
            SyncBody::JoinRoom {
                last_seq: 0,
                room_epoch: 0,
                accept_less: false,
                peer_id: PeerId::new(1),
                role: PeerRole::CrdtPeer,
                version_vector: vv.clone(),
            },
        ),
        SyncFrame::new(
            room_id,
            SyncBody::JoinAck {
                role: nativeview_sync::PeerRole::CrdtPeer,
                authority_mode: AuthorityMode::ServerValidated,
                presence_hz: 30,
                max_presence_bytes: 256,
                room_epoch: 2,
                seen: 7,
                acked: 5,
                behind: vec![(PeerId::new(4), 9)],
                takes_over: true,
            },
        ),
        SyncFrame::new(
            room_id,
            SyncBody::LeaveRoom {
                peer_id: PeerId::new(1),
            },
        ),
        SyncFrame::new(
            room_id,
            SyncBody::SyncDigest {
                sender: PeerId::new(1),
                room_epoch: 2,
                version_vector: vv.clone(),
                people: 0,
            },
        ),
        SyncFrame::new(
            room_id,
            SyncBody::SyncDelta {
                room_epoch: 2,
                delta: nativeview_sync::NvCrdtDelta::new(PeerId::new(1), vv, vec![rec]),
            },
        ),
        SyncFrame::new(
            room_id,
            SyncBody::SyncAck {
                peer_id: PeerId::new(1),
                acked_seq: 99,
            },
        ),
        SyncFrame::new(
            room_id,
            SyncBody::SyncReject {
                rejected: IdSpan::new(OpId::new(PeerId::new(1), 7), 3),
                reason: SyncRejectReason::ClockDriftExceeded,
                detail: "skew".into(),
            },
        ),
    ];

    for frame in &frames {
        let encoded = frame.encode().unwrap();
        let decoded = SyncFrame::decode(&encoded, 1024 * 1024).unwrap();
        assert_eq!(&decoded, frame);

        // Wire envelope round-trip (`NvWireFrame`).
        let wire = frame.to_wire_frame(1).unwrap();
        let wire_bytes = wire.encode().unwrap();
        let wire_ref =
            nativeview_wire_core::NvWireFrameRef::decode(&wire_bytes, 1024 * 1024).unwrap();
        assert_eq!(
            SyncFrame::from_wire_frame(wire_ref, 1024 * 1024).unwrap(),
            *frame
        );

        let hdr = SyncFrame::decode_header(&encoded).unwrap();
        assert_eq!(hdr.room_id, room_id);

        // Every truncation length must fail cleanly.
        for cut in 0..encoded.len() {
            assert!(
                SyncFrame::decode(&encoded[..cut], 1024 * 1024).is_err(),
                "SyncFrame {:?} truncated at {cut} must fail",
                hdr.op
            );
        }
        // Trailing garbage byte must fail (`ByteReader::finish()`).
        let mut trailing = encoded.clone();
        trailing.push(0xAA);
        assert!(SyncFrame::decode(&trailing, 1024 * 1024).is_err());

        // Header version/op/flag corruption must fail.
        let mut bad_ver = encoded.clone();
        bad_ver[0] = 99;
        let read = SyncFrame::decode(&bad_ver, 1024 * 1024);
        if let SyncBody::SyncReject { .. } = frame.body {
            // The only frame every version can read: it says why nothing else is.
            assert_eq!(read.as_ref(), Ok(frame));
        } else {
            assert!(matches!(read, Err(SyncError::UnsupportedVersion(99))));
        }
        let mut bad_flags = encoded.clone();
        bad_flags[2] = 0x80;
        assert!(matches!(
            SyncFrame::decode(&bad_flags, 1024 * 1024),
            Err(SyncError::UnknownFlags(_))
        ));
    }

    // PresenceFrame round-trip + every truncation + MTU cap + meta_len > 256 + bad flags.
    let mut pbuf = [0u8; MAX_PRESENCE_FRAME_BYTES];
    let entry =
        PresenceEntryRef::new(PeerId::new(42), 7, Some((12.5, -3.25)), false, b"abc").unwrap();
    let hdr = PresenceFrameHeader::new(PresenceOp::Update, 1, room_id, 555);
    let plen = encode_presence_frame_into(hdr, &[entry], &mut pbuf).unwrap();
    let view = PresenceFrameView::decode(&pbuf[..plen]).unwrap();
    assert_eq!(view.header, hdr);
    let got: Vec<_> = view.entries().collect();
    assert_eq!(got, vec![entry]);

    for cut in 0..plen {
        assert!(PresenceFrameView::decode(&pbuf[..cut]).is_err());
    }
    let mut p_trail = pbuf[..plen].to_vec();
    p_trail.push(0);
    assert!(PresenceFrameView::decode(&p_trail).is_err());

    // Oversized frame > MAX_PRESENCE_FRAME_BYTES (1,180) rejected.
    assert!(PresenceFrameView::decode(&[0u8; MAX_PRESENCE_FRAME_BYTES + 1]).is_err());

    // Inconsistent meta_len > 0 without HAS_META flag rejected.
    let mut bad_meta_flag = pbuf[..plen].to_vec();
    // flags is at offset 16 + 20 = 36..38; clear HAS_META while meta_len == 3.
    let only_cursor = PRESENCE_FLAG_HAS_CURSOR.to_le_bytes();
    bad_meta_flag[36..38].copy_from_slice(&only_cursor);
    assert!(PresenceFrameView::decode(&bad_meta_flag).is_err());

    // Verify 256-peer MTU splitting produces strictly <= 1,180 B frames and <= 64 entries/frame.
    let mut big_table = PresenceTable::new(256, 15_000);
    for i in 1..=256u32 {
        let e = PresenceEntryRef {
            header: PresenceEntryHeader {
                peer_id: PeerId::new(u64::from(i)),
                seq: 1,
                cursor_x_bits: 1.0f32.to_bits(),
                cursor_y_bits: 2.0f32.to_bits(),
                flags: PRESENCE_FLAG_HAS_CURSOR | PRESENCE_FLAG_HAS_META,
                meta_len: 16,
            },
            meta: &[0x55u8; 16],
        };
        big_table
            .ingest_update(SessionId::new(i), e, 1_000)
            .unwrap();
    }
    let mut scratch = PresenceTickScratch::with_capacity(256);
    let n_frames = big_table
        .flush_dirty_frames_into(room_id, 1_000, &mut scratch)
        .unwrap();
    assert!(
        n_frames >= 8,
        "256 * 40 B must split across multiple MTU datagrams"
    );
    let mut decoded_total = 0usize;
    for i in 0..n_frames {
        let slice = scratch.frame_slice(i).unwrap();
        assert!(slice.len() <= MAX_PRESENCE_FRAME_BYTES);
        let v = PresenceFrameView::decode(slice).unwrap();
        assert!(usize::from(v.header.entry_count) <= MAX_PRESENCE_ENTRIES);
        decoded_total += v.entries().len();
    }
    assert_eq!(decoded_total, 256);

    // Random byte fuzz loop never panics.
    let mut rng = Rng::new(0xBEEF_F00D_1122_3344);
    for _ in 0..512 {
        let len = rng.range(160);
        let mut raw = Vec::with_capacity(len);
        for _ in 0..len {
            raw.push((rng.next_u64() & 0xFF) as u8);
        }
        let _ = SyncFrame::decode(&raw, 4096);
        let _ = PresenceFrameView::decode(&raw);
    }
}
