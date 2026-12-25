//! Undo, refusals, and restoring in rooms: what comes back is there once, and an undo never
//! reaches an edit it was not meant for.

mod common;

use common::{BODY, Desk, say};
use nativeview_sync::text::{
    AnchorBias, DeleteSteps, IdSpan, MarkExpand, MarkKind, PassageState, TextBody, TextOp, TextSide,
};
use nativeview_sync::{
    AllowAllPolicy, CrdtRecord, CrdtValue, History, OpId, PeerId, PeerPrincipal, RoomPolicy,
    SessionId, StateKey, Step, SyncDoc, SyncRejectReason, TextCommand, Unsay, VersionVector,
};

const COMMENT: MarkKind = MarkKind::new(5, MarkExpand::None);

/// Text of peer 9 may not be deleted, and only peer 1 may bring back what others deleted.
struct Owner;

impl RoomPolicy for Owner {
    fn validate_record(
        &self,
        principal: &PeerPrincipal,
        doc: &nativeview_sync::SyncDoc,
        record: &CrdtRecord,
        _people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        let refused = match record {
            CrdtRecord::Text {
                op: TextOp::Delete { spans, .. },
                ..
            } => spans.iter().any(|s| s.id.peer == PeerId::new(9)),
            CrdtRecord::Say(_) | CrdtRecord::Unsay(_) => {
                principal.peer_id != PeerId::new(1) && doc.concerns_others(record, |_| false)
            }
            _ => false,
        };
        if refused {
            Err((SyncRejectReason::ConflictRejected, "house rule"))
        } else {
            Ok(())
        }
    }
}

fn insert(desk: &mut Desk<Owner>, sid: SessionId, at: usize, text: &str) {
    desk.edit(sid, &TextCommand::Insert { at, text });
    desk.pump();
}

/// Records an edit the way a room handle does.
fn record<P: RoomPolicy>(
    desk: &mut Desk<P>,
    sid: SessionId,
    history: &mut History,
    command: &TextCommand<'_>,
) {
    let mut step = Step::default();
    step.add(&desk.edit(sid, command));
    history.record(step, false);
}

fn forget_refused<P: RoomPolicy>(desk: &mut Desk<P>, sid: SessionId, history: &mut History) {
    for ids in desk.client(sid).take_refused() {
        history.forget(ids);
    }
}

/// Undoes or redoes the latest step the way a room handle does.
fn shift<P: RoomPolicy>(
    desk: &mut Desk<P>,
    sid: SessionId,
    history: &mut History,
    redo: bool,
) -> bool {
    forget_refused(desk, sid, history);
    let acted = if redo {
        desk.redo(sid, history)
    } else {
        desk.undo(sid, history)
    };
    desk.pump();
    forget_refused(desk, sid, history);
    acted
}

fn undo<P: RoomPolicy>(desk: &mut Desk<P>, sid: SessionId, history: &mut History) -> bool {
    shift(desk, sid, history, false)
}

#[test]
fn a_refused_delete_that_was_undone_at_once_leaves_the_text_once() {
    let mut desk = Desk::with_policy(Owner, 1);
    let (a, owner) = (desk.join(1), desk.join(9));
    insert(&mut desk, owner, 0, "Keep this.");
    let mut history = desk.step(a, &TextCommand::Delete(0..10));
    desk.client(a).flush_local_deltas();
    desk.undo(a, &mut history);
    desk.pump();
    for text in [desk.text(a), desk.text(owner), desk.room_text()] {
        assert_eq!(text, "Keep this.");
    }
    assert_eq!(desk.room_seq().run_count(), 1);
    assert_eq!(desk.client(a).rejections().len(), 1);
    assert_eq!(desk.client(a).pending_ack_count(), 0);
}

#[test]
fn undo_after_a_refusal_does_not_reach_the_edit_before() {
    let mut desk = Desk::with_policy(Owner, 1);
    let (a, owner) = (desk.join(1), desk.join(9));
    insert(&mut desk, owner, 0, "Keep this.");
    let mut history = History::new();
    let mine = TextCommand::Insert {
        at: 10,
        text: " Mine.",
    };
    record(&mut desk, a, &mut history, &mine);
    desk.pump();
    record(&mut desk, a, &mut history, &TextCommand::Delete(0..10));
    // Undone before the answer is there: this step is the refused delete, and nothing else.
    let mut early = history.clone();
    assert!(undo(&mut desk, a, &mut early));
    assert_eq!(desk.text(a), "Keep this. Mine.");
    // Afterwards the refused delete is no step any more.
    assert!(undo(&mut desk, a, &mut early));
    assert_eq!(desk.text(a), "Keep this.");
    assert_eq!(desk.room_text(), "Keep this.");
}

#[test]
fn a_comment_comes_back_with_the_text_whoever_undoes_the_delete() {
    let mut desk = Desk::with_policy(Owner, 1);
    let (a, b, c) = (desk.join(1), desk.join(2), desk.join(3));
    insert(&mut desk, a, 0, "Payment is due within 14 days.");
    desk.edit(
        b,
        &TextCommand::Mark {
            range: 22..29,
            kind: COMMENT,
            value: Some(CrdtValue::U32(7)),
        },
    );
    desk.pump();
    let anchor = desk
        .client(b)
        .doc()
        .text_anchor(BODY, 25, AnchorBias::Left)
        .expect("anchor");
    let before = desk.room_seq().mark_spans();
    assert_eq!((before[0].start, before[0].end), (22, 29));
    let mut history = desk.step(c, &TextCommand::Delete(15..30));
    desk.pump();
    assert!(desk.room_seq().mark_spans().is_empty());
    let late = desk.join(4);
    desk.undo(c, &mut history);
    desk.pump();
    for sid in [a, b, c, late] {
        let text = desk.client(sid).doc().read_text(BODY).expect("text");
        assert_eq!(text.as_str(), "Payment is due within 14 days.");
        assert_eq!(text.mark_spans(), before);
        let place = text.resolve(&anchor).expect("place");
        assert_eq!((place.offset, place.gone), (25, false));
        assert!(text.visible_spans().all(|s| s.id.peer == PeerId::new(1)));
    }
}

#[test]
fn the_room_decides_who_may_bring_back_what_someone_else_deleted() {
    let mut desk = Desk::with_policy(Owner, 1);
    let (a, b, c) = (desk.join(1), desk.join(2), desk.join(3));
    insert(&mut desk, a, 0, "one two three");
    desk.edit(c, &TextCommand::Delete(3..13));
    desk.pump();
    let deletions = desk.room_seq().deletions();
    assert_eq!(deletions.len(), 1);
    assert_eq!(deletions[0].ops.id.peer, PeerId::new(3));

    desk.restore(b, &deletions[0].chars);
    assert_eq!(desk.text(b), "one two three");
    desk.pump();
    assert_eq!(desk.text(b), "one");
    assert_eq!(desk.client(b).rejections().len(), 1);

    desk.restore(a, &deletions[0].chars);
    desk.pump();
    for sid in [a, b, c] {
        assert_eq!(desk.text(sid), "one two three");
    }
}

fn wipe(peer: u64, seq: u64, spans: Vec<IdSpan>) -> TextOp {
    TextOp::Delete {
        op: OpId::new(PeerId::new(peer), seq),
        steps: DeleteSteps::Once,
        spans,
    }
}

fn span(peer: u64, seq: u64, len: u32) -> IdSpan {
    IdSpan::new(OpId::new(PeerId::new(peer), seq), len)
}

#[test]
fn nobody_can_decide_about_text_that_does_not_exist_yet() {
    let mut desk = Desk::with_policy(Owner, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    insert(&mut desk, a, 0, "text");
    // Characters peer 1 will type, and a delete it will make.
    let early = say(
        OpId::new(PeerId::new(1), 5),
        false,
        vec![span(2, 40, 10)],
        vec![span(1, 1, 4)],
    );
    desk.send_raw(b, BODY, wipe(2, 1, vec![span(1, 5, u32::MAX)]))
        .expect("handled");
    desk.send_raw(b, BODY, wipe(2, 2, vec![span(1, 3, 4)]))
        .expect("handled");
    desk.send_records(a, vec![early]).expect("handled");
    assert!(desk.hub.room().doc().says().is_empty());
    assert_eq!(desk.room_seq().waiting_ops(), 0);
    let refused = desk.room_seq().as_str().to_owned();
    assert_eq!(refused, "text");
    let c = desk.join(4);
    insert(&mut desk, c, 4, " later");
    for sid in [a, b, c] {
        assert_eq!(desk.text(sid), "text later");
    }
}

/// Only what came before can be missing because a frame got lost.
#[test]
fn nobody_deletes_what_they_are_going_to_type() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "text");
    desk.pump();
    desk.send_raw(a, BODY, wipe(1, 6, vec![span(1, 8, 2)]))
        .expect("handled");
    desk.pump();
    assert_eq!(desk.client(a).rejections().len(), 1);
    assert_eq!(desk.room_seq().waiting_ops(), 0);
    desk.send_raw(a, BODY, wipe(1, 9, vec![span(1, 1, 4)]))
        .expect("handled");
    desk.pump();
    assert_eq!(desk.room_text(), "", "the delete counts");
    assert_eq!(desk.text(b), "");
}

#[test]
fn a_flood_of_unknown_ids_does_not_stop_others_from_deleting() {
    let mut desk = Desk::with_policy(Owner, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    insert(&mut desk, a, 0, "text");
    let spans = (0..65_536u64).map(|i| span(77, 1 + 2 * i, 1)).collect();
    desk.send_raw(b, BODY, wipe(2, 1, spans)).expect("handled");
    desk.pump();
    desk.edit(a, &TextCommand::Delete(0..1));
    desk.pump();
    assert_eq!(desk.room_text(), "ext");
}

/// An own delete whose text got lost on the way waits for it instead of being refused.
#[test]
fn an_own_delete_that_overtook_its_text_waits() {
    let mut desk = Desk::with_policy(Owner, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.edit(a, &TextCommand::Insert { at: 0, text: "abc" });
    let first = desk.client(a).pop_sync_outbound().expect("frame");
    let mut history = desk.step(a, &TextCommand::Delete(1..2));
    let second = desk.client(a).pop_sync_outbound().expect("frame");
    desk.undo(a, &mut history);
    let third = desk.client(a).pop_sync_outbound().expect("frame");
    let now = desk.now;
    for (frame, text) in [(third, ""), (second, ""), (first, "abc")] {
        let room = desk.hub.room_mut();
        room.handle_sync_frame(a, frame, now).expect("handled");
        let text_now = desk.room_text();
        assert_eq!(text_now, text);
    }
    desk.pump();
    assert_eq!((desk.text(a), desk.text(b)), ("abc".into(), "abc".into()));
    assert!(desk.client(a).rejections().is_empty());
}

#[test]
fn text_that_waited_and_then_shows_is_a_change_of_the_passage() {
    let text = |op| CrdtRecord::Text {
        namespace: 0,
        text_id: BODY.raw(),
        op,
    };
    let typed = |peer, seq, parent: Option<(u64, u64)>, body: &str| {
        text(TextOp::Insert {
            id: OpId::new(PeerId::new(peer), seq),
            parent: parent.map(|(peer, seq)| OpId::new(PeerId::new(peer), seq)),
            side: TextSide::Right,
            body: TextBody::Text(body.into()),
        })
    };
    let mut doc = SyncDoc::new(PeerId::new(5));
    // One frame of peer 3 got lost; everything else arrives in order.
    for record in [
        typed(1, 1, None, "is due"),
        text(wipe(3, 2, vec![span(3, 1, 1)])),
        typed(2, 1, Some((3, 1)), "not "),
    ] {
        doc.apply_record(&record, 1).expect("applied");
    }
    let seen = |doc: &SyncDoc| {
        let seq = doc.read_text(BODY).expect("text");
        (seq.as_str().to_owned(), seq.passage(0..6).expect("passage"))
    };
    let (before, passage) = seen(&doc);
    assert_eq!(before, "is due");
    doc.apply_record(&typed(3, 1, Some((1, 3)), "X"), 1)
        .expect("applied");
    assert_eq!(seen(&doc).0, "is not due");
    let seq = doc.read_text(BODY).expect("text");
    assert_eq!(seq.passage_state(&passage), PassageState::Changed);
}

/// An id the room has judged and that is no character never becomes one.
#[test]
fn text_below_something_that_will_never_arrive_is_refused() {
    let mut desk = Desk::with_policy(Owner, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    let now = desk.now;
    let other = StateKey::of("title");
    desk.client(a).set_lww(other, &7u32, now).expect("write");
    insert(&mut desk, a, 0, "text");
    let below = |peer, seq| TextOp::Insert {
        id: OpId::new(PeerId::new(2), 1),
        parent: Some(OpId::new(PeerId::new(peer), seq)),
        side: TextSide::Right,
        body: TextBody::Text("lost".into()),
    };
    desk.send_raw(b, BODY, below(1, 1)).expect("handled");
    assert_eq!(desk.room_seq().waiting_ops(), 0);
    // One the room has not seen yet may still come.
    let c = desk.join(3);
    let mut later = below(1, 40);
    if let TextOp::Insert { id, .. } = &mut later {
        *id = OpId::new(PeerId::new(3), 1);
    }
    desk.send_raw(c, BODY, later).expect("handled");
    assert_eq!(desk.room_seq().waiting_ops(), 1);
    assert_eq!(desk.room_text(), "text");
}

/// Refuses whatever `rule` returns `true` for.
struct Rule(fn(&CrdtRecord) -> bool);

impl RoomPolicy for Rule {
    fn validate_record(
        &self,
        _: &PeerPrincipal,
        _doc: &nativeview_sync::SyncDoc,
        record: &CrdtRecord,
        _people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        if self.0(record) {
            Err((SyncRejectReason::RateLimited, "not now"))
        } else {
            Ok(())
        }
    }
}

#[test]
fn a_refused_undo_can_be_tried_again() {
    let mut desk = Desk::with_policy(Rule(|record| matches!(record, CrdtRecord::Say(_))), 1);
    let a = desk.join(1);
    let mut history = History::new();
    let typed = TextCommand::Insert {
        at: 0,
        text: "word",
    };
    record(&mut desk, a, &mut history, &typed);
    record(&mut desk, a, &mut history, &TextCommand::Delete(0..4));
    desk.pump();
    // The delete cannot be taken back here, so it stays the step to undo.
    for _ in 0..3 {
        assert!(undo(&mut desk, a, &mut history));
        assert_eq!(
            (desk.text(a), desk.room_text()),
            (String::new(), String::new())
        );
        assert!(history.can_undo() && !history.can_redo());
    }
}

/// An undo takes back what its author did. It does not decide about what others said since.
#[test]
fn undo_and_redo_leave_what_someone_else_brought_back() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    let mut history = History::new();
    let typed = TextCommand::Insert {
        at: 0,
        text: "word",
    };
    record(&mut desk, a, &mut history, &typed);
    desk.pump();
    undo(&mut desk, a, &mut history);
    assert_eq!(desk.text(b), "");
    let chars = desk.room_seq().deletions()[0].chars.clone();
    desk.restore(b, &chars);
    desk.pump();
    for redo in [true, false, true, false] {
        assert!(shift(&mut desk, a, &mut history, redo));
        assert_eq!((desk.text(a), desk.text(b)), ("word".into(), "word".into()));
    }
}

#[test]
fn redoing_a_delete_works_after_someone_else_restored_the_text() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "one two three");
    desk.pump();
    let mut history = History::new();
    record(&mut desk, a, &mut history, &TextCommand::Delete(4..8));
    desk.pump();
    // Both at once: B restores half of it, A takes the delete back.
    desk.restore(b, &[span(1, 5, 2)]);
    undo(&mut desk, a, &mut history);
    assert_eq!(desk.text(a), "one two three");
    for expected in ["one three", "one two three", "one three"] {
        let redo = expected == "one three";
        assert!(shift(&mut desk, a, &mut history, redo));
        assert_eq!(
            (desk.text(a), desk.text(b)),
            (expected.into(), expected.into())
        );
    }
}

/// A deletes, takes that back, and redoes it, while B restores the text. A redo answers what its
/// author sees and nothing else, and undoing it brings back what held before.
#[test]
fn a_redo_deletes_again_unless_someone_restored_the_text_unseen() {
    for seen in [true, false] {
        let mut desk = Desk::with_policy(AllowAllPolicy, 1);
        let (a, b) = (desk.join(1), desk.join(2));
        desk.insert(a, 0, "sentence");
        desk.pump();
        let mut history = History::new();
        record(&mut desk, a, &mut history, &TextCommand::Delete(0..8));
        desk.pump();
        // B restores it before A's undo arrives.
        desk.restore(b, &[span(1, 1, 8)]);
        if seen {
            desk.pump();
        }
        desk.undo(a, &mut history);
        desk.redo(a, &mut history);
        assert_eq!(desk.text(a), "", "seen {seen}");
        desk.pump();
        let expected = if seen { "" } else { "sentence" };
        for text in [desk.text(a), desk.text(b), desk.room_text()] {
            assert_eq!(text, expected, "seen {seen}");
        }
        // What B said holds again.
        undo(&mut desk, a, &mut history);
        for text in [desk.text(a), desk.text(b), desk.room_text()] {
            assert_eq!(text, "sentence", "seen {seen}");
        }
        // Now A knows it either way.
        shift(&mut desk, a, &mut history, true);
        for text in [desk.text(a), desk.text(b), desk.room_text()] {
            assert_eq!(text, "", "seen {seen}");
        }
    }
}

/// Undoing a restore withdraws it. Somebody else's restore of the same text still counts.
#[test]
fn undoing_a_restore_leaves_the_restore_of_others() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (a, b, c) = (desk.join(1), desk.join(2), desk.join(3));
    desk.insert(a, 0, "text");
    desk.pump();
    desk.edit(a, &TextCommand::Delete(0..4));
    desk.pump();
    let chars = [span(1, 1, 4)];
    let mut history = desk.restore(b, &chars);
    let mut other = desk.restore(c, &chars);
    desk.pump();
    undo(&mut desk, b, &mut history);
    assert_eq!(desk.room_text(), "text");
    desk.undo(c, &mut other);
    desk.pump();
    assert_eq!(desk.room_text(), "");
}

fn stored<P: RoomPolicy>(desk: &Desk<P>) -> usize {
    let doc = desk.hub.room().doc();
    let delta = doc.full_delta_since(&VersionVector::new());
    delta.encode().expect("encode").len()
}

#[test]
fn undoing_and_redoing_again_and_again_leaves_one_statement() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "a sentence");
    let mut history = desk.step(a, &TextCommand::Delete(0..10));
    desk.undo(a, &mut history);
    desk.redo(a, &mut history);
    desk.undo(a, &mut history);
    desk.pump();
    let before = stored(&desk);
    for i in 1..=501 {
        if i % 2 == 1 {
            desk.redo(a, &mut history);
        } else {
            desk.undo(a, &mut history);
        }
        if i % 50 == 1 {
            desk.pump();
        }
    }
    desk.pump();
    assert!(stored(&desk) < before + 16, "{before} -> {}", stored(&desk));
    let own = desk.client(a).doc().full_delta_since(&VersionVector::new());
    assert!(own.records.len() < 8, "{}", own.records.len());
    let late = desk.join(7);
    for text in [
        desk.text(a),
        desk.text(b),
        desk.text(late),
        desk.room_text(),
    ] {
        assert_eq!(text, "");
    }
}

/// The room refuses the latest of several undos and redos: what was said before counts again, so it
/// must not have been dropped while the verdict was open.
#[test]
fn a_statement_stays_until_the_one_that_replaces_it_is_judged() {
    let redo = |r: &CrdtRecord| matches!(r, CrdtRecord::Unsay(Unsay { taken: true, .. }));
    let undo = |r: &CrdtRecord| matches!(r, CrdtRecord::Unsay(Unsay { taken: false, .. }));
    type Is = fn(&CrdtRecord) -> bool;
    let rules: [(Is, usize, &str); 2] = [(redo, 1, "stays"), (undo, 2, "")];
    for (rule, shifts, expected) in rules {
        let mut desk = Desk::with_policy(Rule(rule), 1);
        let (a, b) = (desk.join(1), desk.join(2));
        desk.insert(a, 0, "stays");
        desk.pump();
        let mut history = desk.step(a, &TextCommand::Delete(0..5));
        desk.undo(a, &mut history);
        for shift in 1..=shifts {
            if shift == 1 {
                desk.redo(a, &mut history);
            } else {
                desk.undo(a, &mut history);
            }
        }
        assert_ne!(desk.text(a), expected);
        desk.pump();
        for text in [desk.text(a), desk.text(b), desk.room_text()] {
            assert_eq!(text, expected);
        }
        forget_refused(&mut desk, a, &mut history);
        assert_eq!(history.can_undo(), expected.is_empty());
    }
}
