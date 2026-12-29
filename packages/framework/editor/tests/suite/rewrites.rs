//! Replacing a passage while others change it: every version stays until somebody decides, and
//! nobody ever reads a sentence that no one wrote.

use nativeview_editor::{EditorError, Passage, Position};
use nativeview_sync::RoomPolicy;

use super::harness::{Desk, TEXT};

const SENTENCE: &str = "Payment is due within 14 days.";

type Act<'a> = &'a dyn Fn(&mut Desk, usize);

pub fn passage<P: RoomPolicy>(desk: &Desk<P>, who: usize, text: &str) -> Passage {
    let from = desk.find(who, text);
    let to = Position::new(from.block, from.offset + text.len());
    let editor = &desk.people[who].editor;
    editor
        .passage(desk.client(who).doc(), from, to)
        .expect("passage")
}

pub fn rewrite<P: RoomPolicy>(desk: &mut Desk<P>, who: usize, old: &str, new: &str) {
    let passage = passage(desk, who, old);
    desk.act(who, |e, c, now| e.rewrite(c, now, &passage, new));
}

fn rewritten(old: &'static str, new: &'static str) -> impl Fn(&mut Desk, usize) {
    move |desk, who| rewrite(desk, who, old, new)
}

fn typed(behind: &'static str, text: &'static str) -> impl Fn(&mut Desk, usize) {
    move |desk, who| type_behind(desk, who, behind, text)
}

pub fn type_behind<P: RoomPolicy>(desk: &mut Desk<P>, who: usize, behind: &str, text: &str) {
    let at = desk.behind(who, behind);
    desk.act(who, |e, c, now| e.insert_text(c, now, at, text, false));
}

fn deleted(text: &'static str) -> impl Fn(&mut Desk, usize) {
    move |desk, who| {
        let from = desk.find(who, text);
        let to = Position::new(from.block, from.offset + text.len());
        desk.act(who, |e, c, now| e.delete(c, now, from, to, false));
    }
}

pub fn undo<P: RoomPolicy>(desk: &mut Desk<P>, who: usize) -> bool {
    desk.act(who, |e, c, now| e.undo(c, now))
}

pub fn redo(desk: &mut Desk, who: usize) -> bool {
    desk.act(who, |e, c, now| e.redo(c, now))
}

/// What somebody sees, open passages with all their versions in a fixed order.
pub fn seen<P: RoomPolicy>(desk: &Desk<P>, who: usize) -> Vec<String> {
    let doc = desk.client(who).doc();
    let show = |text: String| {
        let (Some(from), Some(to)) = (text.find('{'), text.find('}')) else {
            return text;
        };
        let mut versions: Vec<&str> = text[from + 1..to].split('|').collect();
        versions.sort_unstable();
        format!(
            "{}{{{}}}{}",
            &text[..from],
            versions.join("|"),
            &text[to + 1..]
        )
    };
    let blocks = desk.blocks(who);
    blocks
        .iter()
        .map(|b| show(b.text_with_versions(doc).0))
        .collect()
}

/// Both act on the same state, in every order of acting and arriving. Returns what all see.
fn at_once(texts: &[&str], a: Act<'_>, b: Act<'_>) -> Vec<String> {
    let mut results = Vec::new();
    for swap in [false, true] {
        for late in [false, true] {
            let mut desk = Desk::with(3, texts);
            let (first, second) = if swap { (1, 0) } else { (0, 1) };
            let sid = desk.people[second].sid;
            if late {
                desk.hub.partition(sid);
            }
            a(&mut desk, first);
            if late {
                desk.sync();
            }
            b(&mut desk, second);
            desk.hub.heal(sid);
            desk.sync();
            desk.check();
            for who in [0, 1] {
                assert_eq!(seen(&desk, who), seen(&desk, 2));
            }
            results.push(seen(&desk, 2));
        }
    }
    for result in &results {
        assert_eq!(
            result, &results[0],
            "it depends on who acts or arrives first"
        );
    }
    results.swap_remove(0)
}

fn sentence(a: Act<'_>, b: Act<'_>) -> String {
    let mut all = at_once(&[SENTENCE], a, b);
    assert_eq!(all.len(), 1, "{all:?}");
    all.swap_remove(0)
}

#[test]
fn a_rewrite_reads_like_the_text_it_replaces() {
    let mut desk = Desk::with(2, &["a", SENTENCE, "b"]);
    rewrite(&mut desk, 0, "14", "30");
    desk.sync();
    desk.check();
    let new = "Payment is due within 30 days.";
    assert_eq!(desk.texts(1), ["a", new, "b"]);
    // Typing at its edges and inside continues it. Nothing is open.
    for (behind, text) in [
        ("within ", "about "),
        ("30", "0"),
        ("300", " working"),
        ("3", "4"),
    ] {
        type_behind(&mut desk, 1, behind, text);
        desk.sync();
        desk.check();
    }
    let new = "Payment is due within about 3400 working days.";
    assert_eq!(seen(&desk, 0), ["a", new, "b"]);
    desk.join_late();
    desk.check();
    assert_eq!(seen(&desk, 2), ["a", new, "b"]);
}

#[test]
fn two_rewrites_of_one_passage_stand_side_by_side() {
    let both = sentence(&rewritten("14", "30"), &rewritten("14", "7 working"));
    assert_eq!(both, "Payment is due within {30|7 working} days.");
    let more = sentence(&rewritten("14", "30"), &rewritten("14 days", "a week"));
    assert_eq!(more, "Payment is due within {30 days|a week}.");
    let apart = sentence(&rewritten("Payment", "It"), &rewritten("14", "30"));
    assert_eq!(apart, "It is due within 30 days.");
    let next = sentence(&rewritten("within ", "in "), &rewritten("14", "30"));
    assert_eq!(next, "Payment is due in 30 days.");
    let same = sentence(&rewritten("14", "30"), &rewritten("14", "30"));
    assert_eq!(same, "Payment is due within 30 days.");
}

#[test]
fn a_change_of_the_passage_meanwhile_is_a_version_of_its_own() {
    let new = &rewritten("within 14 days", "at once");
    let cases: [(Act<'_>, &str); 7] = [
        (
            &typed("14", "0"),
            "Payment is due {at once|within 140 days}.",
        ),
        (
            &typed("due ", "only "),
            "Payment is due {at once|only within 14 days}.",
        ),
        (
            &typed("days", " net"),
            "Payment is due {at once|within 14 days net}.",
        ),
        (&deleted("14 "), "Payment is due {at once|within days}."),
        (&deleted("within 14 days"), "Payment is due {at once|}."),
        // Not in the passage and not next to it.
        (&typed("Payment", "s"), "Payments is due at once."),
        (&deleted("Payment "), "is due at once."),
    ];
    for (change, expected) in cases {
        let mut versions: String = sentence(new, change);
        if let Some(at) = expected.find("{at once|}") {
            // Sorted, the empty version comes first.
            versions = versions.replace("{|at once}", "{at once|}");
            assert!(versions[at..].starts_with("{at once|}"));
        }
        assert_eq!(versions, expected);
    }
    // One digit: the case the rule is for.
    let edge = sentence(&rewritten("14", "30"), &typed("14", "0"));
    assert_eq!(edge, "Payment is due within {140|30} days.");
}

#[test]
fn an_insert_at_one_place_by_both_opens_both_versions() {
    let place = |text: &'static str| {
        move |desk: &mut Desk, who: usize| {
            let at = desk.behind(who, "due");
            let editor = &desk.people[who].editor;
            let caret = editor
                .passage(desk.client(who).doc(), at, at)
                .expect("caret");
            desk.act(who, |e, c, now| e.rewrite(c, now, &caret, text));
        }
    };
    for late in [false, true] {
        let mut desk = Desk::with(2, &[SENTENCE]);
        let sid = desk.people[1].sid;
        desk.hub.partition(sid);
        place(" now")(&mut desk, 0);
        if late {
            desk.sync();
        }
        place(" soon")(&mut desk, 1);
        desk.hub.heal(sid);
        desk.sync();
        desk.check();
        assert_eq!(
            seen(&desk, 0),
            ["Payment is due{ now| soon} within 14 days."]
        );
    }
}

/// The rewrite was prepared from an older state, and this is known when it is applied.
#[test]
fn a_rewrite_of_an_old_state_does_not_overwrite_what_came_since() {
    let mut desk = Desk::with(2, &[SENTENCE]);
    let base = passage(&desk, 1, "14");
    rewrite(&mut desk, 0, "14", "30");
    desk.sync();
    desk.act(1, |e, c, now| e.rewrite(c, now, &base, "7 working"));
    desk.sync();
    desk.check();
    assert_eq!(
        seen(&desk, 0),
        ["Payment is due within {30|7 working} days."]
    );
    // One that knows the current text replaces it.
    desk.act(0, |e, c, now| {
        let open = open_passage(e, c);
        e.choose(c, now, open.id, open.versions[0].id)
    });
    desk.sync();
    let now = seen(&desk, 1).remove(0);
    assert!(!now.contains('{'), "{now}");
    let word = now[22..now.len() - 6].to_owned();
    rewrite(&mut desk, 1, &word, "ten");
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["Payment is due within ten days."]);
}

pub fn open_passage(
    e: &nativeview_editor::Editor,
    c: &nativeview_sync::SyncClient,
) -> nativeview_editor::OpenPassage {
    let structure = e.structure(c.doc());
    let open = structure.blocks.iter().flat_map(|b| &b.open).next();
    open.expect("an open passage").clone()
}

pub fn open_id(
    e: &nativeview_editor::Editor,
    c: &nativeview_sync::SyncClient,
) -> nativeview_editor::Id {
    open_passage(e, c).id
}

/// Every version can be chosen, by anybody, undone, and redone.
#[test]
fn choosing_a_version_leaves_exactly_that_one() {
    let changes: [Act<'_>; 4] = [
        &rewritten("14", "7 working"),
        &rewritten("14 days", "a week"),
        &typed("14", "0"),
        &deleted("within 1"),
    ];
    for change in changes {
        for version in 0..2 {
            for late in [false, true] {
                let mut desk = Desk::with(3, &["x", SENTENCE]);
                let sid = desk.people[1].sid;
                desk.hub.partition(sid);
                rewrite(&mut desk, 0, "within 14", "in 30");
                change(&mut desk, 1);
                desk.hub.heal(sid);
                desk.sync();
                desk.check();
                let who = if late {
                    desk.join_late();
                    3
                } else {
                    2
                };
                let open = desk.blocks(2)[1].open[0].clone();
                assert_eq!(open.versions.len(), 2);
                let doc = desk.client(2).doc();
                let around = desk.blocks(2)[1].text(doc);
                let (text, complete) = open.versions[version].text(doc);
                assert!(complete);
                let expected = format!("{}{text}{}", &around[..15], &around[15..]);
                let before = seen(&desk, 2);
                let version_id = open.versions[version].id;
                desk.act(who, |e, c, now| e.choose(c, now, open.id, version_id));
                desk.sync();
                desk.check();
                assert_eq!(seen(&desk, 0), ["x", &expected], "{before:?}");
                assert!(undo(&mut desk, who));
                desk.sync();
                desk.check();
                assert_eq!(seen(&desk, 0), before);
                assert!(redo(&mut desk, who));
                desk.sync();
                desk.check();
                assert_eq!(seen(&desk, 1), ["x", &expected]);
                desk.join_late();
                desk.check();
                assert_eq!(seen(&desk, 0), seen(&desk, desk.people.len() - 1));
            }
        }
    }
}

#[test]
fn undo_brings_back_exactly_the_old_passage() {
    let mut desk = Desk::with(2, &["a", SENTENCE]);
    rewrite(&mut desk, 0, "within 14 days", "at once");
    desk.sync();
    type_behind(&mut desk, 1, "is ", "surely ");
    let end = desk.behind(1, "once");
    desk.act(1, |e, c, now| {
        e.insert_text(
            c,
            now,
            Position::new(end.block, end.offset + 1),
            " Thanks.",
            false,
        )
    });
    desk.sync();
    assert_eq!(desk.texts(0)[1], "Payment is surely due at once. Thanks.");
    for _ in 0..2 {
        assert!(undo(&mut desk, 0));
        desk.sync();
        desk.check();
        assert_eq!(
            seen(&desk, 1)[1],
            "Payment is surely due within 14 days. Thanks."
        );
        assert!(redo(&mut desk, 0));
        desk.sync();
        desk.check();
        assert_eq!(seen(&desk, 1)[1], "Payment is surely due at once. Thanks.");
    }
}

/// B changed the new text, and A undoes the rewrite: the old passage is back, and B's word has to be
/// decided about.
#[test]
fn undoing_a_rewrite_does_not_lose_what_somebody_typed_into_it() {
    let mut desk = Desk::with(2, &[SENTENCE]);
    rewrite(&mut desk, 0, "14", "30");
    desk.sync();
    type_behind(&mut desk, 1, "30", " working");
    desk.sync();
    undo(&mut desk, 0);
    desk.sync();
    desk.check();
    assert_eq!(
        seen(&desk, 1),
        ["Payment is due within {14|30 working} days."]
    );
    redo(&mut desk, 0);
    desk.sync();
    assert_eq!(seen(&desk, 1), ["Payment is due within 30 working days."]);
    undo(&mut desk, 0);
    desk.sync();
    for (version, expected) in [(1, SENTENCE), (0, "Payment is due within 30 working days.")] {
        desk.act(1, |e, c, now| {
            let open = open_passage(e, c);
            e.choose(c, now, open.id, open.versions[version].id)
        });
        desk.sync();
        desk.check();
        assert_eq!(seen(&desk, 0), [expected]);
        undo(&mut desk, 1);
        desk.sync();
    }
}

#[test]
fn blocks_split_join_move_and_go_with_replaced_text_in_them() {
    let mut desk = Desk::with(2, &["a", SENTENCE, "b"]);
    rewrite(&mut desk, 0, "within 14 days", "at once");
    desk.sync();
    let cases = [
        ("Payment is due ", "at once."),
        ("Payment is due at", " once."),
        ("Payment is due at once", "."),
        ("Payment", " is due at once."),
    ];
    for (front, rear) in cases {
        let at = Position::new(desk.id(1, "Payment"), front.len());
        desk.act(1, |e, c, now| e.split(c, now, at, None));
        desk.sync();
        desk.check();
        assert_eq!(seen(&desk, 0), ["a", front, rear, "b"]);
        let id = desk.id(1, rear);
        let last = desk.id(1, "b");
        desk.act(1, |e, c, now| e.move_block(c, now, id, Some(last)));
        desk.sync();
        desk.check();
        assert_eq!(seen(&desk, 0), ["a", front, "b", rear]);
        for expected in [
            vec!["a", front, rear, "b"],
            vec!["a", "Payment is due at once.", "b"],
        ] {
            assert!(undo(&mut desk, 1));
            desk.sync();
            desk.check();
            assert_eq!(seen(&desk, 0), expected);
        }
    }
    let id = desk.id(1, "Payment");
    desk.act(1, |e, c, now| e.join_with_previous(c, now, id));
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["aPayment is due at once.", "b"]);
    let id = desk.id(1, "Payment");
    desk.act(1, |e, c, now| e.remove_block(c, now, id));
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["b"]);
    undo(&mut desk, 1);
    undo(&mut desk, 1);
    undo(&mut desk, 0);
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0), ["a", SENTENCE, "b"]);
}

/// Somebody splits the passage at the moment it is replaced.
#[test]
fn a_split_inside_the_passage_is_a_change_of_it() {
    let split = |desk: &mut Desk, who: usize| {
        let at = desk.behind(who, "within ");
        desk.act(who, |e, c, now| e.split(c, now, at, None));
    };
    let all = at_once(
        &["a", SENTENCE],
        &rewritten("within 14 days", "at once"),
        &split,
    );
    assert_eq!(all, ["a", "Payment is due {at once|within \n14 days}."]);
}

#[test]
fn rewriting_what_was_rewritten_and_whole_blocks() {
    let mut desk = Desk::with(2, &["a", SENTENCE]);
    rewrite(&mut desk, 0, "14", "30");
    desk.sync();
    rewrite(&mut desk, 1, "within 30 days", "at once");
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 0)[1], "Payment is due at once.");
    let id = desk.id(0, "Payment");
    rewrite(&mut desk, 0, "Payment is due at once.", "Pay now.");
    desk.sync();
    desk.check();
    assert_eq!(seen(&desk, 1), ["a", "Pay now."]);
    assert_eq!(desk.id(1, "Pay now."), id, "it is still the same block");
    for (who, expected) in [
        (0, "Payment is due at once."),
        (1, "Payment is due within 30 days."),
        (0, SENTENCE),
    ] {
        undo(&mut desk, who);
        desk.sync();
        desk.check();
        assert_eq!(seen(&desk, 1), ["a", expected]);
    }
}

#[test]
fn an_open_passage_is_not_edited_by_accident() {
    let mut desk = Desk::with(2, &[SENTENCE]);
    let base = passage(&desk, 1, "14");
    rewrite(&mut desk, 0, "14", "30");
    desk.sync();
    desk.act(1, |e, c, now| e.rewrite(c, now, &base, "7 working"));
    desk.sync();
    let block = desk.blocks(0)[0].clone();
    let at = |offset| Position::new(block.id, offset);
    let len = block.text(desk.client(0).doc()).len();
    let results = [
        desk.try_act(0, |e, c, now| {
            e.insert_text(c, now, at(22), "x", false).map(|_| ())
        }),
        desk.try_act(0, |e, c, now| e.split(c, now, at(22), None).map(|_| ())),
        desk.try_act(0, |e, c, now| {
            e.delete(c, now, at(3), at(25), false).map(|_| ())
        }),
        desk.try_act(0, |e, c, now| e.remove_block(c, now, block.id)),
        desk.try_act(0, |e, c, _| e.passage(c.doc(), at(0), at(len)).map(|_| ())),
    ];
    assert!(
        results.iter().all(|r| *r == Err(EditorError::OpenPassage)),
        "{results:?}"
    );
    // Around it, everything goes on.
    type_behind(&mut desk, 0, "Payment", "s");
    type_behind(&mut desk, 0, "days", " net");
    desk.sync();
    desk.check();
    assert_eq!(
        seen(&desk, 1),
        ["Payments is due within {30|7 working} days net."]
    );
    let unknown = desk.try_act(0, |e, c, now| {
        let id = open_id(e, c);
        e.choose(
            c,
            now,
            id,
            Some(nativeview_editor::Id { peer: 99, seq: 99 }),
        )
    });
    assert_eq!(unknown, Err(EditorError::UnknownPassage));
    let other = desk.act(0, |e, c, now| {
        e.insert_block(c, now, Some(block.id), TEXT, "z")
    });
    let across =
        desk.people[0]
            .editor
            .passage(desk.client(0).doc(), at(0), Position::new(other, 1));
    assert_eq!(across.map(|_| ()), Err(EditorError::SeveralBlocks));
}

/// Nobody has ever typed in it, so there is no text yet that the new one could stand in.
#[test]
fn an_empty_block_can_be_filled_by_a_rewrite() {
    let mut desk = Desk::with(2, &["a", "", "z"]);
    let empty = desk.blocks(1)[1].id;
    let fill = |desk: &mut Desk, new: &str| {
        let at = Position::new(empty, 0);
        let doc = desk.client(1).doc();
        let place = desk.people[1].editor.passage(doc, at, at).expect("caret");
        desk.act(1, |e, c, now| e.rewrite(c, now, &place, new));
        desk.sync();
        desk.check();
    };
    fill(&mut desk, "filled");
    assert_eq!(desk.texts(0), ["a", "filled", "z"]);
    assert!(desk.blocks(0).iter().all(|b| b.kind == TEXT));
    assert_eq!(desk.id(0, "filled"), empty);
    type_behind(&mut desk, 0, "filled", " in");
    desk.sync();
    assert_eq!(desk.texts(1), ["a", "filled in", "z"]);
    undo(&mut desk, 0);
    desk.sync();
    undo(&mut desk, 1);
    desk.sync();
    desk.check();
    assert_eq!(desk.texts(0), ["a", "", "z"]);
}

/// B has deleted part of the passage that A replaced. Whoever joins now cannot know the deleted
/// words, and is told that something is missing.
#[test]
fn versions_say_when_words_are_missing() {
    let mut desk = Desk::with(2, &[SENTENCE]);
    rewrite(&mut desk, 0, "14", "30");
    type_behind(&mut desk, 1, "14", "0");
    desk.sync();
    desk.join_late();
    let read = |who: usize| {
        let doc = desk.client(who).doc();
        desk.blocks(who)[0].text_with_versions(doc)
    };
    assert_eq!(
        read(0),
        ("Payment is due within {30|140} days.".into(), true)
    );
    assert!(!read(2).1, "{:?}", read(2));
}
