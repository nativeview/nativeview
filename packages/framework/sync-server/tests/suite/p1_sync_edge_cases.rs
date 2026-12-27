//! Comprehensive P1 sync-server edge-case TDD suite covering:
//! 1. `mutate_room_doc_as` peer-slot DoS defense, `ReadOnly` rejection, anonymous callers, and
//!    recovery after a form peer is retired via `retire_room_peer`.
//! 2. `retire_room_peer` propagation to hosted `UiRoomSubscription`s and horizontal
//!    `InMemoryRoomBroker` sibling nodes (closing causal gaps cluster-wide).

use std::sync::Arc;

use nativeview_crdt::{CrdtRecord, NvCrdtDelta, PeerId, VersionVector};
use nativeview_sync::{
    PeerRole, Person, PersonId, RoomConfig, RoomId, RoomPolicy, SessionId, StateKey, SyncBody,
    SyncDoc, SyncError, SyncFrame, SyncRejectReason,
};
use nativeview_sync_server::{
    MemoryRoomBroker, PresenceSubscription, RoomBroker, RoomRegistry, SyncServerError,
};

struct RolePolicy {
    writer: PersonId,
    reader: PersonId,
}

impl RoomPolicy for RolePolicy {
    fn authorize(
        &self,
        _room_id: RoomId,
        person: &Person,
        _peer_id: PeerId,
        requested: PeerRole,
    ) -> Result<PeerRole, SyncRejectReason> {
        if person.id() == &self.writer {
            Ok(requested)
        } else if person.id() == &self.reader {
            Ok(PeerRole::ReadOnly)
        } else {
            Err(SyncRejectReason::Unauthorized)
        }
    }
}

#[test]
fn mutate_room_doc_as_prevents_denied_peer_leak_rejects_readonly_and_recovers_after_retire() {
    let room_id = RoomId::of("form-hardening-room");
    let writer = Person::new("alice", "Alice").expect("alice");
    let reader = Person::new("carol", "Carol").expect("carol");
    let registry = RoomRegistry::<RolePolicy>::with_rooms();
    registry
        .create_room(
            RoomConfig::new(room_id),
            RolePolicy {
                writer: writer.id().clone(),
                reader: reader.id().clone(),
            },
        )
        .expect("create room");

    let key = StateKey::of("form.note");
    let mut out = Vec::new();

    // 1. 128 denied callers must NOT leak peer slots or bind any people.
    for i in 0..128u32 {
        let intruder = Person::new(&format!("intruder-{i}"), "Intruder").expect("p");
        let err = registry
            .mutate_room_doc_as(
                room_id,
                &intruder,
                100 + u64::from(i),
                |doc| Ok(vec![doc.set_lww(key, &"bad".to_owned(), 100)?]),
                &mut out,
            )
            .expect_err("denied");
        assert!(matches!(
            err,
            SyncServerError::Sync(SyncError::Unauthorized(SyncRejectReason::Unauthorized))
        ));
    }

    // 2. ReadOnly user must be rejected cleanly without writing or binding.
    let err = registry
        .mutate_room_doc_as(
            room_id,
            &reader,
            300,
            |doc| Ok(vec![doc.set_lww(key, &"ro".to_owned(), 300)?]),
            &mut out,
        )
        .expect_err("read-only must be refused");
    assert!(matches!(
        err,
        SyncServerError::Sync(SyncError::Unauthorized(SyncRejectReason::Unauthorized))
    ));
    assert_eq!(
        registry.with_room_doc(room_id, |d| d.read_lww_str(key).map(str::to_owned)),
        Some(None)
    );

    // 3. Writer succeeds, then its form peer is retired; writer can still submit again cleanly!
    let n1 = registry
        .mutate_room_doc_as(
            room_id,
            &writer,
            400,
            |doc| Ok(vec![doc.set_lww(key, &"v1".to_owned(), 400)?]),
            &mut out,
        )
        .expect("alice v1");
    assert_eq!(n1, 1);
    let form_peer = registry
        .with_room_doc(room_id, |d| d.version_vector().iter().next().map(|(p, _)| p))
        .flatten()
        .expect("form peer");
    let _ = registry
        .retire_room_peer(room_id, form_peer, 410, &mut out)
        .expect("retire form peer");
    let n2 = registry
        .mutate_room_doc_as(
            room_id,
            &writer,
            420,
            |doc| Ok(vec![doc.set_lww(key, &"v2".to_owned(), 420)?]),
            &mut out,
        )
        .expect("alice v2 after retire must allocate fresh peer");
    assert_eq!(n2, 1);
    assert_eq!(
        registry.with_room_doc(room_id, |d| d.read_lww_str(key).map(str::to_owned)),
        Some(Some("v2".to_owned()))
    );
}

#[test]
fn mutate_room_doc_as_supports_anonymous_callers_when_policy_allows() {
    let room_id = RoomId::of("anon-form-room");
    let registry = RoomRegistry::new();
    registry
        .create_default_room(RoomConfig::new(room_id))
        .expect("room");
    let key = StateKey::of("anon.note");
    let mut out = Vec::new();
    let n1 = registry
        .mutate_room_doc_as(
            room_id,
            &Person::anonymous(),
            100,
            |doc| Ok(vec![doc.set_lww(key, &"a1".to_owned(), 100)?]),
            &mut out,
        )
        .expect("anon 1");
    let n2 = registry
        .mutate_room_doc_as(
            room_id,
            &Person::anonymous(),
            110,
            |doc| Ok(vec![doc.set_lww(key, &"a2".to_owned(), 110)?]),
            &mut out,
        )
        .expect("anon 2");
    assert_eq!((n1, n2), (1, 1));
    assert_eq!(
        registry.with_room_doc(room_id, |d| d.read_lww_str(key).map(str::to_owned)),
        Some(Some("a2".to_owned()))
    );
}

#[test]
fn retire_room_peer_propagates_gap_closure_to_ui_subscribers_and_broker_siblings() {
    let room_id = RoomId::of("retire-mesh-room");
    let broker: Arc<dyn RoomBroker> = Arc::new(MemoryRoomBroker::new());
    let n1 = RoomRegistry::new();
    let n2 = RoomRegistry::new();
    let _g1 = n1.attach_broker(Arc::clone(&broker));
    let _g2 = n2.attach_broker(Arc::clone(&broker));
    n1.create_default_room(RoomConfig::new(room_id)).expect("r1");
    n2.create_default_room(RoomConfig::new(room_id)).expect("r2");

    let mut ui_sub = n1
        .open_ui_subscription(room_id, &Person::anonymous(), PresenceSubscription::None, 10)
        .expect("ui sub");

    // Join peer_a on node 1 and send seq 1 and seq 4 (gaps 2..=3 missing).
    let (sid_a, peer_a) = (SessionId::new(1).expect("sid"), PeerId::new(10));
    let join = SyncFrame::new(
        room_id,
        SyncBody::JoinRoom {
            peer_id: peer_a,
            role: PeerRole::CrdtPeer,
            version_vector: VersionVector::new(),
            last_seq: 0,
            room_epoch: 0,
            accept_less: false,
        },
    )
    .encode_bytes()
    .expect("join");
    let mut out = Vec::new();
    n1.handle_sync_frame_bytes(sid_a, &join, 20, &mut out)
        .expect("join a");
    let epoch = out
        .iter()
        .find_map(|(_, p)| {
            match SyncFrame::decode(&p.payload, nativeview_crdt::MAX_WIRE_BYTES).ok()?.body {
                SyncBody::JoinAck { room_epoch, .. } => Some(room_epoch),
                _ => None,
            }
        })
        .expect("epoch");

    let mut da = SyncDoc::new(peer_a);
    let r1 = da.set_lww(StateKey::of("k1"), &"a".to_owned(), 30).expect("r1");
    let _r2 = da.set_lww(StateKey::of("k2"), &"b".to_owned(), 31).expect("r2");
    let _r3 = da.set_lww(StateKey::of("k3"), &"c".to_owned(), 32).expect("r3");
    let r4 = da.set_lww(StateKey::of("k4"), &"d".to_owned(), 33).expect("r4");
    let mut vv = VersionVector::new();
    vv.observe(r4.op_ids().last());
    let delta = SyncFrame::new(
        room_id,
        SyncBody::SyncDelta {
            room_epoch: epoch,
            delta: NvCrdtDelta::new(peer_a, vv, vec![r1, r4]),
        },
    )
    .encode_bytes()
    .expect("delta");
    out.clear();
    n1.handle_sync_frame_bytes(sid_a, &delta, 40, &mut out)
        .expect("apply ooo");

    assert_eq!(n1.with_room_doc(room_id, |d| d.version_vector().get(peer_a)), Some(1));
    assert_eq!(n2.with_room_doc(room_id, |d| d.version_vector().get(peer_a)), Some(1));

    // Retire peer_a on node 1 -> node 1, UI subscriber, AND sibling node 2 all close gaps 2..=3!
    out.clear();
    let closed = n1
        .retire_room_peer(room_id, peer_a, 50, &mut out)
        .expect("retire");
    assert_eq!(closed, 1);
    assert_eq!(n1.with_room_doc(room_id, |d| d.version_vector().get(peer_a)), Some(4));
    assert_eq!(
        n2.with_room_doc(room_id, |d| d.version_vector().get(peer_a)),
        Some(4),
        "sibling broker node must receive Skipped gap closure"
    );

    // Drain UI subscriber channel and verify it received the Skipped delta event.
    let mut saw_skipped = false;
    while let Ok(ev) = ui_sub.rx.try_recv() {
        if let nativeview_sync_server::RoomUiEvent::SyncDelta(bytes) = ev
            && let Ok(frame) = SyncFrame::decode(&bytes, nativeview_crdt::MAX_WIRE_BYTES)
            && let SyncBody::SyncDelta { delta, .. } = frame.body
            && delta.records.iter().any(|r| matches!(r, CrdtRecord::Skipped { .. }))
        {
            saw_skipped = true;
        }
    }
    assert!(saw_skipped, "hosted UI subscriber must receive Skipped gap closure");
}

#[test]
fn mutate_room_doc_as_reuses_anonymous_peer_without_exhausting_ui_host_pool() {
    let room_id = RoomId::of("anon-form-pool-room");
    let registry = RoomRegistry::new();
    registry
        .create_default_room(RoomConfig::new(room_id))
        .expect("create room");

    let key = StateKey::of("anon.counter");
    let mut out = Vec::new();
    let mut first_anon_peer = None;
    for i in 0..200u64 {
        let mut used_peer = None;
        let accepted = registry
            .mutate_room_doc_as(
                room_id,
                &Person::anonymous(),
                100 + i,
                |doc| {
                    let rec = doc.set_lww(key, &format!("v{i}"), 100 + i)?;
                    used_peer = Some(rec.op_ids().id.peer);
                    Ok(vec![rec])
                },
                &mut out,
            )
            .expect("anon write");
        assert_eq!(accepted, 1);
        let peer = used_peer.expect("peer recorded");
        match first_anon_peer {
            None => first_anon_peer = Some(peer),
            Some(expected) => assert_eq!(
                peer, expected,
                "anonymous form writes must reuse one per-room peer slot instead of burning host peers"
            ),
        }
    }
    let anon_peer = first_anon_peer.expect("anon peer");

    // Opening a UI subscription still succeeds cleanly with a distinct peer.
    let ui_sub = registry
        .open_ui_subscription(room_id, &Person::anonymous(), PresenceSubscription::None, 500)
        .expect("ui sub");
    assert_ne!(ui_sub.room_handle.peer_id(), anon_peer);

    // Retiring the anonymous form peer clears the slot; the next anonymous write allocates a fresh
    // peer and succeeds.
    registry
        .retire_room_peer(room_id, anon_peer, 600, &mut out)
        .expect("retire anon peer");
    let mut post_retire_peer = None;
    let accepted = registry
        .mutate_room_doc_as(
            room_id,
            &Person::anonymous(),
            610,
            |doc| {
                let rec = doc.set_lww(key, &"after-retire".to_owned(), 610)?;
                post_retire_peer = Some(rec.op_ids().id.peer);
                Ok(vec![rec])
            },
            &mut out,
        )
        .expect("post-retire anon write");
    assert_eq!(accepted, 1);
    assert_ne!(post_retire_peer.expect("new peer"), anon_peer);
}
