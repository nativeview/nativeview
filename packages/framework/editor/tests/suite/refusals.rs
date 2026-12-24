//! A room that refuses edits: text and structure go back together, and so does the history.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nativeview_editor::Position;
use nativeview_sync::{CrdtRecord, PeerPrincipal, RoomPolicy, SyncRejectReason};

use super::harness::{Desk, TEXT};

/// Refuses everything while it is closed.
#[derive(Clone, Default)]
struct Door(Arc<AtomicBool>);

impl Door {
    fn close(&self, closed: bool) {
        self.0.store(closed, Ordering::Relaxed);
    }
}

impl RoomPolicy for Door {
    fn validate_record(
        &self,
        _: &PeerPrincipal,
        _: &CrdtRecord,
        _people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        if self.0.load(Ordering::Relaxed) {
            return Err((SyncRejectReason::RateLimited, "closed"));
        }
        Ok(())
    }
}

#[test]
fn a_refused_split_is_no_step_and_a_refused_undo_can_be_tried_again() {
    let door = Door::default();
    let mut desk = Desk::with_policy(2, 1, door.clone());
    let block = desk.act(0, |e, c, now| e.insert_block(c, now, None, TEXT, "one two"));
    desk.sync();
    let split = |desk: &mut Desk<Door>| {
        let at = Position::new(block, 3);
        desk.act(0, |e, c, now| e.split(c, now, at, None));
        desk.sync();
    };

    door.close(true);
    split(&mut desk);
    assert_eq!(desk.texts(0), ["one two"]);
    door.close(false);
    split(&mut desk);
    assert_eq!(desk.texts(1), ["one", " two"]);

    door.close(true);
    for _ in 0..2 {
        assert!(desk.act(0, |e, c, now| e.undo(c, now)));
        desk.sync();
        assert_eq!(desk.texts(0), ["one", " two"]);
    }
    door.close(false);
    for left in [vec!["one two"], vec![]] {
        assert!(desk.act(0, |e, c, now| e.undo(c, now)));
        desk.sync();
        assert_eq!(desk.texts(0), left);
        assert_eq!(desk.texts(1), left);
    }
    assert!(!desk.act(0, |e, c, now| e.undo(c, now)));
}

#[test]
fn typing_on_after_a_refusal_is_a_step_of_its_own() {
    let door = Door::default();
    let mut desk = Desk::with_policy(1, 1, door.clone());
    let block = desk.act(0, |e, c, now| e.insert_block(c, now, None, TEXT, "one"));
    desk.sync();
    for (closed, text) in [(true, " refused"), (false, " two")] {
        door.close(closed);
        let at = Position::new(block, 3);
        desk.act(0, |e, c, now| e.insert_text(c, now, at, text, !closed));
        desk.sync();
    }
    assert_eq!(desk.texts(0), ["one two"]);
    assert!(desk.act(0, |e, c, now| e.undo(c, now)));
    assert_eq!(desk.texts(0), ["one"]);
}

/// Nobody may type the letter X.
struct NoX;

impl RoomPolicy for NoX {
    fn validate_record(
        &self,
        _: &PeerPrincipal,
        record: &CrdtRecord,
        _people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        let CrdtRecord::Text { op, .. } = record else {
            return Ok(());
        };
        match op.added_text().any(|text| text.contains('X')) {
            true => Err((SyncRejectReason::Unauthorized, "no X")),
            false => Ok(()),
        }
    }
}

/// Only the author of the refused text ever had a text there. That must not make a difference to
/// what the blocks are.
#[test]
fn a_text_that_was_refused_leaves_the_same_blocks_to_everybody() {
    let mut desk = Desk::with_policy(3, 1, NoX);
    desk.act(0, |e, c, now| e.insert_block(c, now, None, TEXT, "cd"));
    desk.sync();
    for (who, text) in [(1, "X"), (2, "Z")] {
        let at = Position::new(desk.id(who, "cd"), 1);
        let doc = desk.client(who).doc();
        let place = desk.people[who].editor.passage(doc, at, at).expect("caret");
        desk.act(who, |e, c, now| e.rewrite(c, now, &place, text));
        desk.sync();
    }
    desk.join_late();
    desk.check();
    assert_eq!(desk.texts(0).len(), 1);
}
