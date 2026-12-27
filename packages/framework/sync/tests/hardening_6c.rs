//! Batch 6C hardening tests: frame work budget DoS defense, signed accepted ops,
//! chunked >16 MiB snapshots (>256 chunks without evicting JoinAck) & mid-chunk reconnect,
//! retired-peer causal gap closure, 10,000-tombstone compaction, orphaned-block notification,
//! and `DirectSyncEngine` collaborative text spec.

use nativeview_crdt::says::About;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, CrdtValue, NvCrdtDelta, OpId, PeerId, Say, VersionVector};
use nativeview_sync::direct::DirectSyncEngine;
use nativeview_sync::spec::{
    SyncAnchorBias, SyncHybrid, SyncMarkExpand, SyncTextOp, SyncValue as SpecValue,
};
use nativeview_sync::wire::{
    SYNC_FLAG_FULL_SNAPSHOT, SYNC_FLAG_TAKEOVER_ADOPTED, SnapshotReassembler,
};
use nativeview_sync::{
    AllowAllPolicy, Connection, MemorySyncHub, OfferProof, PeerPrincipal, PeerRole, People, Room,
    RoomConfig, RoomId, RoomPolicy, RoomStorage, SessionId, StateKey, SyncBody, SyncClient,
    SyncDoc, SyncError, SyncFrame, SyncRejectReason, SystemSyncRandom, TextCommand,
};

fn dec_f(bytes: &[u8]) -> SyncFrame {
    SyncFrame::decode(bytes, nativeview_crdt::MAX_WIRE_BYTES).expect("dec")
}

fn deliver_to(out: &mut Vec<(SessionId, nativeview_sync::OutboundPacket)>, sid: SessionId, client: &mut SyncClient, now_ms: u64) {
    for (d, p) in out.drain(..) {
        if d == sid { client.handle_sync_frame(dec_f(&p.payload), now_ms).expect("deliver"); }
    }
}

fn join_frame(room_id: RoomId, peer_id: PeerId, room_epoch: u32) -> SyncFrame {
    SyncFrame::new(room_id, SyncBody::JoinRoom { last_seq: 0, room_epoch, accept_less: false, peer_id, role: PeerRole::CrdtPeer, version_vector: VersionVector::new() })
}

#[test]
fn quadratic_say_dos_frame_rejected_within_budget() {
    let room_id = RoomId::of("dos-budget-room");
    let mut room = Room::new(RoomConfig::new(room_id).with_max_frame_work_units(10_000), &SystemSyncRandom).expect("room");
    let (sid, peer) = (SessionId::new(1).expect("sid"), PeerId::new(10));
    room.handle_sync_frame(Connection::from(sid), join_frame(room_id, peer, 0), 100).expect("join");

    let slot = nativeview_crdt::says::Slot { namespace: 0, entity: StateKey::of("doc.body").raw() };
    let records: Vec<_> = (1..=2_000u64)
        .map(|seq| CrdtRecord::Say(Say { op: OpId::new(peer, seq), on: false, answers: Vec::new(), about: vec![About { slot, ops: vec![IdSpan::new(OpId::new(PeerId::new(99), 1), 2_000)], chars: Vec::new() }] }))
        .collect();
    let mut vv = VersionVector::new();
    vv.observe(OpId::new(peer, 2_000));
    let frame = SyncFrame::new(room_id, SyncBody::SyncDelta { room_epoch: room.room_epoch(), delta: NvCrdtDelta::new(peer, vv, records) });

    let err = room.handle_sync_frame(Connection::from(sid), frame, 200).expect_err("quadratic frame must be rejected");
    assert!(matches!(err, SyncError::FrameWorkBudgetExceeded { .. }), "unexpected error: {err:?}");
    let mut out = Vec::new();
    room.drain_all_outbound(&mut out);
    assert!(out.iter().any(|(_, pkt)| matches!(dec_f(&pkt.payload).body, SyncBody::SyncReject { reason: SyncRejectReason::RateLimited, .. })));
}

#[test]
fn signed_accepted_ops_verify_provenance_and_reject_tampering() {
    let room_id = RoomId::of("signed-ops-room");
    let key = [0x42u8; 32];
    let mut hub = MemorySyncHub::new(RoomConfig::new(room_id).with_signing_key(key));
    let alice = hub.add_client(SyncClient::with_peer_id(room_id, PeerId::new(1)));
    let bob = hub.add_client(SyncClient::with_peer_id(room_id, PeerId::new(2)));
    hub.pump_until_idle(1_000, 8).expect("join");

    let k = StateKey::of("signed.title");
    hub.client_mut(alice).expect("alice").set_lww(k, &"Verified Origin".to_owned(), 1_010).expect("set_lww");
    hub.pump_until_idle(1_020, 8).expect("sync");

    let valid_record = hub.room().doc().full_delta_since(&VersionVector::new()).records.into_iter().next().expect("record");
    let valid_proof = nativeview_sync::room::auth::sign_record(&key, room_id, &valid_record).expect("sign");

    let mut fresh_room = Room::new(RoomConfig::new(room_id).with_signing_key(key), &SystemSyncRandom).expect("fresh room");
    let (sid_alice, sid, offerer) = (SessionId::new(8).expect("sid a"), SessionId::new(9).expect("sid"), PeerId::new(2));
    fresh_room.handle_sync_frame(Connection::from(sid_alice), join_frame(room_id, PeerId::new(1), 0), 1_990).expect("join alice");
    fresh_room.handle_sync_frame(Connection::from(sid), join_frame(room_id, offerer, 0), 2_000).expect("join fresh");

    let mut vv = VersionVector::new();
    vv.observe(valid_record.op_ids().last());
    let unsigned_offer = SyncFrame::new(room_id, SyncBody::Offer(NvCrdtDelta::new(offerer, vv.clone(), vec![valid_record.clone()])));
    fresh_room.handle_sync_frame(Connection::from(sid), unsigned_offer, 2_010).expect("handled");
    assert_eq!(fresh_room.doc().read_lww_str(k), None);
    let mut forged = valid_proof;
    forged.tag[0] ^= 0xFF;
    let forged_offer = SyncFrame::new(room_id, SyncBody::Offer(NvCrdtDelta::new(offerer, vv.clone(), vec![valid_record.clone()]))).with_proofs(vec![forged]);
    fresh_room.handle_sync_frame(Connection::from(sid), forged_offer, 2_020).expect("handled");
    assert_eq!(fresh_room.doc().read_lww_str(k), None);
    let valid_offer = SyncFrame::new(room_id, SyncBody::Offer(NvCrdtDelta::new(offerer, vv, vec![valid_record]))).with_proofs(vec![valid_proof]);
    fresh_room.handle_sync_frame(Connection::from(sid), valid_offer, 2_030).expect("handled");
    assert_eq!(fresh_room.doc().read_lww_str(k), Some("Verified Origin"));
    let _ = (bob, OfferProof::Verified);
}

#[test]
fn chunked_snapshot_streams_past_256_chunks_without_evicting_join_ack_and_recovers_mid_chunk() {
    let room_id = RoomId::of("chunked-snap-room");
    let cfg = RoomConfig::new(room_id).with_snapshot_chunk_bytes(256).with_max_snapshot_bytes(32 * 1024 * 1024);
    let mut room = Room::new(cfg, &SystemSyncRandom).expect("room");
    for i in 0..320u32 {
        room.doc_mut().set_lww(StateKey::of(&format!("item.{i}")), &format!("payload-{i:03}-{}", "x".repeat(220)), 1_000 + u64::from(i)).expect("seed");
    }
    let sid = SessionId::new(1).expect("sid");
    let mut client = SyncClient::with_peer_id(room_id, PeerId::new(7));
    client.connect();
    room.handle_sync_frame(Connection::from(sid), client.pop_sync_outbound().expect("join"), 2_000).expect("handle join");
    let (mut out, mut drain_calls) = (Vec::new(), 0usize);
    while room.has_pending_outbound() { room.drain_all_outbound(&mut out); drain_calls += 1; assert!(drain_calls < 64); }
    assert!(drain_calls > 1);
    let frames: Vec<SyncFrame> = out.iter().map(|(_, pkt)| dec_f(&pkt.payload)).collect();
    assert!(matches!(frames.first().map(|f| &f.body), Some(SyncBody::JoinAck { .. })));
    assert!(frames.iter().filter(|f| matches!(f.body, SyncBody::SnapshotChunk { .. })).count() > 260);
    for frame in frames.iter().take(3) { client.handle_sync_frame(frame.clone(), 2_010).expect("partial"); }
    assert!(client.doc().read_lww_str(StateKey::of("item.319")).is_none());
    client.on_reconnect();
    room.handle_sync_frame(Connection::from(sid), client.pop_sync_outbound().expect("rejoin"), 2_050).expect("rejoin");
    let mut out2 = Vec::new();
    while room.has_pending_outbound() { room.drain_all_outbound(&mut out2); }
    deliver_to(&mut out2, sid, &mut client, 2_060);
    assert!(client.doc().read_lww_str(StateKey::of("item.319")).is_some_and(|s| s.starts_with("payload-319-")));
}

#[test]
fn snapshot_exceeding_16_mib_streams_and_decodes_cleanly() {
    let (room_id, max_snap) = (RoomId::of("over-16-mib-room"), 32 * 1024 * 1024);
    let (mut doc, block) = (SyncDoc::new(PeerId::new(1)), "Z".repeat(100 * 1024));
    for i in 0..180u32 { doc.set_lww(StateKey::of(&format!("big.{i}")), &block, 1_000 + u64::from(i)).expect("seed"); }
    let delta = doc.full_delta_since(&VersionVector::new());
    let frame = SyncFrame::new(room_id, SyncBody::SyncDelta { room_epoch: 7, delta }).as_catch_up(VersionVector::new());

    let encoded = frame.encode_snapshot(max_snap).expect("encode >16 MiB snapshot");
    assert!(encoded.len() > nativeview_crdt::MAX_WIRE_BYTES, "len={}", encoded.len());
    let chunks = SyncFrame::chunk_snapshot_bytes(room_id, 7, 99, &encoded, 4 * 1024 * 1024, max_snap).expect("chunk");
    assert!(chunks.len() >= 5);

    let (mut reassembler, mut combined) = (None, None);
    for chunk_bytes in chunks {
        let SyncBody::SnapshotChunk { room_epoch, transfer_id, chunk_index, total_chunks, total_bytes, payload } = dec_f(&chunk_bytes).body else { panic!("expected SnapshotChunk"); };
        if let Some(buf) = SnapshotReassembler::push_chunk(&mut reassembler, room_epoch, transfer_id, chunk_index, total_chunks, total_bytes, payload, max_snap).expect("push") { combined = Some(buf); }
    }
    let inner = SyncFrame::decode_snapshot(&combined.expect("reassembled >16 MiB"), max_snap).expect("decode >16 MiB");
    let SyncBody::SyncDelta { delta, .. } = inner.body else { panic!("expected SyncDelta"); };
    assert_eq!(delta.records.len(), 180);
}

#[test]
fn max_doc_bytes_cap_rejects_oversized_writes_atomically() {
    let room_id = RoomId::of("doc-cap-room");
    let mut room = Room::new(RoomConfig::new(room_id).with_max_doc_bytes(Some(512)), &SystemSyncRandom).expect("room");
    let (sid, peer) = (SessionId::new(1).expect("sid"), PeerId::new(1));
    let mut client = SyncClient::with_peer_id(room_id, peer);
    client.connect();
    room.handle_sync_frame(Connection::from(sid), client.pop_sync_outbound().expect("j"), 100).expect("join");
    let mut out = Vec::new();
    room.drain_all_outbound(&mut out);
    deliver_to(&mut out, sid, &mut client, 110);

    // 1. Atomic rollback of mixed batch + real rejected spans + follow-up valid write (no gap stall).
    client.set_lww(StateKey::of("small"), &"ok".to_owned(), 119).expect("small");
    client.set_lww(StateKey::of("big"), &"a".repeat(2_000), 120).expect("big");
    assert!(matches!(room.handle_sync_frame(Connection::from(sid), client.pop_sync_outbound().expect("o"), 130), Err(SyncError::SnapshotTooLarge { .. })));
    assert_eq!(room.doc().read_lww_str(StateKey::of("small")), None);
    room.drain_all_outbound(&mut out);
    deliver_to(&mut out, sid, &mut client, 135);
    assert_eq!((client.doc().read_lww_str(StateKey::of("small")), client.doc().read_lww_str(StateKey::of("big"))), (None, None));

    client.set_lww(StateKey::of("after"), &"ok2".to_owned(), 140).expect("after");
    room.handle_sync_frame(Connection::from(sid), client.pop_sync_outbound().expect("a"), 145).expect("follow-up");
    assert_eq!((room.doc().read_lww_str(StateKey::of("after")), room.doc().version_vector().get(peer)), (Some("ok2"), 3));

    // 2. Overlapping retry containing an already-accepted op + new oversized op must preserve the
    // already-accepted op and refuse ONLY the newly judged op.
    let mut retry_doc = SyncDoc::new(peer);
    let _ = retry_doc.set_lww(StateKey::of("s1"), &"x".to_owned(), 150).expect("1");
    let _ = retry_doc.set_lww(StateKey::of("s2"), &"x".to_owned(), 151).expect("2");
    let accepted_rec = retry_doc.set_lww(StateKey::of("after"), &"ok2".to_owned(), 140).expect("3");
    let huge_rec = retry_doc.set_lww(StateKey::of("huge"), &"z".repeat(2_000), 155).expect("4");
    let mut rvv = VersionVector::new();
    rvv.observe(huge_rec.op_ids().last());
    let retry_frame = SyncFrame::new(room_id, SyncBody::SyncDelta { room_epoch: room.room_epoch(), delta: NvCrdtDelta::new(peer, rvv, vec![accepted_rec, huge_rec]) });
    assert!(matches!(room.handle_sync_frame(Connection::from(sid), retry_frame, 160), Err(SyncError::SnapshotTooLarge { .. })));
    assert_eq!(room.doc().read_lww_str(StateKey::of("after")), Some("ok2"));
    room.drain_all_outbound(&mut out);
    let mut saw_reject = false;
    for (_, pkt) in out.drain(..) {
        if let SyncBody::SyncReject { rejected, .. } = dec_f(&pkt.payload).body {
            assert!(rejected.id.seq >= 4, "must never re-refuse already-accepted seq 3");
            saw_reject = true;
        }
    }
    assert!(saw_reject, "expected at least one SyncReject for seq >= 4");

    // 3. Follow-up valid text insertion authored behind an oversize-refused text insertion must
    // resolve via `keep_place` placement metadata.
    let tkey = StateKey::of("doc.t");
    let mut tdoc = SyncDoc::new(peer);
    for s in 1..=4u64 {
        let _ = tdoc.set_lww(StateKey::of(&format!("pad.{s}")), &"p".to_owned(), 160 + s);
    }
    let big_txt = tdoc.edit_text(tkey, &TextCommand::Insert { at: 0, text: &"b".repeat(800) }, 170).expect("big txt");
    let small_tail = tdoc.edit_text(tkey, &TextCommand::Insert { at: 800, text: "hi" }, 171).expect("tail");
    let mut vv_big = VersionVector::new();
    vv_big.observe(big_txt.op_ids().last());
    let f_big = SyncFrame::new(room_id, SyncBody::SyncDelta { room_epoch: room.room_epoch(), delta: NvCrdtDelta::new(peer, vv_big, vec![big_txt]) });
    assert!(matches!(room.handle_sync_frame(Connection::from(sid), f_big, 175), Err(SyncError::SnapshotTooLarge { .. })));
    let mut vv_tail = VersionVector::new();
    vv_tail.observe(small_tail.op_ids().last());
    let f_tail = SyncFrame::new(room_id, SyncBody::SyncDelta { room_epoch: room.room_epoch(), delta: NvCrdtDelta::new(peer, vv_tail, vec![small_tail]) });
    room.handle_sync_frame(Connection::from(sid), f_tail, 180).expect("tail behind oversize-refused text must resolve via keep_place");
    assert_eq!(room.doc().read_text(tkey).map(|t| t.as_str()), Some("hi"));

    // 4. Real `SyncClient` convergence on sparse >128 disjoint oversized spans (with `RefuseRgaPolicy`
    // so we can also verify ordinary policy refusals vs takeover confirmation below).
    let sparse_room_id = RoomId::of("sparse-converge-room");
    let mut sroom = Room::with_policy(RoomConfig::new(sparse_room_id).with_max_doc_bytes(Some(1_024)), RefuseRgaPolicy, &SystemSyncRandom).expect("sroom");
    let (sid2, peer2) = (SessionId::new(2).expect("sid2"), PeerId::new(22));
    let mut c2 = SyncClient::with_peer_id(sparse_room_id, peer2);
    c2.connect();
    sroom.handle_sync_frame(Connection::from(sid2), c2.pop_sync_outbound().expect("j2"), 190).expect("join2");
    sroom.drain_all_outbound(&mut out);
    deliver_to(&mut out, sid2, &mut c2, 192);
    let shared_k = StateKey::of("shared");
    for i in 0..140u64 {
        c2.set_lww(shared_k, &format!("v{i}"), 200 + i * 2).expect("ok");
        sroom.handle_sync_frame(Connection::from(sid2), c2.pop_sync_outbound().expect("ok out"), 200 + i * 2).expect("accept ok");
        sroom.drain_all_outbound(&mut out);
        deliver_to(&mut out, sid2, &mut c2, 201 + i * 2);
        c2.set_lww(StateKey::of(&format!("sp.{i}")), &"w".repeat(48), 201 + i * 2).expect("sp");
        let _dropped = c2.pop_sync_outbound();
    }
    c2.on_reconnect();
    let mut rejected_seqs = std::collections::BTreeSet::new();
    let (mut rounds, mut t) = (0usize, 1_000u64);
    while rounds < 16 {
        let mut progressed = false;
        while let Some(frame) = c2.pop_sync_outbound() {
            progressed = true;
            match sroom.handle_sync_frame(Connection::from(sid2), frame, t) {
                Ok(()) | Err(SyncError::SnapshotTooLarge { .. }) => {}
                Err(other) => panic!("unexpected sparse server error: {other:?}"),
            }
            t += 1;
        }
        while sroom.has_pending_outbound() {
            sroom.drain_all_outbound(&mut out);
            for (dest, pkt) in out.drain(..) {
                if dest != sid2 { continue; }
                progressed = true;
                let f = dec_f(&pkt.payload);
                if let SyncBody::SyncReject { rejected, .. } = f.body && rejected.id.seq > 0 {
                    rejected_seqs.extend(rejected.id.seq..=rejected.last().seq);
                }
                c2.handle_sync_frame(f, t).expect("c2 step");
                t += 1;
            }
        }
        if !progressed { break; }
        rounds += 1;
    }
    assert!(rounds < 16 && rejected_seqs.len() == 140, "rounds={rounds}, distinct={}", rejected_seqs.len());
    assert!(c2.pop_sync_outbound().is_none(), "client transport must be idle");
    assert_eq!(sroom.doc().version_vector().get(peer2), 280);
    assert_eq!((c2.doc().read_lww_str(shared_k), sroom.doc().read_lww_str(shared_k)), (Some("v139"), Some("v139")));
    for i in 0..140u64 {
        let k = StateKey::of(&format!("sp.{i}"));
        assert_eq!((c2.doc().read_lww_str(k), sroom.doc().read_lww_str(k)), (None, None));
    }

    // 5. Takeover edge cases: (a) dominating join frontier, (b) ordinary policy refusal,
    // (c) second overflow before confirmation, and (d) final clean adoption.
    c2.on_reconnect();
    sroom.handle_sync_frame(Connection::from(sid2), c2.pop_sync_outbound().expect("rj1"), t).expect("rj1");
    sroom.drain_all_outbound(&mut out);
    let mut saw_first_takeover = false;
    for (d, p) in out.drain(..) {
        if d != sid2 { continue; }
        let f = SyncFrame::decode(&p.payload, nativeview_crdt::MAX_WIRE_BYTES).expect("d");
        if matches!(f.body, SyncBody::JoinAck { takes_over: true, .. }) {
            saw_first_takeover = true;
            c2.handle_sync_frame(f, t + 1).expect("join ack only");
            break; // Drop snapshot frame!
        }
    }
    assert!(saw_first_takeover);
    // (a) Original join frontier already dominated `sroom.doc()`, so even a digest matching
    // `sroom.doc().version_vector()` must NOT confirm takeover and must return `NotJoined`.
    let dom_digest = SyncFrame::new(sparse_room_id, SyncBody::SyncDigest { room_epoch: sroom.room_epoch(), sender: peer2, version_vector: sroom.doc().version_vector().clone(), people: 0 });
    sroom.handle_sync_frame(Connection::from(sid2), dom_digest, t + 2).expect("dom digest");
    sroom.drain_all_outbound(&mut out);
    assert!(out.iter().any(|(d, p)| *d == sid2 && matches!(SyncFrame::decode(&p.payload, nativeview_crdt::MAX_WIRE_BYTES).expect("d").body, SyncBody::SyncReject { reason: SyncRejectReason::NotJoined, .. })));
    out.clear();

    // Reconnect and apply the full takeover snapshot, then drop the automatic
    // `SYNC_FLAG_TAKEOVER_ADOPTED` digest to simulate delayed confirmation before policy/overflow.
    c2.on_reconnect();
    sroom.handle_sync_frame(Connection::from(sid2), c2.pop_sync_outbound().expect("rj2"), t + 10).expect("rj2");
    sroom.drain_all_outbound(&mut out);
    assert!(out.iter().any(|(d, p)| *d == sid2 && matches!(dec_f(&p.payload).body, SyncBody::JoinAck { takes_over: true, .. })));
    deliver_to(&mut out, sid2, &mut c2, t + 11);
    let _delayed_adopt = c2.pop_sync_outbound().expect("takeover adopted digest");
    // (b) Trigger a SECOND per-peer refusal overflow (>128 alternating-reason refusals, zero
    // accepted writes) BEFORE confirming takeover: confirming the older marker must NOT clear it.
    for j in 0..65u64 {
        let _ = c2.rga_push(StateKey::of("pol.ov"), &CrdtValue::Utf8("x".into())).expect("rga");
        sroom.handle_sync_frame(Connection::from(sid2), c2.pop_sync_outbound().expect("r"), t + 20 + j * 2).expect("pol");
        c2.set_lww(StateKey::of(&format!("ov.big.{j}")), &"z".repeat(1_500), t + 21 + j * 2).expect("big");
        assert!(matches!(sroom.handle_sync_frame(Connection::from(sid2), c2.pop_sync_outbound().expect("b"), t + 21 + j * 2), Err(SyncError::SnapshotTooLarge { .. })));
        sroom.drain_all_outbound(&mut out);
        deliver_to(&mut out, sid2, &mut c2, t + 21 + j * 2);
    }
    c2.set_lww(shared_k, &"post-takeover".to_owned(), t + 300).expect("post write");
    sroom.handle_sync_frame(Connection::from(sid2), c2.pop_sync_outbound().expect("post out"), t + 301).expect("accept post");
    sroom.drain_all_outbound(&mut out);
    deliver_to(&mut out, sid2, &mut c2, t + 302);
    // Second overflow survived confirmation of older takeover -> reconnect still requires takeover!
    c2.on_reconnect();
    sroom.handle_sync_frame(Connection::from(sid2), c2.pop_sync_outbound().expect("rj3"), t + 310).expect("rj3");
    sroom.drain_all_outbound(&mut out);
    assert!(out.iter().any(|(d, p)| *d == sid2 && matches!(dec_f(&p.payload).body, SyncBody::JoinAck { takes_over: true, .. })));
    deliver_to(&mut out, sid2, &mut c2, t + 311);
    // Deliver explicit `SYNC_FLAG_TAKEOVER_ADOPTED` digest round-tripped through the wire codec
    // (ZERO writes — idle/read-only path even with a dominating original join frontier!).
    let adopt_wire = c2.pop_sync_outbound().expect("adopt digest").encode_bytes().expect("enc adopt");
    let adopt_decoded = dec_f(&adopt_wire);
    assert_ne!(adopt_decoded.flags & SYNC_FLAG_TAKEOVER_ADOPTED, 0, "wire round-trip must preserve TAKEOVER_ADOPTED");
    sroom.handle_sync_frame(Connection::from(sid2), adopt_decoded, t + 315).expect("confirm via adopt digest");
    sroom.drain_all_outbound(&mut out);
    deliver_to(&mut out, sid2, &mut c2, t + 316);
    assert_eq!((c2.doc().read_lww_str(shared_k), sroom.doc().read_lww_str(shared_k)), (Some("post-takeover"), Some("post-takeover")));
    c2.on_reconnect();
    sroom.handle_sync_frame(Connection::from(sid2), c2.pop_sync_outbound().expect("rj4"), t + 330).expect("rj4");
    sroom.drain_all_outbound(&mut out);
    assert!(out.iter().any(|(d, p)| *d == sid2 && matches!(dec_f(&p.payload).body, SyncBody::JoinAck { takes_over: false, .. })));

    // (c) Ordinary policy refusal with ZERO secondary ring overflow (coalesces into back entry)
    // must NOT confirm a pending takeover marker!
    let pol_id = RoomId::of("pol-no-confirm");
    let mut proom = Room::with_policy(RoomConfig::new(pol_id), RefuseRgaPolicy, &SystemSyncRandom).expect("proom");
    let (sid_p, peer_p) = (SessionId::new(4).expect("sidp"), PeerId::new(44));
    let mut cp = SyncClient::with_peer_id(pol_id, peer_p);
    cp.connect();
    proom.handle_sync_frame(Connection::from(sid_p), cp.pop_sync_outbound().expect("jp"), 10).expect("jp");
    proom.drain_all_outbound(&mut out);
    deliver_to(&mut out, sid_p, &mut cp, 11);
    for j in 0..129u64 {
        cp.set_lww(shared_k, &format!("p{j}"), 20 + j * 2).expect("lww");
        proom.handle_sync_frame(Connection::from(sid_p), cp.pop_sync_outbound().expect("l"), 20 + j * 2).expect("ok");
        let _ = cp.rga_push(StateKey::of("pol.deny"), &CrdtValue::Utf8("no".into())).expect("rga");
        proom.handle_sync_frame(Connection::from(sid_p), cp.pop_sync_outbound().expect("r"), 21 + j * 2).expect("refuse");
        proom.drain_all_outbound(&mut out);
        deliver_to(&mut out, sid_p, &mut cp, 21 + j * 2);
    }
    cp.on_reconnect();
    proom.handle_sync_frame(Connection::from(sid_p), cp.pop_sync_outbound().expect("rjp1"), 500).expect("rjp1");
    proom.drain_all_outbound(&mut out);
    assert!(out.iter().any(|(d, p)| *d == sid_p && matches!(dec_f(&p.payload).body, SyncBody::JoinAck { takes_over: true, .. })));
    deliver_to(&mut out, sid_p, &mut cp, 501);
    let _drop_adopt = cp.pop_sync_outbound().expect("drop adopt");
    let _ = cp.rga_push(StateKey::of("pol.deny"), &CrdtValue::Utf8("no2".into())).expect("rga2");
    proom.handle_sync_frame(Connection::from(sid_p), cp.pop_sync_outbound().expect("r2"), 505).expect("pol ok");
    proom.drain_all_outbound(&mut out);
    deliver_to(&mut out, sid_p, &mut cp, 506);
    cp.on_reconnect();
    proom.handle_sync_frame(Connection::from(sid_p), cp.pop_sync_outbound().expect("rjp2"), 510).expect("rjp2");
    proom.drain_all_outbound(&mut out);
    assert!(out.iter().any(|(d, p)| *d == sid_p && matches!(dec_f(&p.payload).body, SyncBody::JoinAck { takes_over: true, .. })), "ordinary policy refusal without new overflow must not confirm takeover");
    out.clear();

    // 6. Combined `deferred_policy_tail` + oversized rollback: must NOT apply full `session_cover`
    // over unjudged tail ops and MUST raise `needs_digest` (`SyncDigest`).
    let combo_id = RoomId::of("combo-defer-oversize");
    let mut croom = Room::with_policy(RoomConfig::new(combo_id).with_max_doc_bytes(Some(1_024)), RefuseRgaPolicy, &SystemSyncRandom).expect("croom");
    let (sid3, peer3) = (SessionId::new(3).expect("sid3"), PeerId::new(33));
    croom.handle_sync_frame(Connection::from(sid3), join_frame(combo_id, peer3, 0), 100).expect("join3");
    croom.drain_all_outbound(&mut out);
    out.clear();
    let mut cdoc = SyncDoc::new(peer3);
    let mut recs = Vec::with_capacity(260);
    for i in 0..130u64 {
        recs.push(cdoc.set_lww(StateKey::of(&format!("ck.{i}")), &"x".repeat(32), 110 + i * 2).expect("lww"));
        recs.push(cdoc.rga_push(StateKey::of("deny.list"), &CrdtValue::Utf8("v".into())).expect("rga").1);
    }
    let combo_frame = SyncFrame::new(combo_id, SyncBody::SyncDelta { room_epoch: croom.room_epoch(), delta: NvCrdtDelta::new(peer3, cdoc.version_vector().clone(), recs) }).with_flags(SYNC_FLAG_FULL_SNAPSHOT);
    assert!(matches!(croom.handle_sync_frame(Connection::from(sid3), combo_frame, 500), Err(SyncError::SnapshotTooLarge { .. })));
    let observed = croom.doc().version_vector().get(peer3);
    assert!(observed > 0 && observed < 260, "unjudged tail must not be observed via session_cover: {observed}");
    croom.drain_all_outbound(&mut out);
    assert!(out.iter().any(|(d, p)| *d == sid3 && matches!(SyncFrame::decode(&p.payload, nativeview_crdt::MAX_WIRE_BYTES).expect("d").body, SyncBody::SyncDigest { .. })));

    // 7. Low-gap-budget ordinary deferred delta with existing ahead-of-gap range rolls back
    // atomically without mutating doc/refusals or dropping tracked gaps, and requests digest.
    let gap_id = RoomId::of("low-gap-defer");
    let mut groom = Room::with_policy(RoomConfig::new(gap_id).with_max_out_of_order_gaps(1), RefuseRgaPolicy, &SystemSyncRandom).expect("groom");
    let (sid_g, peer_g) = (SessionId::new(5).expect("sidg"), PeerId::new(55));
    groom.handle_sync_frame(Connection::from(sid_g), join_frame(gap_id, peer_g, 0), 10).expect("jg");
    groom.drain_all_outbound(&mut out);
    out.clear();
    let mut gdoc = SyncDoc::new(peer_g);
    let _lost1 = gdoc.set_lww(StateKey::of("gk.lost1"), &"x".to_owned(), 20).expect("1");
    let mut bridge = Vec::with_capacity(258);
    for i in 0..129u64 {
        bridge.push(gdoc.set_lww(StateKey::of(&format!("gk.{i}")), &"v".to_owned(), 30 + i * 2).expect("l"));
        bridge.push(gdoc.rga_push(StateKey::of("gd"), &CrdtValue::Utf8("n".into())).expect("r").1);
    }
    let ahead_260 = gdoc.set_lww(StateKey::of("gk.260"), &"keep".to_owned(), 400).expect("260");
    let mut gvv = VersionVector::new();
    gvv.observe(ahead_260.op_ids().last());
    groom.handle_sync_frame(Connection::from(sid_g), SyncFrame::new(gap_id, SyncBody::SyncDelta { room_epoch: groom.room_epoch(), delta: NvCrdtDelta::new(peer_g, gvv.clone(), vec![ahead_260]) }), 410).expect("seed 260");
    groom.handle_sync_frame(Connection::from(sid_g), SyncFrame::new(gap_id, SyncBody::SyncDelta { room_epoch: groom.room_epoch(), delta: NvCrdtDelta::new(peer_g, gvv, bridge) }), 420).expect("defer atomically");
    assert_eq!((groom.doc().read_lww_str(StateKey::of("gk.0")), groom.doc().read_lww_str(StateKey::of("gk.260"))), (None, Some("keep")));
    assert_eq!(groom.doc().version_vector().get(peer_g), 0);
    groom.drain_all_outbound(&mut out);
    assert!(out.iter().any(|(d, p)| *d == sid_g && matches!(SyncFrame::decode(&p.payload, nativeview_crdt::MAX_WIRE_BYTES).expect("d").body, SyncBody::SyncDigest { .. })));
    out.clear();

    // 8a. Coalescing (non-evicting) post-snapshot gap refusal survives delayed takeover
    // confirmation with `takes_over: false` + `SyncReject`, AND save/restore preserves overflow
    // & `has_unsaved_changes()` detects above-gap causal + refusal mutations.
    let ag_id = RoomId::of("above-gap-overflow");
    let mut ag_room = Room::with_policy(RoomConfig::new(ag_id).with_storage(RoomStorage::App), RefuseRgaPolicy, &SystemSyncRandom).expect("ag");
    let (sid_ag, peer_ag) = (SessionId::new(6).expect("sidag"), PeerId::new(66));
    let mut c_ag = SyncClient::with_peer_id(ag_id, peer_ag);
    c_ag.connect();
    ag_room.handle_sync_frame(Connection::from(sid_ag), c_ag.pop_sync_outbound().expect("jag"), 10).expect("jag");
    ag_room.drain_all_outbound(&mut out);
    deliver_to(&mut out, sid_ag, &mut c_ag, 11);
    let saved0 = ag_room.save().expect("save0");
    ag_room.confirm_saved(&saved0.mark);
    assert!(!ag_room.has_unsaved_changes());
    let deny_k = StateKey::of("ag.deny");
    let _ = c_ag.rga_push(deny_k, &CrdtValue::Utf8("gap1".into())).expect("gap1");
    let gap1_frame = c_ag.pop_sync_outbound().expect("g1"); // seq 1
    let _ = c_ag.rga_push(deny_k, &CrdtValue::Utf8("gap2".into())).expect("gap2");
    let _drop_gap2 = c_ag.pop_sync_outbound(); // seq 2: unseen inside gap until after snapshot!
    for i in 0..130u64 {
        c_ag.set_lww(StateKey::of(&format!("ag.ok.{i}")), &format!("ok{i}"), 30 + i * 2).expect("ok");
        ag_room.handle_sync_frame(Connection::from(sid_ag), c_ag.pop_sync_outbound().expect("o"), 30 + i * 2).expect("ok");
        let _ = c_ag.rga_push(deny_k, &CrdtValue::Utf8("bad".into())).expect("bad");
        ag_room.handle_sync_frame(Connection::from(sid_ag), c_ag.pop_sync_outbound().expect("b"), 31 + i * 2).expect("ref");
        ag_room.drain_all_outbound(&mut out);
        out.clear();
    }
    assert!(ag_room.has_unsaved_changes(), "above-gap + refusal mutations must mark room dirty");
    // Deliver seq 1 BEFORE snapshot so ring back entry is `(seq 1, Unauthorized)`.
    ag_room.handle_sync_frame(Connection::from(sid_ag), gap1_frame, 390).expect("refuse seq1");
    ag_room.drain_all_outbound(&mut out);
    out.clear();
    c_ag.set_lww(StateKey::of("post.263"), &"after".to_owned(), 400).expect("263");
    let _drop_263 = c_ag.pop_sync_outbound();
    // Save & restore room before takeover: overflow recovery MUST survive restart!
    let saved_ov = ag_room.save().expect("save ov");
    let mut ag_room = Room::restore(RoomConfig::new(ag_id), RefuseRgaPolicy, &saved_ov.bytes, 450, &SystemSyncRandom).expect("restore ov");
    c_ag.on_reconnect();
    ag_room.handle_sync_frame(Connection::from(sid_ag), c_ag.pop_sync_outbound().expect("rj"), 500).expect("rj");
    ag_room.drain_all_outbound(&mut out);
    assert!(out.iter().any(|(d, p)| *d == sid_ag && matches!(dec_f(&p.payload).body, SyncBody::JoinAck { takes_over: true, .. })), "overflow must survive save/restore");
    deliver_to(&mut out, sid_ag, &mut c_ag, 501);
    // Hold `TAKEOVER_ADOPTED`, deliver `gap_resend` so `seq 2` coalesces into `(seq 1, Unauthorized)`
    // (ZERO ring eviction, bumps `generation > snapshot_gen`), drop its refusal, then deliver delayed confirmation.
    let delayed_adopt = c_ag.pop_sync_outbound().expect("delayed adopt");
    ag_room.handle_sync_frame(Connection::from(sid_ag), c_ag.pop_sync_outbound().expect("resend"), 505).expect("judge gap2");
    ag_room.drain_all_outbound(&mut out);
    out.clear();
    ag_room.handle_sync_frame(Connection::from(sid_ag), delayed_adopt, 506).expect("confirm delayed");
    ag_room.drain_all_outbound(&mut out);
    deliver_to(&mut out, sid_ag, &mut c_ag, 507);
    assert_eq!(ag_room.doc().version_vector().get(peer_ag), 263);
    while c_ag.pop_sync_outbound().is_some() {} // Drop pre-reconnect queue on simulated link drop.
    c_ag.on_reconnect();
    let rj2 = c_ag.pop_sync_outbound().expect("rj2");
    assert!(matches!(rj2.body, SyncBody::JoinRoom { .. }), "expected explicit JoinRoom");
    ag_room.handle_sync_frame(Connection::from(sid_ag), rj2, 510).expect("rj2");
    ag_room.drain_all_outbound(&mut out);
    assert!(out.iter().any(|(d, p)| *d == sid_ag && matches!(dec_f(&p.payload).body, SyncBody::JoinAck { takes_over: false, .. })));
    assert!(out.iter().any(|(d, p)| *d == sid_ag && matches!(dec_f(&p.payload).body, SyncBody::SyncReject { rejected, reason: SyncRejectReason::Unauthorized, .. } if rejected.id.seq <= 2 && rejected.last().seq >= 2)));
    deliver_to(&mut out, sid_ag, &mut c_ag, 511);
    for step in 0..4u64 {
        let Some(f) = c_ag.pop_sync_outbound() else { break; };
        ag_room.handle_sync_frame(Connection::from(sid_ag), f, 512 + step).expect("quiesce");
        ag_room.drain_all_outbound(&mut out);
        deliver_to(&mut out, sid_ag, &mut c_ag, 512 + step);
    }
    assert_eq!((c_ag.doc().read_rga_visible_ids(deny_k).map_or(0, |s| s.len()), ag_room.doc().read_rga_visible_ids(deny_k).map_or(0, |s| s.len())), (0, 0));
    assert_eq!((c_ag.doc().read_lww_str(StateKey::of("post.263")), ag_room.doc().read_lww_str(StateKey::of("post.263"))), (Some("after"), Some("after")));

    // 9. Single coalesced `Text` record splitting into 140 (>128) disjoint refused spans makes
    // bounded progress across 2 rounds with zero livelock.
    let sp_id = RoomId::of("split-text-progress");
    let mut sp_room = Room::with_policy(RoomConfig::new(sp_id).with_max_out_of_order_gaps(256), RefuseTextPolicy, &SystemSyncRandom).expect("sp");
    let (sid_t, peer_t) = (SessionId::new(7).expect("sidt"), PeerId::new(77));
    sp_room.handle_sync_frame(Connection::from(sid_t), join_frame(sp_id, peer_t, 0), 10).expect("jt");
    sp_room.drain_all_outbound(&mut out);
    out.clear();
    let skips: Vec<CrdtRecord> = (1..=140u64).map(|i| CrdtRecord::Skipped { ids: IdSpan::new(OpId::new(peer_t, i * 2), 1) }).collect();
    let mut svv = VersionVector::new();
    svv.observe(OpId::new(peer_t, 280));
    sp_room.handle_sync_frame(Connection::from(sid_t), SyncFrame::new(sp_id, SyncBody::SyncDelta { room_epoch: sp_room.room_epoch(), delta: NvCrdtDelta::new(peer_t, svv.clone(), skips) }), 20).expect("seed even skips");
    let mut td = SyncDoc::new(peer_t);
    let coalesced_txt = td.edit_text(StateKey::of("txt.split"), &TextCommand::Insert { at: 0, text: &"a".repeat(280) }, 30).expect("txt");
    let txt_frame = SyncFrame::new(sp_id, SyncBody::SyncDelta { room_epoch: sp_room.room_epoch(), delta: NvCrdtDelta::new(peer_t, svv, vec![coalesced_txt]) });
    sp_room.handle_sync_frame(Connection::from(sid_t), txt_frame.clone(), 40).expect("round 1");
    assert_eq!(sp_room.doc().version_vector().get(peer_t), 256, "round 1 must refuse first 128 odd slices (1..=255) closing through 256");
    sp_room.drain_all_outbound(&mut out);
    out.clear();
    sp_room.handle_sync_frame(Connection::from(sid_t), txt_frame, 50).expect("round 2");
    assert_eq!(sp_room.doc().version_vector().get(peer_t), 280, "round 2 must refuse remaining 12 slices and reach 280");
}

#[test]
fn retire_peer_closes_causal_gaps_and_persists_across_save_restore() {
    let room_id = RoomId::of("retire-peer-room");
    let mut room = Room::new(RoomConfig::new(room_id).with_storage(RoomStorage::App), &SystemSyncRandom).expect("room");
    let (sid_a, peer_a) = (SessionId::new(1).expect("sid"), PeerId::new(10));
    room.handle_sync_frame(Connection::from(sid_a), join_frame(room_id, peer_a, 0), 100).expect("join A");

    let k = StateKey::of("gap.text");
    let mut doc_a = SyncDoc::new(peer_a);
    let r1 = doc_a.edit_text(k, &TextCommand::Insert { at: 0, text: "a" }, 110).expect("r1");
    let _r2 = doc_a.set_lww(StateKey::of("g2"), &2i64, 111).expect("r2");
    let _r3 = doc_a.set_lww(StateKey::of("g3"), &3i64, 112).expect("r3");
    let _r4 = doc_a.set_lww(StateKey::of("g4"), &4i64, 113).expect("r4");
    let r5 = doc_a.set_lww(StateKey::of("g5"), &5i64, 114).expect("r5");
    let mut vv = VersionVector::new();
    vv.observe(r5.op_ids().last());
    let frame = SyncFrame::new(room_id, SyncBody::SyncDelta { room_epoch: room.room_epoch(), delta: NvCrdtDelta::new(peer_a, vv, vec![r1, r5]) });
    room.handle_sync_frame(Connection::from(sid_a), frame, 120).expect("apply out-of-order");
    assert_eq!(room.doc().version_vector().get(peer_a), 1);

    assert!(!room.retire_peer(peer_a, 130).expect("retire").is_empty());
    assert_eq!(room.doc().version_vector().get(peer_a), 5);
    assert!(room.has_unsaved_changes());

    let saved = room.save().expect("save");
    let mut restored = Room::restore(RoomConfig::new(room_id), AllowAllPolicy, &saved.bytes, 200, &SystemSyncRandom).expect("restore");
    let epoch = restored.room_epoch();
    let err = restored.handle_sync_frame(Connection::from(sid_a), join_frame(room_id, peer_a, epoch), 210).expect_err("retired peer cannot rejoin");
    assert!(matches!(err, SyncError::Unauthorized(_)) && restored.is_peer_retired(peer_a));

    // Save/restore under `max_out_of_order_gaps = 1` when a refused op (seq 3) bridges two
    // accepted ops (seqs 2 & 4) ahead of missing seq 1 into one persisted range `2..=4`.
    let rid1 = RoomId::of("restore-gap1-bridged");
    let cfg1 = RoomConfig::new(rid1).with_storage(RoomStorage::App).with_max_out_of_order_gaps(1);
    let mut r1 = Room::with_policy(cfg1.clone(), RefuseRgaPolicy, &SystemSyncRandom).expect("r1");
    let (s1, p1) = (SessionId::new(2).expect("s1"), PeerId::new(11));
    r1.handle_sync_frame(Connection::from(s1), join_frame(rid1, p1, 0), 10).expect("j1");
    let mut d1 = SyncDoc::new(p1);
    let _lost = d1.set_lww(StateKey::of("g.1"), &"x".to_owned(), 11).expect("1");
    let a2 = d1.set_lww(StateKey::of("g.2"), &"v2".to_owned(), 12).expect("2");
    let ref3 = d1.rga_push(StateKey::of("g.deny"), &CrdtValue::Utf8("no".into())).expect("3").1;
    let a4 = d1.set_lww(StateKey::of("g.4"), &"v4".to_owned(), 14).expect("4");
    let mut vv1 = VersionVector::new();
    vv1.observe(a4.op_ids().last());
    r1.handle_sync_frame(Connection::from(s1), SyncFrame::new(rid1, SyncBody::SyncDelta { room_epoch: r1.room_epoch(), delta: NvCrdtDelta::new(p1, vv1, vec![a2, ref3, a4]) }), 20).expect("apply 2..4");
    let saved1 = r1.save().expect("save gap1");
    let restored1 = Room::restore(cfg1, RefuseRgaPolicy, &saved1.bytes, 30, &SystemSyncRandom).expect("restore gap1 must not trip gap budget");
    assert_eq!((restored1.doc().version_vector().get(p1), restored1.doc().read_lww_str(StateKey::of("g.2")), restored1.doc().read_lww_str(StateKey::of("g.4"))), (0, Some("v2"), Some("v4")));
}

#[test]
fn tombstone_compaction_reduces_10k_deleted_chars_snapshot() {
    let room_id = RoomId::of("compact-10k-room");
    let mut hub = MemorySyncHub::new(RoomConfig::new(room_id));
    let alice = hub.add_client(SyncClient::with_peer_id(room_id, PeerId::new(1)));
    let bob = hub.add_client(SyncClient::with_peer_id(room_id, PeerId::new(2)));
    hub.pump_until_idle(1_000, 8).expect("join");

    let key = StateKey::of("doc.long");
    hub.client_mut(alice).expect("alice").edit_text(key, &TextCommand::Insert { at: 0, text: "kept" }, 1_005).expect("anchor");
    let payload = "a".repeat(10_000);
    hub.client_mut(alice).expect("alice").edit_text(key, &TextCommand::Insert { at: 4, text: &payload }, 1_010).expect("insert 10k");
    hub.pump_until_idle(1_015, 16).expect("sync insert 10k");
    hub.client_mut(alice).expect("alice").edit_text(key, &TextCommand::Delete(4..10_004), 1_020).expect("delete 10k");
    hub.pump_until_idle(1_040, 16).expect("sync delete 10k");

    let before_bytes = hub.room().doc().full_delta_since(&VersionVector::new()).encode().expect("encode before").len();
    assert!(before_bytes > 10_000);

    let stable = hub.room().doc().version_vector().clone();
    let stats = hub.room_mut().doc_mut().compact(&stable);
    assert!(stats.text.removed_chars >= 10_000);

    let after_bytes = hub.room().doc().full_delta_since(&VersionVector::new()).encode().expect("encode after").len();
    assert!(after_bytes * 5 < before_bytes, "expected >=5x reduction: before={before_bytes}, after={after_bytes}");
    assert_eq!(hub.room().doc().read_text(key).map(|t| t.as_str()), Some("kept"));
    let _ = bob;
}

struct RefuseRgaPolicy;
impl RoomPolicy for RefuseRgaPolicy {
    fn validate_record(&self, _: &PeerPrincipal, _: &SyncDoc, record: &CrdtRecord, _: &People) -> Result<(), (SyncRejectReason, &'static str)> {
        if matches!(record, CrdtRecord::RgaInsert { .. }) { Err((SyncRejectReason::Unauthorized, "rga forbidden")) } else { Ok(()) }
    }
}

struct RefuseTextPolicy;
impl RoomPolicy for RefuseTextPolicy {
    fn validate_record(&self, _: &PeerPrincipal, _: &SyncDoc, record: &CrdtRecord, _: &People) -> Result<(), (SyncRejectReason, &'static str)> {
        if matches!(record, CrdtRecord::Text { .. }) { Err((SyncRejectReason::Unauthorized, "text forbidden")) } else { Ok(()) }
    }
}

#[test]
fn orphaned_text_notification_surfaced_on_rejected_block_op() {
    let room_id = RoomId::of("orphan-room");
    let mut hub = MemorySyncHub::with_policy(RoomConfig::new(room_id), RefuseRgaPolicy, 1);
    let alice = hub.add_client(SyncClient::with_peer_id(room_id, PeerId::new(1)));
    hub.pump_until_idle(1_000, 8).expect("join");

    let (doc_key, text_key) = (StateKey::of("doc.log"), StateKey::of("doc.block.1"));
    let op_id = hub.client_mut(alice).expect("alice").rga_push(doc_key, &CrdtValue::Utf8("block".into())).expect("push");
    hub.client_mut(alice).expect("alice").watch_block_text(op_id, text_key);
    hub.client_mut(alice).expect("alice").edit_text(text_key, &TextCommand::Insert { at: 0, text: "recoverable words" }, 1_015).expect("text");
    hub.pump_until_idle(1_020, 8).expect("sync");

    let orphans = hub.client_mut(alice).expect("alice").take_orphaned_texts();
    assert_eq!(orphans.len(), 1);
    assert_eq!((orphans[0].block_op, orphans[0].text_key, orphans[0].reason), (op_id, text_key, SyncRejectReason::Unauthorized));
    assert_eq!(orphans[0].text, "recoverable words");
}

#[test]
fn direct_sync_engine_text_spec_roundtrip() {
    let mut engine = DirectSyncEngine::new();
    let room = engine.create_room("text-spec").expect("create room");
    let key = "notes.body";

    let rev1 = engine.text_edit(room, key, vec![SyncTextOp::Insert { at: 0, text: "hello world".into() }], false, 100).expect("insert");
    assert_eq!(engine.text_read(room, key).expect("read"), "hello world");
    let anchor = engine.text_anchor(room, key, 6, SyncAnchorBias::After).expect("anchor");
    let _rev2 = engine.text_edit(room, key, vec![SyncTextOp::Insert { at: 0, text: "say ".into() }], false, 110).expect("prefix");
    assert_eq!(engine.text_read(room, key).expect("read"), "say hello world");
    let resolved = engine.text_resolve_anchor(room, key, anchor).expect("resolve").expect("pos");
    assert_eq!((resolved.offset, resolved.gone), (10, false));
    let _rev3 = engine.text_edit(room, key, vec![SyncTextOp::Mark { start: 4, end: 9, kind: 1, expand: SyncMarkExpand::After, value: Some(SpecValue::Bool(true)) }], false, 120).expect("mark");
    let marks = engine.text_marks(room, key, 0, 15).expect("marks");
    assert_eq!((marks.len(), marks[0].expand), (1, SyncMarkExpand::After));
    assert!(!engine.text_changes_since(room, key, rev1).expect("changes").changes.is_empty());
    assert!(engine.text_can_undo(room).expect("can_undo") && engine.text_undo(room, 130).expect("undo"));
    assert!(engine.text_can_redo(room).expect("can_redo") && engine.text_redo(room, 140).expect("redo"));
}
