//! Comprehensive P1 edge-case TDD suite covering:
//! 1. End-to-end server-signed ops + partial-overlap sliced recovery + cross-room replay +
//!    forged signatures + `max_doc_bytes` / retired-peer enforcement on `Offer`.
//! 2. `SnapshotReassembler` OOM bomb defense (`total_chunks = u32::MAX`), header/duplicate
//!    conflict detection, out-of-order reassembly, and 4 MiB chunk ingestion in `DirectSyncEngine`.
//! 3. Transitive departed-peer gap closure across server and connected clients (`TextSeq::waiting`),
//!    reserved-peer guard, active-session `AccessRevoked`, and idempotent double-retire.
//! 4. Orphaned-block feedback edge cases (no false-positive empty orphan, post-refusal follow-up
//!    updates, and `RoomHandle` reactive UI wakeups).
//! 5. `DirectSyncEngine` collaborative text edge cases (refused-op undo cleanup, empty-op guard,
//!    absent-slot nonzero anchor rejection).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::NvModStatus;
use nativeview_crdt::text::{IdSpan, TextBody, TextOp, TextSide};
use nativeview_crdt::{CrdtRecord, CrdtValue, NvCrdtDelta, OpId, PeerId, Unit, VersionVector};
use nativeview_sync::direct::DirectSyncEngine;
use nativeview_sync::room::auth::sign_record;
use nativeview_sync::spec::{SyncAnchorBias, SyncHybrid, SyncTextOp};
use nativeview_sync::wire::SnapshotReassembler;
use nativeview_sync::wire::frame::MAX_SNAPSHOT_CHUNKS;
use nativeview_sync::{
    AllowAllPolicy, Connection, MemorySyncHub, OutboundChannel, OutboundPacket, PeerPrincipal,
    PeerRole, People, Person, Room, RoomConfig, RoomHandle, RoomId, RoomPolicy, RoomStorage,
    SessionId, StateKey, SyncBody, SyncClient, SyncDoc, SyncError, SyncFrame, SyncRejectReason,
    SystemSyncRandom, TextCommand,
};

fn dec(bytes: &[u8]) -> SyncFrame {
    SyncFrame::decode(bytes, nativeview_crdt::MAX_WIRE_BYTES).expect("decode sync frame")
}

fn join_frame(room_id: RoomId, peer: PeerId, epoch: u32) -> SyncFrame {
    SyncFrame::new(
        room_id,
        SyncBody::JoinRoom {
            peer_id: peer,
            role: PeerRole::CrdtPeer,
            version_vector: VersionVector::new(),
            last_seq: 0,
            room_epoch: epoch,
            accept_less: false,
        },
    )
}

fn deliver_pair(
    out: &mut Vec<(SessionId, OutboundPacket)>,
    sid_a: SessionId,
    alice: &mut SyncClient,
    sid_b: SessionId,
    bob: &mut SyncClient,
    now_ms: u64,
) {
    for (d, p) in out.drain(..) {
        if d == sid_a {
            alice.handle_sync_frame(dec(&p.payload), now_ms).expect("da");
        } else if d == sid_b {
            bob.handle_sync_frame(dec(&p.payload), now_ms).expect("db");
        }
    }
}

#[test]
fn signed_offer_end_to_end_recovers_full_and_partial_overlap_text_and_blocks_cross_room_replay() {
    let (room_id, key) = (RoomId::of("signed-e2e-room"), [0x99u8; 32]);
    let (text_key, title_key) = (StateKey::of("doc.body"), StateKey::of("doc.title"));

    let cfg = RoomConfig::new(room_id)
        .with_storage(RoomStorage::App)
        .with_signing_key(key);
    let mut room = Room::new(cfg, &SystemSyncRandom).expect("room");
    let (sid_a, sid_b) = (SessionId::new(1).expect("a"), SessionId::new(2).expect("b"));
    let (peer_a, peer_b) = (PeerId::new(1), PeerId::new(2));
    let alice_p = Person::new("alice", "Alice").expect("alice");
    let bob_p = Person::new("bob", "Bob").expect("bob");

    let (mut alice, mut bob) = (
        SyncClient::with_peer_id(room_id, peer_a),
        SyncClient::with_peer_id(room_id, peer_b),
    );
    alice.connect();
    bob.connect();
    let mut out = Vec::new();
    room.handle_sync_frame(Connection::new(sid_a, alice_p.clone(), 10), alice.pop_sync_outbound().expect("ja"), 10).expect("join a");
    room.handle_sync_frame(Connection::new(sid_b, bob_p.clone(), 10), bob.pop_sync_outbound().expect("jb"), 10).expect("join b");
    room.drain_all_outbound(&mut out);
    deliver_pair(&mut out, sid_a, &mut alice, sid_b, &mut bob, 11);

    // Alice writes prefix `"he"` (seqs 1..=2) -> persisted in server backup.
    alice.edit_text(text_key, &TextCommand::Insert { at: 0, text: "he" }, 20).expect("he");
    room.handle_sync_frame(Connection::new(sid_a, alice_p.clone(), 20), alice.pop_sync_outbound().expect("d1"), 20).expect("apply he");
    room.drain_all_outbound(&mut out);
    deliver_pair(&mut out, sid_a, &mut alice, sid_b, &mut bob, 21);

    let backup = room.save().expect("save backup");
    room.confirm_saved(&backup.mark);

    // Alice writes `"llo"` (seqs 3..=5) AND LWW title `"Saved"`, signed by server and synced to Bob.
    alice.edit_text(text_key, &TextCommand::Insert { at: 2, text: "llo" }, 30).expect("llo");
    alice.set_lww(title_key, &"Saved".to_owned(), 31).expect("title");
    room.handle_sync_frame(Connection::new(sid_a, alice_p.clone(), 31), alice.pop_sync_outbound().expect("d2"), 31).expect("apply llo");
    room.drain_all_outbound(&mut out);
    deliver_pair(&mut out, sid_a, &mut alice, sid_b, &mut bob, 32);
    assert_eq!(bob.doc().read_text(text_key).map(|t| t.as_str()), Some("hello"));
    assert!(bob.op_proof_count() >= 2, "bob must retain server proofs");

    // Server restarts from older backup with SAME signing_key; Bob reconnects & offers set_aside.
    let mut restored = Room::restore(cfg, AllowAllPolicy, &backup.bytes, 100, &SystemSyncRandom).expect("restore");
    bob.on_reconnect();
    restored.handle_sync_frame(Connection::new(sid_b, bob_p.clone(), 110), bob.pop_sync_outbound().expect("rejoin"), 110).expect("rejoin");
    restored.drain_all_outbound(&mut out);
    for (d, p) in out.drain(..) {
        if d == sid_b { bob.handle_sync_frame(dec(&p.payload), 111).expect("adopt"); }
    }
    assert_eq!(bob.doc().read_text(text_key).map(|t| t.as_str()), Some("he"));
    assert!(!bob.set_aside().is_empty());

    assert!(bob.offer_set_aside());
    while let Some(frame) = bob.pop_sync_outbound() {
        restored.handle_sync_frame(Connection::new(sid_b, bob_p.clone(), 120), frame, 120).expect("verified offer");
    }
    restored.drain_all_outbound(&mut out);
    for (d, p) in out.drain(..) {
        if d == sid_b { bob.handle_sync_frame(dec(&p.payload), 121).expect("bob recv"); }
    }
    assert_eq!(restored.doc().read_text(text_key).map(|t| t.as_str()), Some("hello"));
    assert_eq!(restored.doc().read_lww_str(title_key), Some("Saved"));
    assert_eq!(bob.doc().read_text(text_key).map(|t| t.as_str()), Some("hello"));

    // Partial-overlap signed record: one signed 5-char insert `1..=5` ("world"), server already
    // has `1..=2` ("wo"), client offers original signed `1..=5` -> verified BEFORE `unjudged_parts`!
    let p_room_id = RoomId::of("partial-signed-room");
    let mut p_room = Room::new(RoomConfig::new(p_room_id).with_signing_key(key), &SystemSyncRandom).expect("p_room");
    p_room.handle_sync_frame(Connection::new(sid_a, alice_p.clone(), 200), join_frame(p_room_id, peer_a, 0), 200).expect("ja");
    p_room.handle_sync_frame(Connection::new(sid_b, bob_p.clone(), 200), join_frame(p_room_id, peer_b, 0), 200).expect("jb");
    let mut doc_a = SyncDoc::new(peer_a);
    let whole = doc_a.edit_text(text_key, &TextCommand::Insert { at: 0, text: "world" }, 205).expect("world");
    let whole_proof = sign_record(&key, p_room_id, &whole).expect("sign whole");
    let prefix = match &whole {
        CrdtRecord::Text { namespace, text_id, op } => CrdtRecord::Text { namespace: *namespace, text_id: *text_id, op: op.slice(0, 2) },
        _ => unreachable!(),
    };
    let mut pvv = VersionVector::new();
    pvv.observe(prefix.op_ids().last());
    p_room.handle_sync_frame(Connection::new(sid_a, alice_p.clone(), 210), SyncFrame::new(p_room_id, SyncBody::SyncDelta { room_epoch: p_room.room_epoch(), delta: NvCrdtDelta::new(peer_a, pvv, vec![prefix]) }), 210).expect("prefix");
    assert_eq!(p_room.doc().read_text(text_key).map(|t| t.as_str()), Some("wo"));

    let mut wvv = VersionVector::new();
    wvv.observe(whole.op_ids().last());
    let partial_offer = SyncFrame::new(p_room_id, SyncBody::Offer(NvCrdtDelta::new(peer_b, wvv.clone(), vec![whole.clone()]))).with_proofs(vec![whole_proof]);
    p_room.handle_sync_frame(Connection::new(sid_b, bob_p.clone(), 220), partial_offer, 220).expect("partial offer");
    assert_eq!(p_room.doc().read_text(text_key).map(|t| t.as_str()), Some("world"));

    // Cross-room replay: same signing key, different `RoomId` -> MUST BE REJECTED!
    let other_id = RoomId::of("other-room-same-key");
    let mut other = Room::new(RoomConfig::new(other_id).with_signing_key(key), &SystemSyncRandom).expect("other");
    other.handle_sync_frame(Connection::new(sid_a, alice_p, 300), join_frame(other_id, peer_a, 0), 300).expect("ja");
    other.handle_sync_frame(Connection::new(sid_b, bob_p, 300), join_frame(other_id, peer_b, 0), 300).expect("jb");
    let replay = SyncFrame::new(other_id, SyncBody::Offer(NvCrdtDelta::new(peer_b, wvv, vec![whole]))).with_proofs(vec![whole_proof]);
    other.handle_sync_frame(Connection::from(sid_b), replay, 310).expect("handled");
    assert_eq!(other.doc().read_text(text_key), None);
}

#[test]
fn offer_enforces_max_doc_bytes_and_rejects_retired_authors() {
    let (room_id, key) = (RoomId::of("offer-caps-room"), [0x33u8; 32]);
    let mut room = Room::new(RoomConfig::new(room_id).with_signing_key(key).with_max_doc_bytes(Some(256)), &SystemSyncRandom).expect("room");
    let (sid_a, sid_b) = (SessionId::new(1).expect("a"), SessionId::new(2).expect("b"));
    let (peer_a, peer_b) = (PeerId::new(1), PeerId::new(2));
    room.handle_sync_frame(Connection::from(sid_a), join_frame(room_id, peer_a, 0), 10).expect("ja");
    room.handle_sync_frame(Connection::from(sid_b), join_frame(room_id, peer_b, 0), 10).expect("jb");

    let mut d = SyncDoc::new(peer_a);
    let big = d.set_lww(StateKey::of("big"), &"x".repeat(1_024), 20).expect("big");
    let proof = sign_record(&key, room_id, &big).expect("sign");
    let mut vv = VersionVector::new();
    vv.observe(big.op_ids().last());
    let offer = SyncFrame::new(room_id, SyncBody::Offer(NvCrdtDelta::new(peer_b, vv, vec![big]))).with_proofs(vec![proof]);
    let err = room.handle_sync_frame(Connection::from(sid_b), offer, 30).expect_err("oversized offer");
    assert!(matches!(err, SyncError::SnapshotTooLarge { .. }));
    assert_eq!(room.doc().read_lww_str(StateKey::of("big")), None);

    // Retire peer_a and verify a small signed offer from peer_a is refused.
    let small = d.set_lww(StateKey::of("small"), &"ok".to_owned(), 40).expect("small");
    let small_proof = sign_record(&key, room_id, &small).expect("sign small");
    let _ = room.retire_peer(peer_a, 50).expect("retire");
    let mut vv2 = VersionVector::new();
    vv2.observe(small.op_ids().last());
    let retired_offer = SyncFrame::new(room_id, SyncBody::Offer(NvCrdtDelta::new(peer_b, vv2, vec![small]))).with_proofs(vec![small_proof]);
    room.handle_sync_frame(Connection::from(sid_b), retired_offer, 60).expect("handled");
    assert_eq!(room.doc().read_lww_str(StateKey::of("small")), None);
}

#[test]
fn snapshot_reassembler_rejects_oom_bombs_conflicts_and_reassembles_out_of_order() {
    let mut slot: Option<SnapshotReassembler> = None;
    for huge_chunks in [u32::MAX, MAX_SNAPSHOT_CHUNKS + 1] {
        let err = SnapshotReassembler::push_chunk(&mut slot, 1, 10, 0, huge_chunks, 64, vec![1; 16], 1024)
            .expect_err("huge total_chunks must fail before allocation");
        assert!(matches!(err, SyncError::InvalidValue(_)) && slot.is_none());
    }
    assert!(SnapshotReassembler::push_chunk(&mut slot, 1, 11, 0, 1, 16, vec![], 1024).is_err());
    assert!(SnapshotReassembler::push_chunk(&mut slot, 1, 11, 0, 1, 4, vec![1; 4], 1024).is_err());
    assert!(SnapshotReassembler::push_chunk(&mut slot, 1, 11, 2, 2, 16, vec![1; 8], 1024).is_err());
    assert!(SnapshotReassembler::push_chunk(&mut slot, 1, 11, 0, 20, 16, vec![1], 1024).is_err());

    // Conflicting metadata on same transfer_id aborts cleanly.
    assert_eq!(SnapshotReassembler::push_chunk(&mut slot, 1, 20, 0, 2, 16, vec![0xAA; 8], 1024).expect("c0"), None);
    assert!(SnapshotReassembler::push_chunk(&mut slot, 1, 20, 1, 3, 16, vec![0xBB; 8], 1024).is_err());
    assert!(slot.is_none());

    // Identical duplicate is idempotent; conflicting duplicate aborts cleanly.
    assert_eq!(SnapshotReassembler::push_chunk(&mut slot, 1, 21, 1, 2, 16, vec![0xBB; 8], 1024).expect("c1"), None);
    assert_eq!(SnapshotReassembler::push_chunk(&mut slot, 1, 21, 1, 2, 16, vec![0xBB; 8], 1024).expect("dup"), None);
    assert!(SnapshotReassembler::push_chunk(&mut slot, 1, 21, 1, 2, 16, vec![0xCC; 8], 1024).is_err());
    assert!(slot.is_none());

    // Out-of-order reassembly produces exact combined bytes.
    assert_eq!(SnapshotReassembler::push_chunk(&mut slot, 1, 22, 1, 2, 16, vec![0xBB; 8], 1024).expect("c1"), None);
    let combined = SnapshotReassembler::push_chunk(&mut slot, 1, 22, 0, 2, 16, vec![0xAA; 8], 1024).expect("c0").expect("done");
    assert_eq!((&combined[..8], &combined[8..]), (&[0xAA; 8][..], &[0xBB; 8][..]));
}

#[test]
fn direct_sync_engine_ingests_default_4_mib_snapshot_chunk_envelope() {
    let mut engine = DirectSyncEngine::new();
    let room_name = "chunk-4mib-direct";
    let h = engine.create_room(room_name).expect("room");
    let payload = vec![0x5Au8; 4 * 1024 * 1024];
    let chunk = SyncFrame::encode_snapshot_chunk_slice(RoomId::of(room_name), 0, 1, 0, 2, (8 * 1024 * 1024) as u32, &payload).expect("enc");
    assert!(chunk.len() > 4 * 1024 * 1024);
    engine.ingest_sync_frame(h, &chunk, 1_000).expect("DirectSyncEngine must accept 4 MiB chunk + header");
}

#[test]
fn retire_peer_transitively_unblocks_waiting_text_ops_on_server_and_client() {
    let room_id = RoomId::of("retire-transitive-room");
    let mut room = Room::new(RoomConfig::new(room_id), &SystemSyncRandom).expect("room");
    let (sid_a, sid_b) = (SessionId::new(1).expect("a"), SessionId::new(2).expect("b"));
    let (peer_a, peer_b) = (PeerId::new(10), PeerId::new(20));
    let mut bob = SyncClient::with_peer_id(room_id, peer_b);
    bob.connect();
    room.handle_sync_frame(Connection::from(sid_a), join_frame(room_id, peer_a, 0), 10).expect("ja");
    room.handle_sync_frame(Connection::from(sid_b), bob.pop_sync_outbound().expect("jb"), 10).expect("jb");
    let mut out = Vec::new();
    room.drain_all_outbound(&mut out);
    for (d, p) in out.drain(..) {
        if d == sid_b { bob.handle_sync_frame(dec(&p.payload), 11).expect("bob ack"); }
    }

    // Peer A: seq 1 ("a"), lost seq 2, seq 3 ("c" after 2), seq 4 ("d" after 3 -> transitive wait!).
    let key = StateKey::of("doc.text");
    let mk_ins = |seq: u64, parent: Option<OpId>, ch: &str| CrdtRecord::Text {
        namespace: 0,
        text_id: key.raw(),
        op: TextOp::Insert { id: OpId::new(peer_a, seq), parent, side: TextSide::Right, body: TextBody::Text(ch.to_owned()) },
    };
    let (r1, r3, r4) = (mk_ins(1, None, "a"), mk_ins(3, Some(OpId::new(peer_a, 2)), "c"), mk_ins(4, Some(OpId::new(peer_a, 3)), "d"));
    let mut vv = VersionVector::new();
    vv.observe(OpId::new(peer_a, 4));
    room.handle_sync_frame(Connection::from(sid_a), SyncFrame::new(room_id, SyncBody::SyncDelta { room_epoch: room.room_epoch(), delta: NvCrdtDelta::new(peer_a, vv, vec![r1, r3, r4]) }), 20).expect("ooo");
    room.drain_all_outbound(&mut out);
    for (d, p) in out.drain(..) {
        if d == sid_b { bob.handle_sync_frame(dec(&p.payload), 21).expect("bob recv"); }
    }
    assert_eq!((room.doc().read_text(key).map(|t| t.waiting_ops()), bob.doc().read_text(key).map(|t| t.waiting_ops())), (Some(2), Some(2)));
    assert!(room.retire_peer(room.config().server_peer_id, 25).is_err());
    assert!(room.retire_peer(PeerId::SEED, 25).is_err());

    let closed = room.retire_peer(peer_a, 30).expect("retire a");
    assert_eq!(closed, vec![IdSpan::new(OpId::new(peer_a, 2), 1)]);
    assert_eq!((room.doc().version_vector().get(peer_a), room.doc().read_text(key).map(|t| t.waiting_ops())), (4, Some(0)));
    assert!(room.retire_peer(peer_a, 31).expect("idempotent retire").is_empty());

    room.drain_all_outbound(&mut out);
    let mut saw_access_revoked = false;
    for (d, p) in out.drain(..) {
        if p.channel != OutboundChannel::ReliableSync {
            continue;
        }
        let f = dec(&p.payload);
        if d == sid_a && matches!(f.body, SyncBody::SyncReject { reason: SyncRejectReason::AccessRevoked, .. }) {
            saw_access_revoked = true;
        } else if d == sid_b {
            bob.handle_sync_frame(f, 32).expect("bob skipped");
        }
    }
    assert!(saw_access_revoked, "active retired peer must receive AccessRevoked");
    assert_eq!((bob.doc().version_vector().get(peer_a), bob.doc().read_text(key).map(|t| t.waiting_ops())), (4, Some(0)));
}

struct DenyRga;
impl RoomPolicy for DenyRga {
    fn validate_record(&self, _: &PeerPrincipal, _: &SyncDoc, record: &CrdtRecord, _: &People) -> Result<(), (SyncRejectReason, &'static str)> {
        if matches!(record, CrdtRecord::RgaInsert { .. }) { Err((SyncRejectReason::Unauthorized, "no blocks")) } else { Ok(()) }
    }
}

#[test]
fn empty_refused_block_emits_no_false_orphan_and_room_handle_wakes_on_orphan() {
    let room_id = RoomId::of("orphan-edge-room");
    let mut hub = MemorySyncHub::with_policy(RoomConfig::new(room_id), DenyRga, 1);
    let sid = hub.add_client(SyncClient::with_peer_id(room_id, PeerId::new(1)));
    hub.pump_until_idle(100, 8).expect("join");

    let (log_key, empty_text) = (StateKey::of("doc.log"), StateKey::of("doc.block.empty"));
    let empty_op = hub.client_mut(sid).expect("c").rga_push(log_key, &CrdtValue::Utf8("empty".into())).expect("push");
    hub.client_mut(sid).expect("c").watch_block_text(empty_op, empty_text);
    hub.pump_until_idle(110, 8).expect("sync");
    assert!(hub.client_mut(sid).expect("c").take_orphaned_texts().is_empty(), "empty refused block must not emit blank orphan");

    hub.client_mut(sid).expect("c").edit_text(empty_text, &TextCommand::Insert { at: 0, text: "typed late" }, 120).expect("late");
    let orphans = hub.client_mut(sid).expect("c").take_orphaned_texts();
    assert_eq!((orphans.len(), orphans[0].text.as_str()), (1, "typed late"));

    let handle = RoomHandle::from_client(SyncClient::with_peer_id(room_id, PeerId::new(9)));
    let wakes = Arc::new(AtomicUsize::new(0));
    let w_clone = Arc::clone(&wakes);
    let _tok = handle.set_ui_wake_callback(Arc::new(move || { w_clone.fetch_add(1, Ordering::Relaxed); }));
    let b_key = StateKey::of("doc.block.ui");
    let op = handle.with_client_mut(|c| {
        let op = c.rga_push(log_key, &CrdtValue::Utf8("ui".into())).expect("push");
        c.watch_block_text(op, b_key);
        c.edit_text(b_key, &TextCommand::Insert { at: 0, text: "ui draft" }, 200).expect("edit");
        op
    }).expect("client");
    let before = wakes.load(Ordering::Relaxed);
    let reject = SyncFrame::new(room_id, SyncBody::SyncReject { rejected: IdSpan::new(op, 1), reason: SyncRejectReason::Unauthorized, detail: "denied".into() });
    handle.with_client_mut(|c| c.handle_sync_frame(reject, 210).expect("reject")).expect("client");
    assert!(wakes.load(Ordering::Relaxed) > before);
    assert_eq!(handle.orphaned_texts().len(), 1);
    assert_eq!(handle.take_orphaned_texts()[0].text, "ui draft");
    assert!(handle.orphaned_texts().is_empty());
}

#[test]
fn direct_sync_engine_text_forgets_refused_undo_and_validates_absent_anchors() {
    let mut engine = DirectSyncEngine::new();
    let room_name = "direct-text-edge";
    let h = engine.create_room(room_name).expect("room");
    let peer = PeerId::new(engine.peer_id(h).expect("peer"));

    assert!(engine.text_anchor(h, "absent", 0, SyncAnchorBias::Before).is_ok());
    assert_eq!(engine.text_anchor(h, "absent", 3, SyncAnchorBias::Before), Err(NvModStatus::InvalidArg));
    assert_eq!(engine.text_edit(h, "notes", vec![], false, 10), Ok(0));

    engine.text_edit(h, "notes", vec![SyncTextOp::Insert { at: 0, text: "hello".into() }], false, 20).expect("ins");
    assert!(engine.text_can_undo(h).expect("can undo"));
    let reject_bytes = SyncFrame::new(RoomId::of(room_name), SyncBody::SyncReject {
        rejected: IdSpan::new(OpId::new(peer, 1), 5),
        reason: SyncRejectReason::Unauthorized,
        detail: "read only".into(),
    }).encode_bytes().expect("enc");
    engine.ingest_sync_frame(h, &reject_bytes, 30).expect("ingest");
    assert_eq!(engine.text_read(h, "notes").expect("read"), "");
    assert!(!engine.text_can_undo(h).expect("can undo after reject"));
}

#[test]
fn client_op_proofs_evict_oldest_by_recency_and_respect_byte_cap() {
    let room_id = RoomId::of("proof-fifo-cap-room");
    let signing_key = [0x99u8; 32];
    let peer_a = PeerId::new(11);
    let peer_b = PeerId::new(22);

    // 1. Even when signed_records is empty (proof-only frames), newer proofs evict oldest and
    //    are never dropped.
    let mut proof_only = SyncClient::with_peer_id(room_id, peer_b).with_op_proof_limits(2, 1024);
    let mut doc_a = SyncDoc::new(peer_a);
    let mut proofs = Vec::new();
    for i in 1..=4u64 {
        let rec = doc_a
            .set_lww(StateKey::of(&format!("k{i}")), &format!("v{i}"), 10 + i)
            .expect("rec");
        proofs.push(sign_record(&signing_key, room_id, &rec).expect("sign"));
    }
    let frame = SyncFrame::new(
        room_id,
        SyncBody::SyncDelta {
            room_epoch: 0,
            delta: NvCrdtDelta::new(peer_a, VersionVector::new(), Vec::new()),
        },
    )
    .with_proofs(proofs.clone());
    proof_only.handle_sync_frame(frame, 100).expect("proof only");
    assert_eq!(proof_only.op_proof_count(), 2);
    assert!(!proof_only.op_proofs_mut().contains_key(&proofs[0].ops));
    assert!(!proof_only.op_proofs_mut().contains_key(&proofs[1].ops));
    assert!(proof_only.op_proofs_mut().contains_key(&proofs[2].ops));
    assert!(proof_only.op_proofs_mut().contains_key(&proofs[3].ops));

    // 2. End-to-end signed deltas with tight count + byte caps: newest proofs/records survive
    //    eviction and recover recent ops after server rollback.
    let cfg = RoomConfig::new(room_id)
        .with_storage(RoomStorage::App)
        .with_signing_key(signing_key);
    let mut room = Room::with_policy(cfg, AllowAllPolicy, &SystemSyncRandom).expect("room");
    let (sid_a, sid_b) = (SessionId::new(1).expect("s1"), SessionId::new(2).expect("s2"));
    let alice_p = Person::new("a", "A").expect("a");
    let bob_p = Person::new("b", "B").expect("b");
    let mut alice = SyncClient::with_peer_id(room_id, peer_a);
    let mut bob = SyncClient::with_peer_id(room_id, peer_b).with_op_proof_limits(2, 512);
    alice.connect();
    bob.connect();
    let mut out = Vec::new();
    room.handle_sync_frame(Connection::new(sid_a, alice_p.clone(), 10), alice.pop_sync_outbound().expect("ja"), 10).expect("ja");
    room.handle_sync_frame(Connection::new(sid_b, bob_p.clone(), 10), bob.pop_sync_outbound().expect("jb"), 10).expect("jb");
    room.drain_all_outbound(&mut out);
    deliver_pair(&mut out, sid_a, &mut alice, sid_b, &mut bob, 11);

    // Save room snapshot before Alice writes rec.1..rec.4.
    let saved = room.save().expect("save");
    room.confirm_saved(&saved.mark);
    for i in 1..=4u64 {
        let key = StateKey::of(&format!("rec.{i}"));
        alice.set_lww(key, &format!("payload-{i}-abcdef"), 20 + i).expect("set");
        alice.flush_local_deltas();
        while let Some(f) = alice.pop_sync_outbound() {
            room.handle_sync_frame(Connection::new(sid_a, alice_p.clone(), 20 + i), f, 20 + i).expect("a->r");
        }
        room.drain_all_outbound(&mut out);
        deliver_pair(&mut out, sid_a, &mut alice, sid_b, &mut bob, 20 + i);
        assert!(bob.op_proof_count() <= 2);
        assert!(bob.op_proof_bytes() <= 512);
    }

    // Restore server to older state; Bob reconnects, adopts, sets aside Alice's 4 ops, and offers
    // them. Only the 2 newest ops (rec.3, rec.4) still have surviving proofs and MUST recover!
    let mut restored = Room::restore(cfg, AllowAllPolicy, &saved.bytes, 100, &SystemSyncRandom).expect("restore");
    bob.on_transport_lost();
    bob.on_reconnect();
    while let Some(f) = bob.pop_sync_outbound() {
        restored.handle_sync_frame(Connection::new(sid_b, bob_p.clone(), 105), f, 105).expect("b rejoin");
    }
    restored.drain_all_outbound(&mut out);
    for (d, p) in out.drain(..) {
        if d == sid_b {
            bob.handle_sync_frame(dec(&p.payload), 106).expect("b adopt");
        }
    }
    assert!(bob.offer_set_aside());
    while let Some(f) = bob.pop_sync_outbound() {
        restored.handle_sync_frame(Connection::new(sid_b, bob_p.clone(), 110), f, 110).expect("offer");
    }
    assert_eq!(restored.doc().read_lww_str(StateKey::of("rec.1")), None);
    assert_eq!(restored.doc().read_lww_str(StateKey::of("rec.2")), None);
    assert_eq!(restored.doc().read_lww_str(StateKey::of("rec.3")), Some("payload-3-abcdef"));
    assert_eq!(restored.doc().read_lww_str(StateKey::of("rec.4")), Some("payload-4-abcdef"));
}

#[test]
fn handle_offer_rolls_back_doc_atomically_on_mid_offer_apply_error() {
    let (room_id, signing_key) = (RoomId::of("offer-atomic-rollback"), [0x77u8; 32]);
    let cfg = RoomConfig::new(room_id)
        .with_signing_key(signing_key)
        .with_max_doc_bytes(Some(512));
    let mut room = Room::with_policy(cfg, AllowAllPolicy, &SystemSyncRandom).expect("room");
    let (sid_a, sid_b) = (SessionId::new(1).expect("s1"), SessionId::new(2).expect("s2"));
    let (peer_a, peer_b) = (PeerId::new(10), PeerId::new(20));
    let alice_p = Person::new("a", "A").expect("a");
    let bob_p = Person::new("b", "B").expect("b");
    room.handle_sync_frame(Connection::new(sid_a, alice_p, 10), join_frame(room_id, peer_a, 0), 10).expect("ja");
    room.handle_sync_frame(Connection::new(sid_b, bob_p, 10), join_frame(room_id, peer_b, 0), 10).expect("jb");

    // Establish `shared.counter` as a PnCounter slot on the room.
    let (key_ok, key_counter, key_big) = (
        StateKey::of("ok.field"),
        StateKey::of("shared.counter"),
        StateKey::of("big.field"),
    );
    let mut doc_a = SyncDoc::new(peer_a);
    let seed = doc_a.pn_increment(key_counter, 1).expect("inc");
    let mut vv = VersionVector::new();
    vv.observe(seed.op_ids().last());
    room.handle_sync_frame(
        Connection::from(sid_a),
        SyncFrame::new(room_id, SyncBody::SyncDelta { room_epoch: room.room_epoch(), delta: NvCrdtDelta::new(peer_a, vv, vec![seed]) }),
        20,
    ).expect("seed counter");
    let mut out = Vec::new();
    room.drain_all_outbound(&mut out);
    out.clear();
    let vv_before = room.doc().version_vector().clone();

    // 1. Atomic Unit rejection: [r_ok, r_bad] grouped in one signed Unit where r_bad collides with
    //    PnCounter (`SlotKindMismatch`) must reject BOTH records and leave doc state unchanged.
    let mut fake_a = SyncDoc::new(peer_a);
    let _ = fake_a.set_lww(StateKey::of("skip1"), &"x".to_owned(), 25).expect("seq 1");
    let r_ok = fake_a.set_lww(key_ok, &"must-not-stick".to_owned(), 30).expect("seq 2");
    let r_bad = fake_a.set_lww(key_counter, &"wrong-kind".to_owned(), 31).expect("seq 3");
    let p_ok = sign_record(&signing_key, room_id, &r_ok).expect("sign ok");
    let p_bad = sign_record(&signing_key, room_id, &r_bad).expect("sign bad");
    let unit_offer = SyncFrame::new(
        room_id,
        SyncBody::Offer(
            NvCrdtDelta::new(peer_b, VersionVector::new(), vec![r_ok.clone(), r_bad])
                .with_units(vec![Unit { ids: IdSpan::new(r_ok.op_ids().id, 2) }]),
        ),
    )
    .with_proofs(vec![p_ok, p_bad]);
    room.handle_sync_frame(Connection::from(sid_b), unit_offer, 40).expect("unit handled");
    assert_eq!(room.doc().read_lww_str(key_ok), None, "unit rejection must leave key_ok untouched");
    assert_eq!(room.doc().version_vector(), &vv_before, "unit rejection must leave vv untouched");
    room.drain_all_outbound(&mut out);
    let reject_reasons: Vec<SyncRejectReason> = out
        .drain(..)
        .filter_map(|(d, p)| {
            if d == sid_b && p.channel == OutboundChannel::ReliableSync {
                match dec(&p.payload).body {
                    SyncBody::SyncReject { reason, .. } => Some(reason),
                    _ => None,
                }
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        reject_reasons,
        vec![SyncRejectReason::InvalidSchema, SyncRejectReason::InvalidSchema],
        "both records of rejected unit must fail with SlotKindMismatch (InvalidSchema), not Unauthorized"
    );

    // 2. Multi-group error rollback: group 1 (`r_ok`) applies to `self.doc`, then group 2
    //    (`r_big`) trips `SnapshotTooLarge` -> `handle_offer` returns Err AND restores `pre_doc`
    //    so group 1's mutation is completely rolled back.
    let r_big = fake_a.set_lww(key_big, &"Z".repeat(2_048), 32).expect("seq 4");
    let p_big = sign_record(&signing_key, room_id, &r_big).expect("sign big");
    let multi_group_offer = SyncFrame::new(
        room_id,
        SyncBody::Offer(NvCrdtDelta::new(peer_b, VersionVector::new(), vec![r_ok, r_big])),
    )
    .with_proofs(vec![p_ok, p_big]);
    let err = room.handle_sync_frame(Connection::from(sid_b), multi_group_offer, 50);
    assert!(matches!(err, Err(SyncError::SnapshotTooLarge { .. })), "expected SnapshotTooLarge, got {err:?}");
    assert_eq!(room.doc().read_lww_str(key_ok), None, "group 1 mutation must roll back on mid-offer Err");
    assert_eq!(room.doc().read_lww_str(key_big), None, "group 2 mutation must roll back on mid-offer Err");
    assert_eq!(room.doc().version_vector(), &vv_before, "version vector must roll back atomically");
}

#[test]
fn pending_snapshot_clears_on_lifecycle_and_broker_retire_ignores_reserved_peers() {
    let room_id = RoomId::of("lifecycle-and-broker-retire");
    let mut client = SyncClient::with_peer_id(room_id, PeerId::new(7));
    // Feed chunk 0 of 2, then lose transport -> next chunk 1 must NOT complete a stale transfer.
    let chunk0 = SyncFrame::new(
        room_id,
        SyncBody::SnapshotChunk {
            room_epoch: 1,
            transfer_id: 1,
            chunk_index: 0,
            total_chunks: 2,
            total_bytes: 256,
            payload: vec![0xAA; 128],
        },
    );
    client.handle_sync_frame(chunk0, 10).expect("chunk0");
    client.on_transport_lost();
    let chunk1 = SyncFrame::new(
        room_id,
        SyncBody::SnapshotChunk {
            room_epoch: 1,
            transfer_id: 1,
            chunk_index: 1,
            total_chunks: 2,
            total_bytes: 256,
            payload: vec![0xBB; 128],
        },
    );
    // After reset, chunk1 starts a fresh transfer (1/2 received) and returns Ok(()) instead of
    // assembling the discarded transfer's garbage bytes into an error.
    assert!(client.handle_sync_frame(chunk1, 20).is_ok());

    // Remote broker SYNC_FLAG_PEER_RETIRED naming server_peer_id or SEED must not retire them.
    let mut room = Room::with_policy(RoomConfig::new(room_id), AllowAllPolicy, &SystemSyncRandom).expect("room");
    let srv = room.config().server_peer_id;
    let fake_retire = SyncFrame::new(
        room_id,
        SyncBody::SyncDelta {
            room_epoch: room.room_epoch(),
            delta: NvCrdtDelta::new(
                srv,
                VersionVector::new(),
                vec![
                    CrdtRecord::Skipped { ids: IdSpan::new(OpId::new(srv, 1), 1) },
                    CrdtRecord::Skipped { ids: IdSpan::new(OpId::new(PeerId::SEED, 1), 1) },
                ],
            ),
        },
    )
    .with_flags(nativeview_sync::SYNC_FLAG_PEER_RETIRED)
    .encode_bytes()
    .expect("enc");
    let _ = room
        .apply_remote_sync_frame(dec(&fake_retire), &fake_retire, 30)
        .expect("apply remote");
    assert!(!room.is_peer_retired(srv));
    assert!(!room.is_peer_retired(PeerId::SEED));
}
