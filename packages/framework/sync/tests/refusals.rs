//! What happens to operations a room does not pass on: refused ones and ones without effect.

use nativeview_sync::{
    CrdtRecord, MemorySyncHub, NetworkFaults, PeerId, PeerPrincipal, RoomConfig, RoomId,
    RoomPolicy, SessionId, StateKey, SyncClient, SyncRejectReason,
};

const ROOM: RoomId = RoomId::of("refusals");
const OPEN: StateKey = StateKey::of("open");
const LOCKED: StateKey = StateKey::of("locked");

/// Nobody may write the register `LOCKED`.
struct Locked;

impl RoomPolicy for Locked {
    fn validate_record(
        &self,
        _principal: &PeerPrincipal,
        record: &CrdtRecord,
        _people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        match record {
            CrdtRecord::LwwSet { entity_id, .. } if *entity_id == LOCKED.raw() => {
                Err((SyncRejectReason::Unauthorized, "locked"))
            }
            _ => Ok(()),
        }
    }
}

fn hub() -> (MemorySyncHub<Locked>, SessionId, SessionId) {
    let mut hub = MemorySyncHub::with_policy(RoomConfig::new(ROOM), Locked, 7);
    let a = hub.add_client(SyncClient::new(ROOM, PeerId::new(1)));
    let b = hub.add_client(SyncClient::new(ROOM, PeerId::new(2)));
    hub.pump_until_idle(1_000, 10).expect("join");
    (hub, a, b)
}

fn read(hub: &MemorySyncHub<Locked>, sid: SessionId, key: StateKey) -> Option<u32> {
    hub.client(sid).expect("client").doc().read_lww_u32(key)
}

fn write(hub: &mut MemorySyncHub<Locked>, sid: SessionId, key: StateKey, value: u32, now: u64) {
    hub.client_mut(sid)
        .expect("client")
        .set_lww(key, &value, now)
        .expect("write");
}

#[test]
fn refused_operations_leave_no_gap_at_other_peers() {
    let (mut hub, a, b) = hub();
    for i in 0..1_500u32 {
        let now = 2_000 + u64::from(i);
        write(&mut hub, a, LOCKED, i, now);
        write(&mut hub, a, OPEN, i, now);
        hub.pump_until_idle(now, 10).expect("pump");
        assert_eq!(read(&hub, b, OPEN), Some(i), "write {i} did not arrive");
    }
    let version = |sid| {
        hub.client(sid)
            .expect("client")
            .doc()
            .version_vector()
            .clone()
    };
    assert_eq!(version(b).get(PeerId::new(1)), 3_000);
    assert_eq!(read(&hub, a, LOCKED), None);
}

#[test]
fn a_refusal_that_got_lost_is_repeated() {
    let (mut hub, a, b) = hub();
    write(&mut hub, a, LOCKED, 1, 2_000);
    // The write reaches the room, the connection drops before the answer arrives.
    let frame = hub
        .client_mut(a)
        .expect("client")
        .pop_sync_outbound()
        .expect("frame");
    hub.room_mut()
        .handle_sync_frame(a, frame, 2_000)
        .expect("handled");
    let mut lost = Vec::new();
    hub.room_mut().drain_peer_outbound(a, &mut lost);
    assert!(!lost.is_empty());
    hub.partition(a);
    hub.heal(a);
    hub.pump_until_idle(3_000, 20).expect("pump");
    assert_eq!(
        read(&hub, a, LOCKED),
        None,
        "the author keeps a refused value"
    );
    assert_eq!(hub.client(a).expect("client").pending_ack_count(), 0);

    // It was handled once: the next reconnect neither repeats it nor resets anything.
    hub.client_mut(a).expect("client").clear_rejections();
    hub.partition(a);
    hub.heal(a);
    hub.pump_until_idle(4_000, 20).expect("pump");
    assert!(hub.client(a).expect("client").rejections().is_empty());
    let digest = |sid| hub.client(sid).expect("client").doc().canonical_digest();
    assert_eq!(digest(a), digest(b));
}

#[test]
fn offline_overwrites_are_refused_as_one() {
    let (mut hub, a, _b) = hub();
    hub.partition(a);
    hub.client_mut(a).expect("client").on_transport_lost();
    for i in 0..5 {
        write(&mut hub, a, LOCKED, i, 2_000 + u64::from(i));
        write(&mut hub, a, OPEN, i, 2_000 + u64::from(i));
    }
    hub.heal(a);
    hub.pump_until_idle(3_000, 20).expect("pump");
    let client = hub.client(a).expect("client");
    assert_eq!(read(&hub, a, LOCKED), None);
    assert_eq!(read(&hub, a, OPEN), Some(4));
    assert_eq!(client.pending_ack_count(), 0);
    assert!(!client.is_key_pending_ack(OPEN));
    assert!(!client.is_key_pending_ack(LOCKED));
}

#[test]
fn a_returning_peer_does_not_reuse_operation_ids() {
    let (mut hub, a, b) = hub();
    write(&mut hub, a, OPEN, 1, 2_000);
    write(&mut hub, a, OPEN, 2, 2_001);
    hub.pump_until_idle(2_002, 10).expect("pump");
    let _ = hub.disconnect_client(a, 2_003);
    // The same peer starts again without its local state.
    let a = hub.add_client(SyncClient::new(ROOM, PeerId::new(1)));
    hub.pump_until_idle(2_004, 10).expect("pump");
    assert_eq!(read(&hub, a, OPEN), Some(2));
    write(&mut hub, a, OPEN, 3, 2_005);
    hub.pump_until_idle(2_006, 10).expect("pump");
    assert_eq!(read(&hub, b, OPEN), Some(3));
    assert_eq!(
        hub.room().doc().version_vector().get(PeerId::new(1)),
        3,
        "the new write needs an id of its own"
    );
}

#[test]
fn refusals_converge_under_loss_and_reordering() {
    for seed in 1..60u64 {
        let mut hub = MemorySyncHub::with_policy(RoomConfig::new(ROOM), Locked, seed);
        let sids: Vec<SessionId> = (1..=3)
            .map(|p| hub.add_client(SyncClient::new(ROOM, PeerId::new(p))))
            .collect();
        hub.pump_until_idle(1_000, 10).expect("join");
        hub.set_faults(NetworkFaults {
            drop_sync_percent: 25,
            duplicate_sync_percent: 15,
            reorder_sync: true,
            drop_datagram_percent: 0,
        });
        for i in 0..40u32 {
            let now = 2_000 + u64::from(i);
            let sid = sids[(i % 3) as usize];
            write(
                &mut hub,
                sid,
                if i % 2 == 0 { OPEN } else { LOCKED },
                i,
                now,
            );
            hub.pump_until_idle(now, 4).expect("pump");
        }
        hub.set_faults(NetworkFaults::default());
        for round in 0..6 {
            hub.trigger_anti_entropy();
            hub.pump_until_idle(5_000 + round, 20).expect("pump");
        }
        let room = hub.room().doc().canonical_digest();
        for &sid in &sids {
            let client = hub.client(sid).expect("client");
            assert_eq!(read(&hub, sid, LOCKED), None, "seed {seed}");
            assert_eq!(client.doc().canonical_digest(), room, "seed {seed}");
            assert_eq!(client.pending_ack_count(), 0, "seed {seed}");
        }
    }
}

/// A catch-up answers one request. When the document was reset in between, it is not complete.
#[test]
fn a_catch_up_for_an_earlier_version_does_not_hide_missing_operations() {
    let (mut hub, a, b) = hub();
    write(&mut hub, a, OPEN, 1, 2_000);
    hub.pump_until_idle(2_001, 10).expect("pump");
    let client = hub.client_mut(b).expect("client");
    client.enqueue_digest();
    let digest = client.pop_sync_outbound().expect("digest");
    // The room answers the digest, but only after another write.
    write(&mut hub, a, StateKey::of("other"), 5, 2_002);
    hub.pump_until_idle(2_003, 10).expect("pump");
    hub.room_mut()
        .handle_sync_frame(b, digest, 2_004)
        .expect("digest");
    let mut answers = Vec::new();
    hub.room_mut().drain_peer_outbound(b, &mut answers);
    // Meanwhile the client starts over with an empty document.
    let _ = hub.disconnect_client(b, 2_005);
    let mut fresh = SyncClient::new(ROOM, PeerId::new(2));
    for answer in answers {
        let frame = nativeview_sync::SyncFrame::decode(&answer.payload, 1 << 20).expect("frame");
        fresh.handle_sync_frame(frame, 2_006).expect("handled");
    }
    let b = hub.add_client(fresh);
    hub.pump_until_idle(2_007, 10).expect("pump");
    assert_eq!(read(&hub, b, OPEN), Some(1));
}

/// Refuses the list entry 3.
struct NoThree;

impl RoomPolicy for NoThree {
    fn validate_record(
        &self,
        _: &PeerPrincipal,
        record: &CrdtRecord,
        _people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        match record {
            CrdtRecord::RgaInsert { id, .. } if id.seq == 3 => {
                Err((SyncRejectReason::Unauthorized, "not three"))
            }
            _ => Ok(()),
        }
    }
}

/// The first entry is accepted while the second one is on its way, then the third one is refused.
/// Taking that one back must not take the first one along.
#[test]
fn a_refusal_keeps_what_was_accepted_while_more_was_on_its_way() {
    let list = StateKey::of("list");
    for reconnect in [false, true] {
        let mut hub = MemorySyncHub::with_policy(RoomConfig::new(ROOM), NoThree, 7);
        let a = hub.add_client(SyncClient::new(ROOM, PeerId::new(1)));
        hub.pump_until_idle(1_000, 10).expect("join");
        let add = |hub: &mut MemorySyncHub<NoThree>| {
            let client = hub.client_mut(a).expect("client");
            client.rga_push(list, &1i64).expect("push");
        };
        add(&mut hub);
        let first = hub.client_mut(a).expect("client").pop_sync_outbound();
        add(&mut hub);
        // The frame with the second entry gets lost.
        while let Some(lost) = hub.client_mut(a).expect("client").pop_sync_outbound() {
            drop(lost);
        }
        let room = hub.room_mut();
        room.handle_sync_frame(a, first.expect("frame"), 1_001)
            .expect("handled");
        if reconnect {
            // The acknowledgement gets lost as well, and joining again makes up for it.
            room.drain_peer_outbound(a, &mut Vec::new());
            hub.client_mut(a).expect("client").on_transport_lost();
            hub.client_mut(a).expect("client").on_reconnect();
            hub.set_faults(NetworkFaults::default());
        }
        hub.pump_until_idle(1_002, 1).expect("pump");
        add(&mut hub);
        hub.pump_until_idle(1_003, 20).expect("pump");
        hub.trigger_anti_entropy();
        hub.pump_until_idle(1_004, 20).expect("pump");
        let entries = |doc: &nativeview_sync::SyncDoc| -> Vec<u64> {
            let list = doc.read_rga(list).expect("list");
            list.iter_visible().map(|node| node.id.seq).collect()
        };
        assert_eq!(entries(hub.room().doc()), [1, 2]);
        assert_eq!(entries(hub.client(a).expect("client").doc()), [1, 2]);
    }
}
