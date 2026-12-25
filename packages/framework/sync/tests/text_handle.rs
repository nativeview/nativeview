//! Texts through a [`RoomHandle`], the way an application uses them.

mod common;

use common::{RANDOM, ROOM};
use nativeview_sync::text::{PassageState, TextOp};
use nativeview_sync::{
    AllowAllPolicy, CrdtRecord, OutboundChannel, PeerId, PeerPrincipal, Room, RoomConfig,
    RoomHandle, RoomPolicy, SessionId, SyncRejectReason, SyncTextKey,
};

const BODY: SyncTextKey = SyncTextKey::of("body");

fn exchange<P: RoomPolicy>(handle: &RoomHandle, room: &mut Room<P>) {
    let sid = SessionId::new(1).expect("session");
    for _ in 0..8 {
        while let Some(frame) = handle.pop_sync_outbound() {
            room.handle_sync_frame(sid, frame, 5).expect("handled");
        }
        let mut out = Vec::new();
        room.drain_peer_outbound(sid, &mut out);
        for packet in out {
            if packet.channel == OutboundChannel::ReliableSync {
                let taken = handle.ingest_sync_bytes(&packet.payload, 16 << 20, 5);
                taken.expect("ingested");
            }
        }
    }
}

fn joined<P: RoomPolicy>(policy: P) -> (RoomHandle, Room<P>) {
    let mut room = Room::with_policy(RoomConfig::new(ROOM), policy, &RANDOM).expect("room");
    let handle = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
        ROOM,
        PeerId::new(1),
    ));
    handle.with_client_mut(|client| client.connect());
    exchange(&handle, &mut room);
    (handle, room)
}

fn text(handle: &RoomHandle) -> String {
    let read = |doc: &nativeview_sync::SyncDoc| {
        let text = doc.read_text(BODY.state_key());
        text.map_or_else(String::new, |t| t.as_str().to_owned())
    };
    handle.with_doc(|doc| read(doc))
}

#[test]
fn a_passage_of_a_text_nobody_has_written_to_is_known() {
    let handle = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
        ROOM,
        PeerId::new(1),
    ));
    let place = handle.text_passage(BODY, 0..0).expect("passage");
    assert_eq!(handle.text_passage_state(BODY, &place), PassageState::Same);
    let typed = handle.edit_text(BODY, false, |e| e.insert(0, "first"));
    typed.expect("typed");
    let state = handle.text_passage_state(BODY, &place);
    assert_eq!(state, PassageState::Changed);
}

/// Refuses text with an "X" and every undo of a delete.
struct House;

impl RoomPolicy for House {
    fn validate_record(
        &self,
        _: &PeerPrincipal,
        record: &CrdtRecord,
        _people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        match record {
            CrdtRecord::Text { op, .. }
                if matches!(op, TextOp::TakeBack { .. })
                    || op.added_text().any(|text| text.contains('X')) =>
            {
                Err((SyncRejectReason::ConflictRejected, "house rule"))
            }
            _ => Ok(()),
        }
    }
}

#[test]
fn a_refused_edit_leaves_the_history_of_the_handle() {
    let (handle, mut room) = joined(House);
    for (at, piece, joins) in [(0, "first. ", false), (7, "X", false), (7, "abc", true)] {
        let typed = handle.edit_text(BODY, joins, |e| e.insert(at, piece));
        typed.expect("typed");
        exchange(&handle, &mut room);
    }
    assert_eq!(text(&handle), "first. abc");
    // The refused step is gone, and typing on did not join the one before it.
    for left in ["first. ", ""] {
        assert!(handle.undo_text().expect("undo"));
        exchange(&handle, &mut room);
        assert_eq!(text(&handle), left);
    }
    assert!(!handle.undo_text().expect("undo"));
}

#[test]
fn a_refused_undo_stays_the_next_step_of_the_handle() {
    let (handle, mut room) = joined(House);
    for step in 0..2 {
        let edited = handle.edit_text(BODY, false, |e| match step {
            0 => e.insert(0, "word"),
            _ => e.delete(0..4),
        });
        edited.expect("edited");
        exchange(&handle, &mut room);
    }
    for _ in 0..2 {
        assert!(handle.undo_text().expect("undo"));
        exchange(&handle, &mut room);
        assert_eq!(
            (text(&handle), handle.text_history_state()),
            (String::new(), (true, false))
        );
    }
}

#[test]
fn undo_and_redo_through_the_handle_reach_the_room() {
    let (handle, mut room) = joined(AllowAllPolicy);
    let typed = handle.edit_text(BODY, false, |e| e.insert(0, "word"));
    typed.expect("typed");
    for expected in ["word", "", "word"] {
        exchange(&handle, &mut room);
        let doc = room.doc().read_text(BODY.state_key()).expect("text");
        assert_eq!((doc.as_str(), text(&handle).as_str()), (expected, expected));
        if expected == "word" {
            handle.undo_text().expect("undo");
        } else {
            handle.redo_text().expect("redo");
        }
    }
}
