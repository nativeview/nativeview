//! Two people change the same blocks at the same moment. Every segment stays in exactly one block,
//! nothing typed is lost, and what each of them meant is still recognizable.

use nativeview_editor::{Editor, EditorError, Position};
use nativeview_sync::SyncClient;

use super::harness::{Desk, TEXT};

type Command<'a> = &'a dyn Fn(&mut Desk, usize);

/// Lets both act on the same state, with either of them first, and returns the one result.
fn at_once(texts: &[&str], a: Command<'_>, b: Command<'_>) -> Vec<String> {
    let mut results = Vec::new();
    for swap in [false, true] {
        for late in [false, true] {
            let mut desk = Desk::with(3, texts);
            let (first, second) = if swap { (1, 0) } else { (0, 1) };
            if late {
                // The second one is offline and comes back later.
                let sid = desk.people[second].sid;
                desk.hub.partition(sid);
            }
            a(&mut desk, first);
            if late {
                desk.sync();
            }
            b(&mut desk, second);
            let sid = desk.people[second].sid;
            desk.hub.heal(sid);
            desk.sync();
            desk.check();
            results.push(desk.texts(2));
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

fn join(text: &'static str) -> impl Fn(&mut Desk, usize) {
    move |desk, who| {
        let id = desk.id(who, text);
        desk.act(who, |e, c, now| e.join_with_previous(c, now, id));
    }
}

fn split(behind: &'static str) -> impl Fn(&mut Desk, usize) {
    move |desk, who| {
        let at = desk.behind(who, behind);
        desk.act(who, |e, c, now| e.split(c, now, at, None));
    }
}

fn typed(behind: &'static str, text: &'static str) -> impl Fn(&mut Desk, usize) {
    move |desk, who| {
        let at = desk.behind(who, behind);
        desk.act(who, |e, c, now| e.insert_text(c, now, at, text, false));
    }
}

fn moved(text: &'static str, after: Option<&'static str>) -> impl Fn(&mut Desk, usize) {
    move |desk, who| {
        let (id, after) = (desk.id(who, text), after.map(|a| desk.id(who, a)));
        desk.act(who, |e, c, now| e.move_block(c, now, id, after));
    }
}

fn removed(text: &'static str) -> impl Fn(&mut Desk, usize) {
    move |desk, who| {
        let id = desk.id(who, text);
        desk.act(who, |e, c, now| e.remove_block(c, now, id));
    }
}

fn inserted(after: &'static str, text: &'static str) -> impl Fn(&mut Desk, usize) {
    move |desk, who| {
        let after = desk.id(who, after);
        desk.act(who, |e, c, now| {
            e.insert_block(c, now, Some(after), TEXT, text)
        });
    }
}

#[test]
fn neighbours_joined_from_both_sides_become_one_block() {
    let all = at_once(&["one", "two", "three", "x"], &join("two"), &join("three"));
    assert_eq!(all, ["onetwothree", "x"]);
}

/// One joins 2 onto 1; the other has moved 2 behind 3 and joins it there.
#[test]
fn a_block_joined_to_two_places_is_in_one_of_them() {
    let to_three = |desk: &mut Desk, who: usize| {
        moved("two", Some("three"))(desk, who);
        join("two")(desk, who);
    };
    for swap in [false, true] {
        let mut desk = Desk::with(2, &["one", "two", "three"]);
        let (a, b) = if swap { (1, 0) } else { (0, 1) };
        join("two")(&mut desk, a);
        to_three(&mut desk, b);
        desk.sync();
        desk.check();
        // Either is right, as long as it is the same for everybody.
        let texts = desk.texts(0);
        assert!(
            texts == ["one", "threetwo"] || texts == ["onetwo", "three"],
            "{texts:?}"
        );
    }
}

/// After concurrent moves, each is joined onto the other.
#[test]
fn blocks_joined_onto_each_other_do_not_disappear() {
    let one_onto_two = |desk: &mut Desk, who: usize| {
        moved("one", Some("two"))(desk, who);
        join("one")(desk, who);
    };
    for swap in [false, true] {
        let mut desk = Desk::with(2, &["one", "two", "x"]);
        let (a, b) = if swap { (1, 0) } else { (0, 1) };
        join("two")(&mut desk, a);
        one_onto_two(&mut desk, b);
        desk.sync();
        desk.check();
        let texts = desk.texts(0);
        assert!(
            texts == ["onetwo", "x"] || texts == ["twoone", "x"],
            "{texts:?}"
        );
    }
}

#[test]
fn split_while_joined_to_the_block_before() {
    let texts = ["one", "two-tail", "x"];
    let all = at_once(&texts, &split("two"), &join("two-tail"));
    assert_eq!(all, ["onetwo", "-tail", "x"]);
}

#[test]
fn split_while_the_next_block_is_joined_to_it() {
    let texts = ["one-tail", "two", "x"];
    let all = at_once(&texts, &split("one"), &join("two"));
    assert_eq!(all, ["one", "-tailtwo", "x"]);
}

#[test]
fn split_while_moved_moves_both_parts() {
    let texts = ["a", "one-tail", "b", "c"];
    let all = at_once(&texts, &split("one"), &moved("one-tail", Some("b")));
    assert_eq!(all, ["a", "b", "one", "-tail", "c"]);
    let twice = |desk: &mut Desk, who: usize| {
        split("one")(desk, who);
        split("-ta")(desk, who);
    };
    let all = at_once(&texts, &twice, &moved("one-tail", None));
    assert_eq!(all, ["one", "-ta", "il", "a", "b", "c"]);
}

#[test]
fn split_while_removed_removes_both_parts() {
    let texts = ["a", "one-tail", "b"];
    assert_eq!(
        at_once(&texts, &split("one"), &removed("one-tail")),
        ["a", "b"]
    );
    // Somebody typed in it as well: that stays, and so does its block.
    let and_typed = |desk: &mut Desk, who: usize| {
        split("one")(desk, who);
        typed("-ta", "!")(desk, who);
    };
    assert_eq!(
        at_once(&texts, &and_typed, &removed("one-tail")),
        ["a", "!", "b"]
    );
}

#[test]
fn moved_while_removed_or_moved_elsewhere() {
    let texts = ["a", "b", "c", "d"];
    assert_eq!(
        at_once(&texts, &moved("b", Some("d")), &removed("b")),
        ["a", "c", "d"]
    );
    // What stood behind a moved block does not move along.
    assert_eq!(
        at_once(&texts, &moved("a", Some("d")), &moved("b", None)),
        ["b", "c", "d", "a"]
    );
    for swap in [false, true] {
        let mut desk = Desk::with(2, &texts);
        let (one, other) = if swap { (1, 0) } else { (0, 1) };
        moved("b", None)(&mut desk, one);
        moved("b", Some("d"))(&mut desk, other);
        desk.sync();
        desk.check();
        let expected = [["b", "a", "c", "d"], ["a", "c", "d", "b"]];
        assert!(expected.iter().any(|e| desk.texts(0) == e));
    }
    // Each behind the other.
    let mut desk = Desk::with(2, &texts);
    moved("a", Some("b"))(&mut desk, 0);
    moved("b", Some("c"))(&mut desk, 1);
    desk.sync();
    desk.check();
    assert_eq!(desk.texts(0), ["a", "c", "b", "d"]);
}

#[test]
fn both_split_at_the_same_place() {
    let mut desk = Desk::with(2, &["one two", "x"]);
    split("one")(&mut desk, 0);
    split("one")(&mut desk, 1);
    desk.sync();
    desk.check();
    // Two people pressed Enter, so there is an empty block between the parts.
    assert_eq!(desk.texts(0), ["one", "", " two", "x"]);
    desk.act(0, |e, c, now| e.undo(c, now));
    desk.sync();
    desk.check();
    assert_eq!(desk.texts(0), ["one", " two", "x"]);
    desk.act(1, |e, c, now| e.undo(c, now));
    desk.sync();
    desk.check();
    assert_eq!(desk.texts(0), ["one two", "x"]);
}

#[test]
fn both_split_at_different_places() {
    let texts = ["one two three", "x"];
    let all = at_once(&texts, &split("one"), &split("two"));
    assert_eq!(all, ["one", " two", " three", "x"]);
}

#[test]
fn a_block_inserted_behind_one_that_is_being_split_comes_behind_both_parts() {
    let texts = ["one two", "x"];
    let all = at_once(&texts, &split("one"), &inserted("one two", "new"));
    assert_eq!(all, ["one", " two", "new", "x"]);
}

#[test]
fn a_block_inserted_behind_one_that_is_being_moved_or_removed() {
    let texts = ["a", "b", "c"];
    let all = at_once(&texts, &moved("a", Some("c")), &inserted("a", "new"));
    assert_eq!(all, ["new", "b", "c", "a"]);
    assert_eq!(
        at_once(&texts, &removed("a"), &inserted("a", "new")),
        ["new", "b", "c"]
    );
}

#[test]
fn typing_goes_where_it_was_meant_whatever_happens_to_the_block() {
    let texts = ["a", "one two", "b"];
    let end = typed("one two", "!");
    assert_eq!(
        at_once(&texts, &end, &split("one")),
        ["a", "one", " two!", "b"]
    );
    assert_eq!(at_once(&texts, &end, &join("one two")), ["aone two!", "b"]);
    assert_eq!(at_once(&texts, &end, &join("b")), ["a", "one two!b"]);
    assert_eq!(
        at_once(&texts, &end, &moved("one two", None)),
        ["one two!", "a", "b"]
    );
    assert_eq!(at_once(&texts, &end, &removed("one two")), ["a", "!", "b"]);
    let middle = typed("one ", "and ");
    assert_eq!(
        at_once(&texts, &middle, &split("one")),
        ["a", "one", " and two", "b"]
    );
}

/// A program that knows nothing about blocks deletes the separator while somebody types behind it.
#[test]
fn a_deleted_separator_still_separates() {
    let mut desk = Desk::with(2, &["one two", "x"]);
    split("one")(&mut desk, 0);
    desk.sync();
    let rear = desk.id(0, " two");
    desk.act(0, |_, c, now| {
        let range = 3..3 + nativeview_editor::SEPARATOR.len_utf8();
        c.edit_text(
            rear.text_key(),
            &nativeview_sync::TextCommand::Delete(range),
            now,
        )?;
        Ok(())
    });
    typed(" two", "!")(&mut desk, 1);
    desk.sync();
    desk.check();
    assert_eq!(desk.texts(1), ["one", " two!", "x"]);
    // Whoever joins now is not told what the deleted character was.
    desk.join_late();
    desk.check();
    assert_eq!(desk.texts(2), ["one", " two!", "x"]);
}

/// Somebody else has moved what was split off: undoing the split does not take the move back.
#[test]
fn undoing_a_split_leaves_a_moved_block_where_it_was_moved() {
    let mut desk = Desk::with(2, &["one two", "x"]);
    split("one")(&mut desk, 0);
    desk.sync();
    moved(" two", Some("x"))(&mut desk, 1);
    desk.sync();
    desk.act(0, |e, c, now| undo(e, c, now).map(|_| ()));
    desk.sync();
    desk.check();
    assert_eq!(desk.texts(1), ["one", "x", " two"]);
}

fn undo(editor: &mut Editor, client: &mut SyncClient, now: u64) -> Result<bool, EditorError> {
    editor.undo(client, now)
}

/// A undoes what it did after B typed in the rear part.
#[test]
fn undo_of_split_join_and_move_keeps_what_others_typed() {
    let texts = ["a", "one two", "b"];
    let cases: [(Command<'_>, &str, &[&str]); 5] = [
        (&split("one"), " two", &["a", "one two!", "b"]),
        (&join("one two"), "two", &["a", "one two!", "b"]),
        (&join("b"), "b", &["a", "one two", "b!"]),
        (&moved("one two", None), "two", &["a", "one two!", "b"]),
        // Enter at the end made a new block; it stays with what somebody typed into it.
        (&split("one two"), "", &["a", "one two", "!", "b"]),
    ];
    for (command, behind, expected) in cases {
        let mut desk = Desk::with(2, &texts);
        command(&mut desk, 0);
        desk.sync();
        let at = if behind.is_empty() {
            Position::new(desk.blocks(1)[2].id, 0)
        } else {
            desk.behind(1, behind)
        };
        desk.act(1, |e, c, now| e.insert_text(c, now, at, "!", false));
        desk.sync();
        let done = desk.texts(0);
        desk.act(0, undo);
        desk.sync();
        desk.check();
        assert_eq!(desk.texts(1), expected);
        desk.act(0, |e, c, now| e.redo(c, now));
        desk.sync();
        desk.check();
        assert_eq!(desk.texts(1), done);
    }
}

#[test]
fn undo_leaves_alone_what_somebody_changed_afterwards() {
    let mut desk = Desk::with(2, &["a", "b", "c"]);
    let a = desk.id(0, "a");
    desk.act(0, |e, c, now| e.set_kind(c, now, a, "heading"));
    moved("a", Some("c"))(&mut desk, 0);
    desk.sync();
    moved("a", Some("b"))(&mut desk, 1);
    desk.sync();
    // The move was overtaken, so undoing it does nothing, and it does not go on to the kind.
    desk.act(0, undo);
    desk.sync();
    desk.check();
    assert_eq!(desk.texts(0), ["b", "a", "c"]);
    assert_eq!(desk.blocks(0)[1].kind, "heading");
    desk.act(0, undo);
    assert_eq!(desk.blocks(0)[1].kind, TEXT);
}

/// The id of a block leads to its text through everything that happens to it.
#[test]
fn a_reference_to_a_block_survives() {
    let mut desk = Desk::with(2, &["one", "two", "three"]);
    let two = desk.id(0, "two");
    join("two")(&mut desk, 0);
    moved("three", None)(&mut desk, 1);
    desk.sync();
    let found = |desk: &Desk| {
        let at = desk.structure(1).block_of(two);
        at.map(|at| desk.texts(1)[at].clone())
    };
    assert_eq!(found(&desk).as_deref(), Some("onetwo"));
    split("one")(&mut desk, 1);
    desk.sync();
    assert_eq!(found(&desk).as_deref(), Some("two"));
    removed("two")(&mut desk, 1);
    desk.sync();
    assert_eq!(found(&desk), None);
    desk.act(1, undo);
    assert_eq!(found(&desk).as_deref(), Some("two"));
}
