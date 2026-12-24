//! Changes that wait for a decision: visible to all, without effect until somebody accepts them.

use nativeview_crdt::text::PassageState;
use nativeview_editor::{
    Edit, EditorError, Id, Keep, SegmentId, SuggestedEdit, Suggestion, SuggestionStatus,
};

use super::harness::{DOC, Desk, TEXT};
use super::rewrites::{open_id, passage, redo, rewrite, seen, type_behind, undo};

const SENTENCE: &str = "Payment is due within 14 days.";
const NEW: &str = "Payment is due within 30 days.";

fn rewriting(desk: &Desk, who: usize, old: &str, new: &str) -> Edit {
    Edit::Rewrite {
        passage: passage(desk, who, old),
        text: new.into(),
    }
}

fn suggest(desk: &mut Desk, who: usize, edits: &[Edit]) -> Id {
    let id = desk.act(who, |e, c, now| e.suggest(c, now, edits));
    desk.sync();
    desk.check();
    id
}

fn accept(desk: &mut Desk, who: usize, id: Id) {
    desk.act(who, |e, c, now| e.accept(c, now, id, None, Keep::New));
}

fn suggestion(desk: &Desk, who: usize) -> Suggestion {
    let mut all = desk.structure(who).suggestions;
    assert_eq!(all.len(), 1);
    all.swap_remove(0)
}

fn statuses(desk: &Desk, who: usize) -> Vec<SuggestionStatus> {
    let parts = suggestion(desk, who).parts;
    parts.iter().map(|part| part.status).collect()
}

#[test]
fn everybody_sees_a_suggestion_and_the_document_waits() {
    let mut desk = Desk::with(2, &["a", SENTENCE]);
    let edit = rewriting(&desk, 0, "14", "30");
    let id = suggest(&mut desk, 0, &[edit]);
    desk.join_late();
    for who in 0..3 {
        assert_eq!(seen(&desk, who), ["a", SENTENCE]);
        let found = suggestion(&desk, who);
        assert_eq!((found.id, found.author().0), (id, 1));
        let part = &found.parts[0];
        assert_eq!(part.edit.text(desk.client(who).doc()), "30");
        assert_eq!(part.status, SuggestionStatus::Open);
        assert_eq!(part.passage, PassageState::Same);
        let block = desk.id(who, SENTENCE);
        assert!(matches!(part.edit, SuggestedEdit::Rewrite { block: Some(b), .. } if b == block));
    }
    accept(&mut desk, 2, id);
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["a", NEW]);
    assert_eq!(statuses(&desk, 1), [SuggestionStatus::Accepted]);
}

#[test]
fn two_people_accept_at_once_and_get_it_once() {
    for keep in [Keep::New, Keep::Both] {
        let mut desk = Desk::with(3, &["a", SENTENCE]);
        let edits = [
            rewriting(&desk, 0, "14", "30"),
            Edit::Insert {
                after: Some(desk.id(0, "a")),
                blocks: vec![
                    (TEXT.into(), "one".into()),
                    ("heading".into(), "two".into()),
                ],
            },
        ];
        let id = suggest(&mut desk, 0, &edits);
        for who in [1, 2] {
            desk.act(who, |e, c, now| e.accept(c, now, id, None, keep));
        }
        desk.sync();
        desk.check();
        let accepted = match keep {
            Keep::New => vec!["a", "one", "two", NEW],
            Keep::Both => vec!["a", "one", "two", "Payment is due within 14 30 days."],
        };
        if keep == Keep::New {
            assert_eq!(seen(&desk, 0), accepted);
        }
        // One of them takes it back. The other one's decision stands.
        let before = seen(&desk, 0);
        undo(&mut desk, 1);
        desk.sync();
        desk.check();
        assert_eq!(statuses(&desk, 0), [SuggestionStatus::Accepted; 2]);
        if keep == Keep::New {
            assert_eq!(seen(&desk, 0), before);
        }
        undo(&mut desk, 2);
        desk.sync();
        desk.check();
        assert_eq!(seen(&desk, 0), ["a", SENTENCE]);
        assert_eq!(statuses(&desk, 0), [SuggestionStatus::Open; 2]);
        redo(&mut desk, 2);
        desk.sync();
        desk.check();
        assert_eq!(seen(&desk, 0), accepted);
    }
}

/// Somebody types into the passage while the rewrite is only suggested.
#[test]
fn what_was_typed_into_the_passage_waits_for_a_decision() {
    let cases = [
        ("within ", "about ", PassageState::EdgeChanged),
        ("1", "0", PassageState::Changed),
        ("14", "0", PassageState::EdgeChanged),
    ];
    for (behind, typed, state) in cases {
        for version in 0..2 {
            let mut desk = Desk::with(3, &[SENTENCE]);
            let edit = rewriting(&desk, 0, "14", "30");
            let id = suggest(&mut desk, 0, &[edit]);
            type_behind(&mut desk, 1, behind, typed);
            desk.sync();
            let changed = seen(&desk, 0).remove(0);
            assert_eq!(suggestion(&desk, 2).parts[0].passage, state, "{changed}");
            accept(&mut desk, 2, id);
            desk.sync();
            desk.check();
            let open = desk.blocks(0)[0].open[0].clone();
            assert_eq!(open.versions.len(), 2);
            let doc = desk.client(0).doc();
            let versions = [0, 1].map(|v| open.versions[v].text(doc).0);
            assert_eq!(versions[0], "30");
            assert!(versions[1].contains(typed), "{versions:?}");
            desk.act(1, |e, c, now| e.choose(c, now, open.id, version));
            desk.sync();
            desk.check();
            let expected = if version == 0 { NEW } else { &changed };
            assert_eq!(seen(&desk, 0), [expected]);
            let status = [SuggestionStatus::Accepted, SuggestionStatus::Declined][version];
            assert_eq!(statuses(&desk, 0), [status]);
            // Taking both decisions back leads to what was there before.
            undo(&mut desk, 1);
            undo(&mut desk, 2);
            desk.sync();
            desk.check();
            assert_eq!(seen(&desk, 0), [changed.as_str()]);
            assert_eq!(statuses(&desk, 0), [SuggestionStatus::Open]);
        }
    }
}

#[test]
fn taking_an_accepted_rewrite_back_returns_exactly_the_old_passage() {
    let mut desk = Desk::with(3, &[SENTENCE]);
    let edit = rewriting(&desk, 0, "within 14", "in 30");
    let id = suggest(&mut desk, 0, &[edit]);
    accept(&mut desk, 1, id);
    desk.sync();
    type_behind(&mut desk, 2, "is", " surely");
    type_behind(&mut desk, 2, "days", " net");
    desk.sync();
    assert_eq!(seen(&desk, 1), ["Payment is surely due in 30 days net."]);
    undo(&mut desk, 1);
    desk.sync();
    desk.check();
    let back = "Payment is surely due within 14 days net.";
    assert_eq!(seen(&desk, 0), [back]);
    assert_eq!(statuses(&desk, 0), [SuggestionStatus::Open]);
    desk.join_late();
    assert_eq!(seen(&desk, 3), [back]);
}

#[test]
fn parts_are_decided_on_their_own() {
    let mut desk = Desk::with(2, &["one", "two", "three"]);
    let edits = [
        rewriting(&desk, 0, "one", "1"),
        Edit::Remove {
            block: desk.id(0, "two"),
        },
        Edit::SetKind {
            block: desk.id(0, "three"),
            kind: "heading".into(),
        },
        Edit::Insert {
            after: None,
            blocks: vec![(TEXT.into(), "zero".into())],
        },
    ];
    let id = suggest(&mut desk, 0, &edits);
    let act = |desk: &mut Desk, parts: &[usize], yes: bool| {
        desk.act(1, |e, c, now| {
            if yes {
                e.accept(c, now, id, Some(parts), Keep::New)
            } else {
                e.decline(c, now, id, Some(parts))
            }
        });
        desk.sync();
        desk.check();
    };
    act(&mut desk, &[0], false);
    act(&mut desk, &[1, 2], true);
    use SuggestionStatus::{Accepted, Declined, Open};
    assert_eq!(statuses(&desk, 0), [Declined, Accepted, Accepted, Open]);
    assert_eq!(seen(&desk, 0), ["one", "three"]);
    assert_eq!(desk.blocks(0)[1].kind, "heading");
    // What is left: only the open one, a declined one has to be named.
    accept(&mut desk, 0, id);
    desk.sync();
    assert_eq!(seen(&desk, 1), ["zero", "one", "three"]);
    act(&mut desk, &[0], true);
    assert_eq!(seen(&desk, 0), ["zero", "1", "three"]);
    // All of it back, step by step.
    undo(&mut desk, 1);
    undo(&mut desk, 0);
    undo(&mut desk, 1);
    undo(&mut desk, 1);
    desk.sync();
    desk.check();
    assert_eq!(statuses(&desk, 0), [Open; 4]);
    assert_eq!(seen(&desk, 0), ["one", "two", "three"]);
    assert_eq!(desk.blocks(0)[2].kind, TEXT);
}

#[test]
fn a_block_somebody_types_into_is_not_removed_by_a_suggestion() {
    let mut desk = Desk::with(2, &["one", "two"]);
    let block = desk.id(0, "two");
    let id = suggest(&mut desk, 0, &[Edit::Remove { block }]);
    type_behind(&mut desk, 1, "two", " and a half");
    desk.sync();
    assert_ne!(suggestion(&desk, 0).parts[0].passage, PassageState::Same);
    accept(&mut desk, 0, id);
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 1), ["one", "{|two and a half}"]);
    let old = |desk: &mut Desk, version| {
        desk.act(1, |e, c, now| {
            let open = open_id(e, c);
            e.choose(c, now, open, version)
        });
        desk.sync();
        desk.check();
    };
    old(&mut desk, 1);
    assert_eq!(seen(&desk, 0), ["one", "two and a half"]);
    undo(&mut desk, 1);
    old(&mut desk, 0);
    assert_eq!(seen(&desk, 0), ["one"]);
}

/// The author takes the suggestion back after somebody has accepted it.
#[test]
fn undoing_a_suggestion_does_not_touch_what_was_accepted() {
    let mut desk = Desk::with(2, &[SENTENCE]);
    let edit = rewriting(&desk, 0, "14", "30");
    let id = suggest(&mut desk, 0, &[edit]);
    accept(&mut desk, 1, id);
    desk.sync();
    undo(&mut desk, 0);
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 1), [NEW]);
    // Without that, it is declined.
    undo(&mut desk, 1);
    desk.sync();
    assert_eq!(seen(&desk, 1), [SENTENCE]);
    assert_eq!(statuses(&desk, 1), [SuggestionStatus::Declined]);
    redo(&mut desk, 0);
    desk.sync();
    assert_eq!(statuses(&desk, 1), [SuggestionStatus::Open]);
}

#[test]
fn suggestions_for_one_passage_and_a_rewrite_of_it() {
    let mut desk = Desk::with(2, &[SENTENCE]);
    let edits = [
        rewriting(&desk, 0, "14", "30"),
        rewriting(&desk, 0, "14 days", "a week"),
    ];
    let id = suggest(&mut desk, 0, &edits);
    accept(&mut desk, 1, id);
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["Payment is due within {30 days|a week}."]);
    undo(&mut desk, 1);
    desk.sync();
    // One that somebody overtook does not overwrite the newer text.
    rewrite(&mut desk, 1, "14 days", "ten days");
    desk.sync();
    assert_eq!(suggestion(&desk, 0).parts[0].passage, PassageState::Changed);
    desk.act(0, |e, c, now| e.accept(c, now, id, Some(&[1]), Keep::New));
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 1), ["Payment is due within {a week|ten days}."]);
}

#[test]
fn an_edit_that_cannot_be_suggested_leaves_nothing_behind() {
    let mut desk = Desk::with(1, &["one"]);
    let gone = SegmentId::start(7);
    let edits = [
        rewriting(&desk, 0, "one", "1"),
        Edit::Remove { block: gone },
    ];
    let result = desk.try_act(0, |e, c, now| e.suggest(c, now, &edits));
    assert_eq!(result, Err(EditorError::UnknownBlock));
    assert!(desk.structure(0).suggestions.is_empty());
    let id = Id { peer: 9, seq: 9 };
    let result = desk.try_act(0, |e, c, now| e.accept(c, now, id, None, Keep::New));
    assert_eq!(result, Err(EditorError::UnknownSuggestion));
    let edit = rewriting(&desk, 0, "one", "1");
    let id = suggest(&mut desk, 0, &[edit]);
    let result = desk.try_act(0, |e, c, now| e.decline(c, now, id, Some(&[3])));
    assert_eq!(result, Err(EditorError::UnknownSuggestion));
}

#[test]
fn a_block_without_text_is_filled_or_removed_by_a_suggestion() {
    let mut desk = Desk::with(2, &["a", "", "z"]);
    let block = desk.blocks(0)[1].id;
    desk.act(0, |e, c, now| e.set_kind(c, now, block, "image"));
    let id = suggest(&mut desk, 0, &[Edit::Remove { block }]);
    accept(&mut desk, 1, id);
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["a", "z"]);
    undo(&mut desk, 1);
    desk.sync();
    assert_eq!(desk.blocks(0)[1].kind, "image");
}

/// Each part keeps its place in the suggestion, whatever became of the others.
#[test]
fn a_part_without_anything_to_insert_is_refused() {
    let mut desk = Desk::with(2, &["one", "two"]);
    let edits = [
        Edit::Insert {
            after: None,
            blocks: Vec::new(),
        },
        Edit::Remove {
            block: desk.id(0, "two"),
        },
    ];
    let result = desk.try_act(0, |e, c, now| e.suggest(c, now, &edits));
    assert_eq!(result, Err(EditorError::NothingToInsert));
    let result = desk.try_act(0, |e, c, now| e.suggest(c, now, &[]));
    assert_eq!(result, Err(EditorError::NothingToInsert));
    assert!(desk.structure(0).suggestions.is_empty());
}

/// An entry of the first part was refused, so the second part comes first for everybody.
#[test]
fn a_part_is_whole_even_when_an_earlier_one_is_missing() {
    let mut desk = Desk::with(2, &["one", "two"]);
    let edits = [
        Edit::SetKind {
            block: desk.id(0, "one"),
            kind: "heading".into(),
        },
        Edit::Remove {
            block: desk.id(0, "two"),
        },
    ];
    let id = desk.act(0, |e, c, now| e.suggest(c, now, &edits));
    let sid = desk.people[0].sid;
    let client = desk.hub.client_mut(sid).expect("client");
    client.rga_delete(DOC, id.into()).expect("delete");
    desk.sync();
    desk.check();
    let part = suggestion(&desk, 1).parts.swap_remove(0);
    assert!(
        matches!(part.edit, SuggestedEdit::Remove { .. }),
        "{part:?}"
    );
    accept(&mut desk, 1, id);
    desk.sync();
    assert_eq!(seen(&desk, 0), ["one"]);
}

/// Taking back an acceptance never takes along what somebody else has written since.
#[test]
fn words_of_others_in_an_accepted_suggestion_stay_when_it_is_taken_back() {
    let mut desk = Desk::with(3, &["a", SENTENCE, "z"]);
    let edits = [
        rewriting(&desk, 0, "14", "30"),
        Edit::Insert {
            after: Some(desk.id(0, "a")),
            blocks: vec![
                (TEXT.into(), "Clause.".into()),
                (TEXT.into(), "Other.".into()),
            ],
        },
    ];
    let id = suggest(&mut desk, 0, &edits);
    accept(&mut desk, 1, id);
    desk.sync();
    type_behind(&mut desk, 2, "30", " working");
    type_behind(&mut desk, 2, "Clause.", " Mine.");
    let behind = desk.id(2, "Clause.");
    desk.act(2, |e, c, now| {
        e.insert_block(c, now, Some(behind), TEXT, "Mine too.")
    });
    desk.sync();
    undo(&mut desk, 1);
    desk.sync();
    desk.check();
    let open = "Payment is due within {14|30 working} days.";
    assert_eq!(
        seen(&desk, 0),
        ["a", "Clause. Mine.", "Mine too.", open, "z"]
    );
    assert_eq!(statuses(&desk, 0), [SuggestionStatus::Open; 2]);
    redo(&mut desk, 1);
    desk.sync();
    desk.check();
    let new = "Payment is due within 30 working days.";
    assert_eq!(
        seen(&desk, 2),
        ["a", "Clause. Mine.", "Mine too.", "Other.", new, "z"]
    );
}
