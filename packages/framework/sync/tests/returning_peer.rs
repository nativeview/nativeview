//! A peer that starts again without its local state and works before it is connected. The room knows
//! its old operations, so the new ones must not take their ids.

mod common;

use common::{BODY, Desk, ROOM};
use nativeview_sync::text::{MarkExpand, MarkKind, TextHistory};
use nativeview_sync::{
    AllowAllPolicy, CrdtValue, PeerId, SessionId, StateKey, SyncClient, SyncError, TextCommand,
};

const BOLD: MarkKind = MarkKind::new(1, MarkExpand::After);
const TITLE: StateKey = StateKey::of("title");
const LIST: StateKey = StateKey::of("list");
const LIKES: StateKey = StateKey::of("likes");
const VIEWS: StateKey = StateKey::of("views");

type Room = Desk<AllowAllPolicy>;

/// Peer 1 worked in the room before and is gone; peer 2 is still there.
fn left_by_one() -> (Room, SessionId) {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.edit(
        a,
        &TextCommand::Insert {
            at: 0,
            text: "old text",
        },
    );
    let client = desk.client(a);
    client.set_lww(TITLE, &1u32, 1_001).expect("write");
    client.rga_push(LIST, &1u32).expect("push");
    client.pn_increment(LIKES, 5).expect("count");
    client.pn_decrement(LIKES, 2).expect("count");
    client.gcounter_increment(VIEWS, 7).expect("count");
    desk.pump();
    let now = desk.now;
    desk.hub.disconnect_client(a, now).expect("gone");
    (desk, b)
}

fn settle(desk: &mut Room) {
    for _ in 0..3 {
        desk.pump();
        desk.hub.trigger_anti_entropy();
    }
    desk.pump();
}

fn assert_same(desk: &Room, sids: &[SessionId]) {
    let room = desk.hub.room().doc();
    for &sid in sids {
        let client = desk.hub.client(sid).expect("client");
        assert_eq!(client.doc().canonical_digest(), room.canonical_digest());
        assert_eq!(client.doc().version_vector(), room.version_vector());
        assert_eq!(client.pending_ack_count(), 0);
        assert!(client.rejections().is_empty());
        let text = client.doc().read_text(BODY).expect("text");
        text.check_invariants();
        assert_eq!(text.waiting_ops(), 0);
    }
}

#[test]
fn text_typed_before_joining_arrives() {
    let (mut desk, b) = left_by_one();
    let mut fresh = SyncClient::new(ROOM, PeerId::new(1));
    let new = TextCommand::Insert { at: 0, text: "NEW" };
    fresh.edit_text(BODY, &new, 2_000).expect("edit");
    let a = desk.hub.add_client(fresh);
    settle(&mut desk);
    for text in [desk.text(a), desk.text(b), desk.room_text()] {
        assert!(text.contains("NEW") && text.contains("old text"), "{text}");
    }
    assert_same(&desk, &[a, b]);
    // Still the same author, with ids nobody has used.
    let spans: Vec<_> = desk.room_seq().visible_spans().collect();
    assert!(spans.iter().all(|s| s.id.peer == PeerId::new(1)));
    desk.edit(
        a,
        &TextCommand::Insert {
            at: 0,
            text: "more ",
        },
    );
    desk.pump();
    assert!(desk.text(b).starts_with("more "));
    assert_same(&desk, &[a, b]);
}

#[test]
fn every_kind_of_edit_made_before_joining_arrives_once() {
    let (mut desk, b) = left_by_one();
    let mut fresh = SyncClient::new(ROOM, PeerId::new(1));
    let mut history: TextHistory = TextHistory::new();
    let mut edit = |client: &mut SyncClient, command: &TextCommand<'_>| {
        let edit = client.edit_text(BODY, command, 2_000).expect("edit");
        history.record([edit.expect("edit").entry(())], false);
    };
    edit(
        &mut fresh,
        &TextCommand::Insert {
            at: 0,
            text: "one two three",
        },
    );
    edit(&mut fresh, &TextCommand::Delete(3..7));
    let bold = TextCommand::Mark {
        range: 0..3,
        kind: BOLD,
        value: Some(CrdtValue::Bool(true)),
    };
    edit(&mut fresh, &bold);
    fresh.set_lww(TITLE, &2u32, 9_000).expect("write");
    let first = fresh.rga_push(LIST, &2u32).expect("push");
    fresh
        .rga_insert_after(LIST, Some(first), &3u32)
        .expect("push");
    let gone = fresh.rga_push(LIST, &4u32).expect("push");
    fresh.rga_delete(LIST, gone).expect("delete");
    fresh.pn_increment(LIKES, 10).expect("count");
    fresh.pn_decrement(LIKES, 1).expect("count");
    fresh.gcounter_increment(VIEWS, 1).expect("count");
    let a = desk.hub.add_client(fresh);
    settle(&mut desk);
    assert_same(&desk, &[a, b]);

    let doc = desk.hub.room().doc();
    assert_eq!(doc.read_lww_u32(TITLE), Some(2));
    let list: Vec<_> = doc.read_rga(LIST).expect("list").iter_visible().collect();
    assert_eq!(list.len(), 3);
    // 5 - 2 from before, 10 - 1 now.
    assert_eq!(doc.read_pn_counter(LIKES), Some(12));
    assert_eq!(doc.read_g_counter(VIEWS), Some(8));
    assert!(desk.text(b).contains("one three"));
    assert_eq!(desk.room_seq().mark_spans().len(), 1);

    // The undo steps of that work still mean it.
    let shift = desk.client(a).take_renumbered().expect("renumbered");
    history.renumber(&shift);
    assert!(desk.client(a).take_renumbered().is_none());
    for expected in ["one three", "one two three", ""] {
        let now = desk.now;
        let acted: Result<bool, SyncError> = history.undo(|((), undo)| {
            let edit = desk
                .client(a)
                .edit_text(BODY, &TextCommand::Revert(undo), now)?;
            Ok(edit.map(|e| e.entry(())))
        });
        assert_eq!(acted, Ok(true));
        desk.pump();
        let text = desk.text(b);
        assert_eq!(text.replace("old text", ""), expected);
    }
    assert!(desk.room_seq().mark_spans().is_empty());
    assert_same(&desk, &[a, b]);
}

#[test]
fn a_peer_that_kept_its_state_keeps_its_ids() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.edit(
        a,
        &TextCommand::Insert {
            at: 0,
            text: "kept",
        },
    );
    desk.pump();
    desk.hub.partition(a);
    desk.client(a).on_transport_lost();
    desk.edit(
        a,
        &TextCommand::Insert {
            at: 4,
            text: " offline",
        },
    );
    desk.hub.heal(a);
    settle(&mut desk);
    assert!(desk.client(a).take_renumbered().is_none());
    assert_eq!(desk.text(b), "kept offline");
    assert_eq!(desk.room_seq().run_count(), 1);
    assert_same(&desk, &[a, b]);
}

/// The frame with "x" got lost together with the peer's state; "yz", typed behind it, arrived.
#[test]
fn what_the_room_knows_behind_a_gap_is_neither_lost_nor_overwritten() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.edit(b, &TextCommand::Insert { at: 0, text: "[]" });
    desk.pump();
    desk.edit(a, &TextCommand::Insert { at: 1, text: "x" });
    desk.client(a).pop_sync_outbound().expect("lost frame");
    desk.edit(a, &TextCommand::Insert { at: 2, text: "yz" });
    desk.pump();
    assert_eq!(desk.room_text(), "[]");
    assert_eq!(desk.room_seq().waiting_ops(), 1);
    let now = desk.now;
    desk.hub.disconnect_client(a, now).expect("gone");

    let mut fresh = SyncClient::new(ROOM, PeerId::new(1));
    let new = TextCommand::Insert { at: 0, text: "NEW" };
    fresh.edit_text(BODY, &new, 2_000).expect("edit");
    let a = desk.hub.add_client(fresh);
    settle(&mut desk);
    assert_same(&desk, &[a, b]);
    let text = desk.room_text();
    assert!(
        text.contains("[]") && text.contains("yz") && text.contains("NEW"),
        "{text}"
    );
    assert_eq!(text.len(), 7);
    assert_eq!(
        desk.hub.room().doc().version_vector().get(PeerId::new(1)),
        6
    );
}

/// A new connection of a client that kept its state must not close gaps it can still fill.
#[test]
fn a_new_connection_with_kept_state_fills_its_own_gap() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.edit(a, &TextCommand::Insert { at: 0, text: "x" });
    desk.client(a).pop_sync_outbound().expect("lost frame");
    desk.edit(a, &TextCommand::Insert { at: 1, text: "yz" });
    desk.pump();
    let now = desk.now;
    let mut kept = desk.hub.disconnect_client(a, now).expect("gone");
    kept.on_transport_lost();
    let a = desk.hub.add_client(kept);
    settle(&mut desk);
    assert_same(&desk, &[a, b]);
    assert_eq!(desk.room_text(), "xyz");
}
