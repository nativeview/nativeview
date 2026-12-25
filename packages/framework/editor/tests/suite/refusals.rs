//! A room that refuses edits: text and structure go back together, and so does the history.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_crdt::text::TextOp;
use nativeview_editor::{Edit, EditorError, Entry, Fragment, FragmentBlock, Position};
use nativeview_sync::{CrdtRecord, PeerPrincipal, RoomPolicy, SyncRejectReason};

use super::harness::{Desk, TEXT};
use super::rewrites::{passage, rewrite, seen, undo};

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
        _doc: &nativeview_sync::SyncDoc,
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
        _doc: &nativeview_sync::SyncDoc,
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

/// Which records of a user action a rule does not allow.
#[derive(Clone, Copy, Debug, PartialEq)]
enum No {
    Insert,
    Delete,
    Entry,
    Nothing,
}

/// Refuses one kind of record to person 2.
#[derive(Clone)]
struct Rule(Arc<Mutex<No>>);

impl RoomPolicy for Rule {
    fn validate_record(
        &self,
        principal: &PeerPrincipal,
        _doc: &nativeview_sync::SyncDoc,
        record: &CrdtRecord,
        _people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        let kind = match record {
            CrdtRecord::Text {
                op: TextOp::Insert { .. },
                ..
            } => No::Insert,
            CrdtRecord::Text {
                op: TextOp::Delete { .. },
                ..
            } => No::Delete,
            CrdtRecord::RgaInsert { value, .. } => {
                assert!(Entry::from_value(value).is_some());
                No::Entry
            }
            _ => No::Nothing,
        };
        if principal.peer_id.as_u64() == 2 && kind == *self.0.lock().expect("rule") {
            return Err((SyncRejectReason::Unauthorized, "not allowed"));
        }
        Ok(())
    }
}

/// P12: whichever part of an action a rule refuses, the document is as before, for everybody.
#[test]
fn an_action_that_is_refused_in_part_is_refused_as_a_whole() {
    type Act = fn(&mut Desk<Rule>);
    let actions: [(&str, Act); 6] = [
        ("rewrite", |desk| rewrite(desk, 1, "14", "30")),
        ("split", |desk| {
            let at = desk.behind(1, "within ");
            desk.act(1, |e, c, now| e.split(c, now, at, Some("heading")));
        }),
        ("new block", |desk| {
            let after = desk.id(1, "Payment");
            desk.act(1, |e, c, now| {
                e.insert_block(c, now, Some(after), TEXT, "new")
            });
        }),
        ("remove", |desk| {
            let block = desk.id(1, "Payment");
            desk.act(1, |e, c, now| e.remove_block(c, now, block));
        }),
        ("suggest", |desk| {
            let edit = Edit::Rewrite {
                passage: passage(desk, 1, "14"),
                text: "30".into(),
            };
            desk.act(1, |e, c, now| e.suggest(c, now, &[edit]));
        }),
        ("delete over blocks", |desk| {
            let (from, to) = (desk.behind(1, "Payment"), desk.behind(1, "Thank"));
            desk.act(1, |e, c, now| e.delete(c, now, from, to, false));
        }),
    ];
    for (name, act) in actions {
        for no in [No::Insert, No::Delete, No::Entry] {
            let rule = Rule(Arc::new(Mutex::new(No::Nothing)));
            let mut desk = Desk::with_policy(3, 1, rule.clone());
            let first = desk.act(0, |e, c, now| {
                e.insert_block(c, now, None, TEXT, "Payment is due within 14 days.")
            });
            desk.act(0, |e, c, now| {
                e.insert_block(c, now, Some(first), TEXT, "Thank you.")
            });
            desk.sync();
            let before = desk.blocks(0);
            *rule.0.lock().expect("rule") = no;
            act(&mut desk);
            let wanted = seen(&desk, 1);
            desk.sync();
            desk.join_late();
            desk.check();
            let refused = !desk.client(1).rejections().is_empty();
            if refused {
                assert_eq!(desk.blocks(2), before, "{name} without {no:?}");
                assert!(!undo(&mut desk, 1), "{name}: it did not happen");
            } else {
                assert_eq!(seen(&desk, 2), wanted, "{name} without {no:?}");
            }
        }
    }
}

/// P11, P10: a command that fails sends nothing.
#[test]
fn a_failed_command_leaves_nothing_behind() {
    let mut desk = Desk::with(2, &["a 14 b"]);
    let base = passage(&desk, 1, "14");
    rewrite(&mut desk, 0, "14", "30");
    desk.sync();
    desk.act(1, |e, c, now| e.rewrite(c, now, &base, "7 working"));
    desk.sync();
    let before = desk.blocks(0);
    let entries = |desk: &Desk| {
        let log = desk.hub.room().doc().read_rga(super::harness::DOC);
        log.map_or(0, |log| log.total_nodes())
    };
    let count = entries(&desk);
    let block = before[0].id;
    let two = FragmentBlock {
        kind: TEXT.into(),
        ..FragmentBlock::default()
    };
    let pasted = Fragment {
        blocks: vec![two.clone(), two],
    };
    let failed = desk.try_act(1, |e, c, now| {
        e.paste(c, now, Position::new(block, 2), &pasted)
    });
    assert_eq!(failed.map(drop), Err(EditorError::OpenPassage));
    desk.sync();
    desk.join_late();
    desk.check();
    assert_eq!(desk.blocks(1), before);
    assert_eq!(entries(&desk), count);
}
