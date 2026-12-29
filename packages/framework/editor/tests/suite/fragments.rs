//! Copies, and what stays with text wherever it goes: formatting, where it comes from, comments.

use nativeview_crdt::CrdtValue;
use nativeview_editor::{Edit, EditorError, Fragment, Keep, Position, RichText};

use super::harness::{BOLD, COMMENT, DRAFT, Desk, TEXT};
use super::rewrites::{passage, redo, seen, type_behind, undo};

const YES: CrdtValue = CrdtValue::Bool(true);

fn draft(text: &str) -> RichText {
    RichText::new(text).with_mark_everywhere(DRAFT, YES)
}

/// The text of every block with the words of a program in brackets.
fn drafts(desk: &Desk, who: usize) -> Vec<String> {
    let doc = desk.client(who).doc();
    let show = |block: &nativeview_editor::Block| {
        let mut text = block.text(doc);
        for (range, _) in block.marked(doc, DRAFT.id).into_iter().rev() {
            text.insert(range.end, ']');
            text.insert(range.start, '[');
        }
        text
    };
    desk.blocks(who).iter().map(show).collect()
}

fn copy(desk: &Desk, who: usize, from: Position, to: Position) -> Fragment {
    let doc = desk.client(who).doc();
    let copied = desk.people[who].editor.copy(doc, from, to);
    copied.expect("copy")
}

fn paste(desk: &mut Desk, who: usize, at: Position, fragment: &Fragment) -> Position {
    let end = desk.act(who, |e, c, now| e.paste(c, now, at, fragment));
    desk.sync();
    desk.check();
    end
}

/// Peer 1 writes as a program: a paragraph with unchecked words.
fn written() -> Desk {
    let mut desk = Desk::with(2, &["Dear all, thanks.", "x"]);
    let old = passage(&desk, 0, "all, ");
    desk.act(0, |e, c, now| {
        e.rewrite(c, now, &old, draft("both of you, "))
    });
    desk.sync();
    assert_eq!(drafts(&desk, 1), ["Dear [both of you, ]thanks.", "x"]);
    desk
}

#[test]
fn unchecked_words_stay_marked_wherever_they_go() {
    let mut desk = written();
    // Typed next to them and into them by a person.
    type_behind(&mut desk, 1, "Dear ", "Sir, ");
    type_behind(&mut desk, 1, "both ", "or none ");
    type_behind(&mut desk, 1, "you, ", "many ");
    desk.sync();
    let now = "Dear Sir, [both ]or none [of you, ]many thanks.";
    assert_eq!(drafts(&desk, 0), [now, "x"]);
    // Split in the middle of them, moved, and joined again.
    let at = desk.behind(1, "both or");
    desk.act(1, |e, c, now| e.split(c, now, at, None));
    let (rear, last) = (desk.id(1, "none"), desk.id(1, "x"));
    desk.act(1, |e, c, now| e.move_block(c, now, rear, Some(last)));
    desk.sync();
    desk.check();
    let parts = ["Dear Sir, [both ]or", "x", " none [of you, ]many thanks."];
    assert_eq!(drafts(&desk, 0), parts);
    desk.act(1, |e, c, now| e.join_with_previous(c, now, rear));
    desk.sync();
    assert_eq!(drafts(&desk, 0)[1], "x none [of you, ]many thanks.");
    for _ in 0..3 {
        undo(&mut desk, 1);
    }
    desk.sync();
    assert_eq!(drafts(&desk, 0), [now, "x"]);
    // Deleted and brought back.
    let (from, to) = (desk.find(1, "Sir"), desk.behind(1, "you"));
    desk.act(1, |e, c, now| e.delete(c, now, from, to, false));
    desk.sync();
    assert_eq!(drafts(&desk, 0)[0], "Dear [, ]many thanks.");
    undo(&mut desk, 1);
    desk.sync();
    desk.join_late();
    assert_eq!(drafts(&desk, 2), [now, "x"]);
}

#[test]
fn a_person_checks_words_and_can_take_that_back() {
    let mut desk = written();
    let (from, to) = (desk.find(1, "both"), desk.behind(1, "both of"));
    desk.act(1, |e, c, now| e.format(c, now, from, to, DRAFT, None));
    desk.sync();
    assert_eq!(drafts(&desk, 0)[0], "Dear both of[ you, ]thanks.");
    undo(&mut desk, 1);
    desk.sync();
    assert_eq!(drafts(&desk, 0)[0], "Dear [both of you, ]thanks.");
}

#[test]
fn a_copy_keeps_where_words_come_from() {
    let mut desk = written();
    type_behind(&mut desk, 1, "both", " or all");
    desk.sync();
    let block = desk.blocks(1)[0].clone();
    let all = |at| Position::new(block.id, at);
    let fragment = copy(&desk, 1, all(5), all(block.len()));
    // A person pastes it: the words of the program are still marked, their own are not.
    let end = desk.behind(1, "x");
    let place = paste(&mut desk, 1, end, &fragment);
    let copied = "x[both] or all[ of you, ]thanks.";
    assert_eq!(drafts(&desk, 0)[1], copied);
    assert_eq!(
        place,
        desk.behind(1, copied.replace(['[', ']'], "").as_str())
    );
    undo(&mut desk, 1);
    desk.sync();
    assert_eq!(drafts(&desk, 0)[1], "x");
    redo(&mut desk, 1);
    desk.sync();
    assert_eq!(drafts(&desk, 0)[1], copied);
}

#[test]
fn an_accepted_suggestion_is_still_unchecked() {
    let mut desk = Desk::with(2, &["Dear all"]);
    let edits = [
        Edit::Rewrite {
            passage: passage(&desk, 0, "all"),
            text: draft("both"),
        },
        Edit::Insert {
            after: Some(desk.id(0, "Dear")),
            blocks: vec![(TEXT.into(), draft("Thanks"))],
        },
    ];
    let _id = desk.act(0, |e, c, now| e.suggest(c, now, &edits));
    desk.sync();
    let parts: Vec<_> = desk.structure(1).suggestions[0]
        .parts
        .iter()
        .map(|p| p.id)
        .collect();
    desk.act(1, |e, c, now| e.accept(c, now, &parts, Keep::New));
    desk.sync();
    desk.check();
    assert_eq!(drafts(&desk, 0), ["Dear [both]", "[Thanks]"]);
}

#[test]
fn several_blocks_are_pasted_into_the_middle_the_start_and_an_empty_block() {
    let mut desk = Desk::with(2, &["one two", "three", "four five", "target", ""]);
    let three = desk.id(0, "three");
    desk.act(0, |e, c, now| e.set_kind(c, now, three, "heading"));
    desk.act(0, |e, c, now| e.set_attribute(c, now, three, 5, Some("2")));
    let image = desk.act(0, |e, c, now| {
        e.insert_block(c, now, Some(three), "image", "")
    });
    let (from, to) = (desk.find(0, "two"), desk.behind(0, "four"));
    desk.act(0, |e, c, now| e.format(c, now, from, to, BOLD, Some(&YES)));
    desk.sync();
    let fragment = copy(&desk, 1, from, to);
    let kinds: Vec<&str> = fragment.blocks.iter().map(|b| b.kind.as_str()).collect();
    assert_eq!(kinds, [TEXT, "heading", "image", TEXT]);

    let target = desk.id(1, "target");
    let middle = ["tartwo", "three", "", "fourget"];
    let cases = [
        (Position::new(target, 3), middle.to_vec(), "four"),
        (
            Position::new(target, 0),
            vec!["two", "three", "", "fourtarget"],
            "four",
        ),
        (
            Position::new(target, 6),
            vec!["targettwo", "three", "", "four"],
            "four",
        ),
        (
            Position::new(desk.blocks(1)[5].id, 0),
            vec!["target", "two", "three", "", "four"],
            "four",
        ),
    ];
    let start = desk.texts(1);
    for (at, expected, end) in cases {
        let place = paste(&mut desk, 1, at, &fragment);
        let texts = desk.texts(0);
        assert_eq!(texts[4..4 + expected.len()], expected, "{at:?}");
        let blocks = desk.blocks(0);
        let index = desk.structure(0).block_of(place.block).expect("block");
        assert!(texts[index][..place.offset].ends_with(end));
        let heading = blocks[4..]
            .iter()
            .find(|b| b.kind == "heading")
            .expect("heading");
        assert_eq!(heading.attributes.get(&5).map(String::as_str), Some("2"));
        assert_eq!(blocks[4..].iter().filter(|b| b.kind == "image").count(), 1);
        let text = heading.segments[0].id.text_key();
        let marks = desk
            .client(0)
            .doc()
            .read_text(text)
            .expect("text")
            .mark_spans();
        assert_eq!(marks.len(), 1);
        undo(&mut desk, 1);
        desk.sync();
        desk.check();
        assert_eq!(desk.texts(0), start);
    }
    // Not into an image, and nothing out of a place that is gone.
    let into = desk.try_act(1, |e, c, now| {
        e.paste(c, now, Position::new(image, 0), &fragment)
    });
    assert_eq!(into, Err(EditorError::NoText));
    let nothing = paste(&mut desk, 1, Position::new(target, 2), &Fragment::default());
    assert_eq!(nothing, Position::new(target, 2));
}

/// A comment is a mark on the text. It is gone with the text and back with it, and it is not copied.
#[test]
fn a_comment_comes_back_with_its_text() {
    let mut desk = Desk::with(2, &["one two three", "x"]);
    let (from, to) = (desk.find(1, "two"), desk.behind(1, "two"));
    let note = CrdtValue::Utf8("why?".into());
    desk.act(1, |e, c, now| {
        e.format(c, now, from, to, COMMENT, Some(&note))
    });
    desk.sync();
    let comments = |desk: &Desk| {
        let blocks = desk.blocks(1);
        let doc = desk.client(1).doc();
        let found = blocks.iter().flat_map(|b| {
            let text = b.text(doc);
            b.marked(doc, COMMENT.id)
                .into_iter()
                .map(move |(range, _)| text[range].to_owned())
                .collect::<Vec<_>>()
        });
        found.collect::<Vec<_>>()
    };
    // The comment is somebody else's than the text, so it counts by range.
    let all = |desk: &Desk| {
        let doc = desk.client(1).doc();
        let texts = desk.blocks(1);
        let texts = texts.iter().flat_map(|b| &b.segments);
        let marks = texts.filter_map(|s| doc.read_text(s.id.text_key()).map(|t| (t, s)));
        let marks = marks.flat_map(|(t, s)| {
            let spans = t.mark_spans_in(s.range.clone()).into_iter();
            spans.map(|m| t.as_str()[m.start..m.end].to_owned())
        });
        marks.collect::<Vec<_>>()
    };
    assert!(comments(&desk).is_empty());
    assert_eq!(all(&desk), ["two"]);
    let block = desk.id(0, "two");
    let old = passage(&desk, 0, "one two");
    type Act<'a> = &'a dyn Fn(&mut Desk);
    let acts: [Act<'_>; 3] = [
        &|desk| desk.act(0, |e, c, now| e.remove_block(c, now, block)),
        &|desk| desk.act(0, |e, c, now| e.delete(c, now, from, to, false).map(drop)),
        &|desk| desk.act(0, |e, c, now| e.rewrite(c, now, &old, "2").map(drop)),
    ];
    for act in acts {
        act(&mut desk);
        desk.sync();
        assert!(all(&desk).is_empty());
        undo(&mut desk, 0);
        desk.sync();
        assert_eq!(all(&desk), ["two"]);
        assert_eq!(seen(&desk, 1), ["one two three", "x"]);
    }
    let fragment = copy(&desk, 0, from, to);
    let end = desk.behind(0, "x");
    paste(&mut desk, 0, end, &fragment);
    assert_eq!(desk.texts(1), ["one two three", "xtwo"]);
    assert_eq!(all(&desk), ["two"]);
}

/// A command that fails leaves the document alone.
#[test]
fn pasting_blocks_next_to_an_open_passage_changes_nothing() {
    for (around, offset) in [("within 14", 7), ("14 days", 0), ("in 14 days", 3)] {
        let mut desk = Desk::with(3, &[around]);
        for (who, new) in [(1, "30"), (2, "7")] {
            super::rewrites::rewrite(&mut desk, who, "14", new);
        }
        desk.sync();
        let before = super::rewrites::seen(&desk, 0);
        let block = |text: &str| nativeview_editor::FragmentBlock {
            kind: TEXT.into(),
            text: text.into(),
            ..Default::default()
        };
        for blocks in [vec![block("x")], vec![block("x"), block("y")]] {
            let copied = Fragment { blocks };
            let at = Position::new(desk.blocks(0)[0].id, offset);
            let result = desk.try_act(0, |e, c, now| e.paste(c, now, at, &copied));
            assert_eq!(result, Err(EditorError::OpenPassage));
            desk.sync();
            desk.check();
            assert_eq!(super::rewrites::seen(&desk, 0), before);
        }
    }
}
