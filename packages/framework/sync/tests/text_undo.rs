//! Undo, refusals, and restoring in rooms: what comes back is there once, and an undo never
//! reaches an edit it was not meant for.

mod common;

use common::{BODY, Desk};
use nativeview_sync::text::{
    AnchorBias, DeleteSteps, IdSpan, MarkExpand, MarkKind, PassageState, TextBody, TextHistory,
    TextOp, TextSide, TextUndo,
};
use nativeview_sync::{
    AllowAllPolicy, CrdtRecord, CrdtValue, OpId, PeerId, PeerPrincipal, RoomPolicy, SessionId,
    StateKey, SyncDoc, SyncError, SyncRejectReason, TextCommand, VersionVector,
};

const COMMENT: MarkKind = MarkKind::new(5, MarkExpand::None);

/// Text of peer 9 may not be deleted, and only peer 1 may bring back what others deleted.
struct Owner;

impl RoomPolicy for Owner {
    fn validate_record(
        &self,
        principal: &PeerPrincipal,
        record: &CrdtRecord,
        _people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        let CrdtRecord::Text { op, .. } = record else {
            return Ok(());
        };
        let me = principal.peer_id;
        let refused = match op {
            TextOp::Delete { spans, .. } => spans.iter().any(|s| s.id.peer == PeerId::new(9)),
            TextOp::TakeBack { targets, .. } => {
                me != PeerId::new(1) && targets.iter().any(|t| t.id.peer != me)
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
    history: &mut TextHistory,
    command: &TextCommand<'_>,
) {
    let edit = desk.edit_op(sid, command);
    history.record(edit.map(|e| e.entry(())), false);
}

/// Undoes or redoes the latest step the way a room handle does.
fn shift<P: RoomPolicy>(
    desk: &mut Desk<P>,
    sid: SessionId,
    history: &mut TextHistory,
    redo: bool,
) -> bool {
    for ids in desk.client(sid).take_refused() {
        history.forget(ids);
    }
    let revert = |((), undo): &((), TextUndo)| {
        let edit = desk.edit_op(sid, &TextCommand::Revert(undo));
        Ok::<_, SyncError>(edit.map(|e| e.entry(())))
    };
    let acted = if redo {
        history.redo(revert)
    } else {
        history.undo(revert)
    };
    desk.pump();
    for ids in desk.client(sid).take_refused() {
        history.forget(ids);
    }
    acted.expect("undo")
}

fn undo<P: RoomPolicy>(desk: &mut Desk<P>, sid: SessionId, history: &mut TextHistory) -> bool {
    shift(desk, sid, history, false)
}

#[test]
fn a_refused_delete_that_was_undone_at_once_leaves_the_text_once() {
    let mut desk = Desk::with_policy(Owner, 1);
    let (a, owner) = (desk.join(1), desk.join(9));
    insert(&mut desk, owner, 0, "Keep this.");
    let undo = desk.edit(a, &TextCommand::Delete(0..10)).expect("undo");
    desk.client(a).flush_local_deltas();
    desk.edit(a, &TextCommand::Revert(&undo));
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
    let mut history = TextHistory::new();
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
    let undo = desk.edit(c, &TextCommand::Delete(15..30)).expect("undo");
    desk.pump();
    assert!(desk.room_seq().mark_spans().is_empty());
    let late = desk.join(4);
    desk.edit(c, &TextCommand::Revert(&undo));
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

    desk.edit(b, &TextCommand::Restore(&deletions[0].chars));
    assert_eq!(desk.text(b), "one two three");
    desk.pump();
    assert_eq!(desk.text(b), "one");
    assert_eq!(desk.client(b).rejections().len(), 1);

    desk.edit(a, &TextCommand::Restore(&deletions[0].chars));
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
    let take_back = |taken| TextOp::TakeBack {
        op: OpId::new(PeerId::new(1), 5),
        taken,
        targets: vec![span(2, 40, 10)],
        chars: vec![span(1, 1, 4)],
        fill: Vec::new(),
    };
    desk.send_raw(b, BODY, wipe(2, 1, vec![span(1, 5, u32::MAX)]))
        .expect("handled");
    desk.send_raw(b, BODY, wipe(2, 2, vec![span(1, 3, 4)]))
        .expect("handled");
    desk.send_raw(a, BODY, take_back(true)).expect("handled");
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
fn an_own_statement_about_own_later_operations_is_refused() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "text");
    desk.pump();
    // About the delete with number 9, and about characters 8 and 9. What is about itself does not
    // even pass the decoder.
    let early = [
        statement(5, span(1, 9, 1), span(1, 1, 4)),
        wipe(1, 6, vec![span(1, 8, 2)]),
    ];
    for (op, refused) in early.into_iter().zip(1..) {
        desk.send_raw(a, BODY, op).expect("handled");
        desk.pump();
        assert_eq!(desk.client(a).rejections().len(), refused);
    }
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
    let undo = desk.edit(a, &TextCommand::Delete(1..2)).expect("undo");
    let second = desk.client(a).pop_sync_outbound().expect("frame");
    desk.edit(a, &TextCommand::Revert(&undo));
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
struct Rule(fn(&TextOp) -> bool);

impl RoomPolicy for Rule {
    fn validate_record(
        &self,
        _: &PeerPrincipal,
        record: &CrdtRecord,
        _people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        match record {
            CrdtRecord::Text { op, .. } if self.0(op) => {
                Err((SyncRejectReason::RateLimited, "not now"))
            }
            _ => Ok(()),
        }
    }
}

#[test]
fn a_refused_undo_can_be_tried_again() {
    let mut desk = Desk::with_policy(Rule(|op| matches!(op, TextOp::TakeBack { .. })), 1);
    let a = desk.join(1);
    let mut history = TextHistory::new();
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

#[test]
fn undo_and_redo_decide_about_the_own_edit_whoever_brought_it_back() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    let mut history = TextHistory::new();
    let typed = TextCommand::Insert {
        at: 0,
        text: "word",
    };
    record(&mut desk, a, &mut history, &typed);
    desk.pump();
    undo(&mut desk, a, &mut history);
    let chars = desk.room_seq().deletions()[0].chars.clone();
    desk.edit(b, &TextCommand::Restore(&chars));
    desk.pump();
    assert_eq!(desk.text(a), "word");
    for expected in ["word", "", "word", ""] {
        let redo = expected == "word";
        assert!(shift(&mut desk, a, &mut history, redo));
        assert_eq!(
            (desk.text(a), desk.text(b)),
            (expected.into(), expected.into())
        );
    }
}

#[test]
fn redoing_a_delete_works_after_someone_else_restored_the_text() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "one two three");
    desk.pump();
    let mut history = TextHistory::new();
    record(&mut desk, a, &mut history, &TextCommand::Delete(4..8));
    desk.pump();
    // Both at once: B restores half of it, A takes the delete back.
    desk.edit(b, &TextCommand::Restore(&[span(1, 5, 2)]));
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
    let mut history = TextHistory::new();
    record(&mut desk, b, &mut history, &TextCommand::Restore(&chars));
    let other = desk.edit(c, &TextCommand::Restore(&chars)).expect("undo");
    desk.pump();
    undo(&mut desk, b, &mut history);
    assert_eq!(desk.room_text(), "text");
    desk.edit(c, &TextCommand::Revert(&other));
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
    let mut undo = desk.edit(a, &TextCommand::Delete(0..10)).expect("undo");
    undo = desk.edit(a, &TextCommand::Revert(&undo)).expect("undo");
    desk.pump();
    let before = stored(&desk);
    for i in 1..=501 {
        undo = desk.edit(a, &TextCommand::Revert(&undo)).expect("undo");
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

/// The room accepts the undo and refuses the redo: what was said before counts again, so it must
/// not have been dropped while the verdict was open.
#[test]
fn a_statement_stays_until_the_one_that_replaces_it_is_judged() {
    let redo = |op: &TextOp| matches!(op, TextOp::TakeBack { taken: false, .. });
    let mut desk = Desk::with_policy(Rule(redo), 1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "stays");
    desk.pump();
    let undo = desk.edit(a, &TextCommand::Delete(0..5)).expect("undo");
    let redo = desk.edit(a, &TextCommand::Revert(&undo)).expect("undo");
    desk.edit(a, &TextCommand::Revert(&redo));
    assert_eq!(desk.text(a), "");
    desk.pump();
    for text in [desk.text(a), desk.text(b), desk.room_text()] {
        assert_eq!(text, "stays");
    }
}

fn statement(seq: u64, target: IdSpan, chars: IdSpan) -> TextOp {
    TextOp::TakeBack {
        op: OpId::new(PeerId::new(1), seq),
        taken: true,
        targets: vec![target],
        chars: vec![chars],
        fill: Vec::new(),
    }
}

#[test]
fn a_peer_has_only_so_many_statements_open_about_what_never_came() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, &"x".repeat(600));
    desk.pump();
    let limit = nativeview_sync::text::MAX_EARLY_STATEMENTS as u64;
    for i in 0..limit + 5 {
        let about = statement(2_000 + i, span(1, 601, 1), span(1, 1 + i, 1));
        desk.send_raw(a, BODY, about).unwrap();
    }
    // Those the room took still count when the delete arrives.
    let delete = TextOp::Delete {
        op: OpId::new(PeerId::new(1), 601),
        steps: DeleteSteps::Once,
        spans: vec![span(1, 1, 600)],
    };
    desk.send_raw(a, BODY, delete).unwrap();
    desk.pump();
    assert_eq!(desk.room_text().len() as u64, limit);
    assert_eq!(desk.text(b), desk.room_text());
}
