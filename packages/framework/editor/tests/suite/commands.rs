//! Every command for one person: at the edges of blocks, with clusters of characters, and undone.

use nativeview_crdt::CrdtValue;
use nativeview_crdt::text::{MarkExpand, MarkKind};
use nativeview_editor::{EditorError, Position};

use super::harness::{Desk, TEXT};

const BOLD: MarkKind = MarkKind::new(1, MarkExpand::After);
/// A family of three code points, an accent of its own, a flag, and text from right to left.
const CLUSTERS: &str = "a👩‍👩‍👧e\u{301}🇩🇪שָׁלוֹם";

/// Undo leads back through every state and redo forward again.
fn assert_undoable(desk: &mut Desk, states: &[Vec<String>]) {
    for state in states.iter().rev().skip(1) {
        assert!(desk.act(0, |e, c, now| e.undo(c, now)));
        desk.check();
        assert_eq!(&desk.texts(0), state);
    }
    for state in &states[1..] {
        assert!(desk.act(0, |e, c, now| e.redo(c, now)));
        desk.check();
        assert_eq!(&desk.texts(0), state);
    }
}

#[test]
fn split_and_join_at_every_place_come_back_with_undo() {
    let bounds: Vec<usize> = (0..=CLUSTERS.len()).collect();
    for offset in bounds {
        let mut desk = Desk::with(1, &["before", CLUSTERS, "after"]);
        let start = desk.texts(0);
        let block = desk.id(0, CLUSTERS);
        let mut states = vec![start.clone()];
        let caret = desk.act(0, |e, c, now| {
            e.split(c, now, Position::new(block, offset), None)
        });
        desk.check();
        let split = desk.texts(0);
        assert_eq!(split.len(), 4);
        assert_eq!(split.concat(), start.concat());
        // No cluster was cut: both parts begin and end where a reader sees a character end.
        for part in &split[1..3] {
            assert!(["", "a", CLUSTERS].contains(&part.as_str()) || !part.starts_with('\u{200D}'));
            assert!(!part.starts_with('\u{301}') && !part.ends_with('\u{200D}'));
        }
        assert_eq!(caret.offset, 0);
        states.push(split);
        let index = desk.structure(0).block_of(caret.block).unwrap();
        let met = desk.act(0, |e, c, now| e.join_with_previous(c, now, caret.block));
        desk.check();
        assert_eq!(desk.texts(0), start);
        assert_eq!(desk.structure(0).block_of(met.block), Some(index - 1));
        // The id of the rear part leads to the block that has its text now.
        assert_eq!(desk.structure(0).block_of(caret.block), Some(index - 1));
        states.push(start);
        assert_undoable(&mut desk, &states);
    }
}

#[test]
fn a_block_keeps_its_identity_when_it_is_split_and_the_rear_part_knows_where_it_comes_from() {
    let mut desk = Desk::with(1, &["Hello world"]);
    let block = desk.id(0, "Hello");
    let rear = desk.act(0, |e, c, now| {
        e.split(c, now, Position::new(block, 6), Some("heading"))
    });
    let blocks = desk.blocks(0);
    assert_eq!((blocks[0].id, blocks[0].split_from), (block, None));
    assert_eq!(
        (blocks[1].id, blocks[1].split_from),
        (rear.block, Some(block))
    );
    assert_eq!(
        (blocks[0].kind.as_str(), blocks[1].kind.as_str()),
        (TEXT, "heading")
    );
    // Enter at the start puts an empty block in front; the text keeps its identity.
    desk.act(0, |e, c, now| {
        e.split(c, now, Position::new(block, 0), None)
    });
    let blocks = desk.blocks(0);
    assert_eq!(desk.texts(0), ["", "Hello ", "world"]);
    assert_eq!(blocks[1].id, block);
    // Joined into the empty block in front, it is found there.
    desk.act(0, |e, c, now| e.join_with_previous(c, now, block));
    assert_eq!(desk.texts(0), ["Hello ", "world"]);
    assert_eq!(desk.structure(0).block_of(block), Some(0));
}

#[test]
fn enter_at_the_end_starts_a_text_of_its_own() {
    let mut desk = Desk::with(1, &["one"]);
    let end = desk.behind(0, "one");
    let next = desk.act(0, |e, c, now| e.split(c, now, end, None));
    desk.act(0, |e, c, now| e.insert_text(c, now, next, "two", false));
    assert_eq!(desk.texts(0), ["one", "two"]);
    let blocks = desk.blocks(0);
    assert_ne!(blocks[0].id.text, blocks[1].id.text);
    assert_eq!(blocks[1].split_from, None);
}

#[test]
fn text_between_two_joined_parts_belongs_to_the_front_one() {
    let mut desk = Desk::with(1, &["front", "rear"]);
    let rear = desk.id(0, "rear");
    let met = desk.act(0, |e, c, now| e.join_with_previous(c, now, rear));
    let typed = desk.act(0, |e, c, now| e.insert_text(c, now, met, "🚀", false));
    desk.act(0, |e, c, now| e.insert_text(c, now, typed, "!", true));
    assert_eq!(desk.texts(0), ["front🚀!rear"]);
    let bold = CrdtValue::Bool(true);
    let (from, to) = (desk.find(0, "nt"), desk.behind(0, "re"));
    desk.act(0, |e, c, now| e.format(c, now, from, to, BOLD, Some(&bold)));
    let formatted = |desk: &Desk| -> Vec<String> {
        let doc = desk.client(0).doc();
        let blocks = desk.blocks(0);
        let segments = blocks.iter().flat_map(|b| &b.segments);
        segments
            .flat_map(|s| {
                let text = doc.read_text(s.id.text_key()).unwrap();
                let marks = text.mark_spans_in(s.range.clone()).into_iter();
                marks.map(|m| text.as_str()[m.start..m.end].to_owned())
            })
            .collect()
    };
    assert_eq!(formatted(&desk), ["nt🚀!", "re"]);
    // Split exactly there again: what was typed stays in front, with its formatting.
    let seam = desk.behind(0, "🚀!");
    let again = desk.act(0, |e, c, now| e.split(c, now, seam, None));
    desk.check();
    assert_eq!(desk.texts(0), ["front🚀!", "rear"]);
    assert_eq!(again.block, rear, "the rear part has its old identity");
    assert_eq!(formatted(&desk), ["nt🚀!", "re"]);
    desk.act(0, |e, c, now| e.undo(c, now));
    assert_eq!(desk.texts(0), ["front🚀!rear"]);
    // Delete across the seam.
    let (from, to) = (desk.find(0, "ont"), desk.behind(0, "re"));
    desk.act(0, |e, c, now| e.delete(c, now, from, to, false));
    assert_eq!(desk.texts(0), ["frar"]);
    desk.act(0, |e, c, now| e.undo(c, now));
    assert_eq!(desk.texts(0), ["front🚀!rear"]);
}

#[test]
fn a_block_of_many_parts_splits_anywhere_without_mixing_them() {
    for offset in 0..=9 {
        let mut desk = Desk::with(1, &["ab", "cd", "ef", "x"]);
        for text in ["cd", "ef"] {
            let id = desk.id(0, text);
            desk.act(0, |e, c, now| e.join_with_previous(c, now, id));
        }
        // Typed at the seams after joining.
        let seam = desk.behind(0, "ab");
        desk.act(0, |e, c, now| e.insert_text(c, now, seam, "1", false));
        let seam = desk.behind(0, "cd");
        desk.act(0, |e, c, now| e.insert_text(c, now, seam, "23", false));
        let whole = "ab1cd23ef";
        assert_eq!(desk.texts(0), [whole, "x"]);
        let block = desk.id(0, whole);
        desk.act(0, |e, c, now| {
            e.split(c, now, Position::new(block, offset), None)
        });
        desk.check();
        let (front, rear) = whole.split_at(offset);
        assert_eq!(desk.texts(0), [front, rear, "x"], "split at {offset}");
        desk.act(0, |e, c, now| e.undo(c, now));
        desk.check();
        assert_eq!(desk.texts(0), [whole, "x"]);
    }
}

#[test]
fn deleting_over_blocks_leaves_one_and_undo_restores_all() {
    let texts = ["one", "two", "", "three"];
    for (from, to, expected) in [
        ((0, 1), (3, 2), vec!["oree"]),
        ((0, 3), (1, 0), vec!["onetwo", "", "three"]),
        ((1, 0), (1, 3), vec!["one", "", "", "three"]),
        ((0, 0), (3, 5), vec![""]),
        ((2, 0), (3, 0), vec!["one", "two", "three"]),
    ] {
        let mut desk = Desk::with(1, &texts);
        let ids: Vec<_> = desk.blocks(0).iter().map(|b| b.id).collect();
        let at = |(block, offset): (usize, usize)| Position::new(ids[block], offset);
        let (from, to) = (at(from), at(to));
        let place = desk.act(0, |e, c, now| e.delete(c, now, from, to, false));
        desk.check();
        assert_eq!(place, from);
        assert_eq!(desk.texts(0), expected);
        let states = [texts.map(String::from).to_vec(), desk.texts(0)];
        assert_undoable(&mut desk, &states);
    }
}

/// Blocks that share a text, and stand in another order than in it.
#[test]
fn deleting_over_moved_parts_of_one_text() {
    let mut desk = Desk::with(1, &["aabbccdd"]);
    for text in ["dd", "cc", "bb"] {
        let at = desk.find(0, text);
        desk.act(0, |e, c, now| e.split(c, now, at, None));
    }
    let (first, last) = (desk.id(0, "aa"), desk.id(0, "dd"));
    desk.act(0, |e, c, now| e.move_block(c, now, last, Some(first)));
    assert_eq!(desk.texts(0), ["aa", "dd", "bb", "cc"]);
    let (from, to) = (Position::new(first, 1), desk.behind(0, "c"));
    desk.act(0, |e, c, now| e.delete(c, now, from, to, false));
    desk.check();
    assert_eq!(desk.texts(0), ["ac"]);
    desk.act(0, |e, c, now| e.undo(c, now));
    desk.check();
    assert_eq!(desk.texts(0), ["aa", "dd", "bb", "cc"]);
}

#[test]
fn every_block_moves_everywhere_and_back() {
    let texts = ["a", "b", "c", "d"];
    for what in 0..4 {
        for after in [None, Some(0), Some(1), Some(2), Some(3)] {
            let mut desk = Desk::with(1, &texts);
            let ids: Vec<_> = desk.blocks(0).iter().map(|b| b.id).collect();
            let target = after.map(|a: usize| ids[a]);
            desk.act(0, |e, c, now| e.move_block(c, now, ids[what], target));
            desk.check();
            let mut expected = texts.to_vec();
            if after != Some(what) {
                expected.remove(what);
                let at = after.map_or(0, |a| {
                    expected.iter().position(|t| *t == texts[a]).unwrap() + 1
                });
                expected.insert(at, texts[what]);
            }
            assert_eq!(desk.texts(0), expected, "{what} behind {after:?}");
            if after != Some(what) {
                let states = [texts.map(String::from).to_vec(), desk.texts(0)];
                assert_undoable(&mut desk, &states);
            }
        }
    }
}

#[test]
fn blocks_split_off_before_a_move_stay_and_new_ones_go_where_they_are_put() {
    let mut desk = Desk::with(1, &["one two", "x"]);
    let two = desk.find(0, "two");
    desk.act(0, |e, c, now| e.split(c, now, two, None));
    let (one, x) = (desk.id(0, "one"), desk.id(0, "x"));
    desk.act(0, |e, c, now| e.move_block(c, now, one, Some(x)));
    assert_eq!(desk.texts(0), ["two", "x", "one "]);
    let n = desk.find(0, "ne");
    desk.act(0, |e, c, now| e.split(c, now, n, None));
    assert_eq!(desk.texts(0), ["two", "x", "o", "ne "]);
    let o = desk.id(0, "o");
    let o = desk
        .blocks(0)
        .iter()
        .find(|b| b.len() == 1 && b.id != x && b.id != o)
        .map_or(o, |b| b.id);
    desk.act(0, |e, c, now| {
        e.insert_block(c, now, Some(o), TEXT, "between")
    });
    desk.check();
    assert_eq!(desk.texts(0), ["two", "x", "o", "between", "ne "]);
}

#[test]
fn kinds_and_attributes_change_and_come_back() {
    let mut desk = Desk::with(1, &["Hello world"]);
    let block = desk.id(0, "Hello");
    desk.act(0, |e, c, now| e.set_kind(c, now, block, "heading"));
    desk.act(0, |e, c, now| e.set_attribute(c, now, block, 3, Some("2")));
    desk.act(0, |e, c, now| e.set_attribute(c, now, block, 3, Some("4")));
    let rear = desk.act(0, |e, c, now| {
        e.split(c, now, Position::new(block, 6), None)
    });
    let blocks = desk.blocks(0);
    for b in &blocks {
        assert_eq!(
            (b.kind.as_str(), b.attributes.get(&3).map(String::as_str)),
            ("heading", Some("4"))
        );
    }
    // Joined and parted again, the rear part has what it had.
    desk.act(0, |e, c, now| e.set_kind(c, now, rear.block, TEXT));
    desk.act(0, |e, c, now| e.join_with_previous(c, now, rear.block));
    assert_eq!(desk.blocks(0)[0].kind, "heading");
    desk.act(0, |e, c, now| e.undo(c, now));
    assert_eq!(desk.blocks(0)[1].kind, TEXT);
    for expected in [
        ("heading", Some("4")),
        ("heading", Some("4")),
        ("heading", Some("2")),
        ("heading", None),
        (TEXT, None),
    ] {
        desk.act(0, |e, c, now| e.undo(c, now));
        let b = &desk.blocks(0)[0];
        assert_eq!(
            (b.kind.as_str(), b.attributes.get(&3).map(String::as_str)),
            expected
        );
    }
}

#[test]
fn typing_is_one_step_and_offsets_are_checked() {
    let mut desk = Desk::with(1, &[""]);
    let block = desk.blocks(0)[0].id;
    let mut at = Position::new(block, 0);
    for (i, piece) in ["a", "👩‍👩‍👧", "e\u{301}"].into_iter().enumerate() {
        at = desk.act(0, |e, c, now| e.insert_text(c, now, at, piece, i > 0));
    }
    // Inside a cluster means in front of it.
    let inside = Position::new(block, 5);
    desk.act(0, |e, c, now| e.insert_text(c, now, inside, "|", false));
    assert_eq!(desk.texts(0), ["a|👩‍👩‍👧e\u{301}"]);
    desk.act(0, |e, c, now| e.undo(c, now));
    desk.act(0, |e, c, now| e.undo(c, now));
    assert_eq!(desk.texts(0), [""]);
    let error = desk.try_act(0, |e, c, now| {
        e.insert_text(c, now, Position::new(block, 1), "x", false)
    });
    assert_eq!(error, Err(EditorError::OutOfRange { offset: 1, len: 0 }));
    // A separator in pasted text is a line break, not a block.
    desk.act(0, |e, c, now| {
        e.insert_text(c, now, Position::new(block, 0), "p\u{2029}q", false)
    });
    assert_eq!(desk.texts(0), ["p\nq"]);
    assert!(!desk.act(0, |e, c, now| {
        while e.undo(c, now)? {}
        e.undo(c, now)
    }));
}

#[test]
fn blocks_without_text_and_of_unknown_kinds_are_protected() {
    let mut desk = Desk::with(1, &["one", "two"]);
    let one = desk.id(0, "one");
    let image = desk.act(0, |e, c, now| {
        e.insert_block(c, now, Some(one), "image", "")
    });
    let start = Position::new(image, 0);
    assert_eq!(
        desk.try_act(0, |e, c, now| e.insert_text(c, now, start, "x", false)),
        Err(EditorError::NoText)
    );
    assert_eq!(
        desk.try_act(0, |e, c, now| e.join_with_previous(c, now, image)),
        Err(EditorError::NoText)
    );
    // A range over it takes it along.
    let (from, to) = (desk.behind(0, "on"), desk.behind(0, "t"));
    desk.act(0, |e, c, now| e.delete(c, now, from, to, false));
    assert_eq!(desk.texts(0), ["onwo"]);
    desk.act(0, |e, c, now| e.undo(c, now));
    assert_eq!(desk.blocks(0)[1].kind, "image");

    let table = desk.act(0, |e, c, now| {
        e.insert_block(c, now, Some(image), "table/2", "cells")
    });
    let locked = Err(EditorError::Locked("table/2".into()));
    let at = Position::new(table, 0);
    assert_eq!(
        desk.try_act(0, |e, c, now| e.insert_text(c, now, at, "x", false)),
        locked
    );
    assert_eq!(
        desk.try_act(0, |e, c, now| e.split(c, now, at, None)),
        locked
    );
    assert_eq!(
        desk.try_act(0, |e, c, now| e.join_with_previous(c, now, table)),
        locked
    );
    let locked = Err(EditorError::Locked("table/2".into()));
    assert_eq!(
        desk.try_act(0, |e, c, now| e.set_kind(c, now, table, TEXT)),
        locked
    );
    let (from, to) = (desk.find(0, "one"), desk.behind(0, "two"));
    assert_eq!(
        desk.try_act(0, |e, c, now| e.delete(c, now, from, to, false)),
        Err(EditorError::Locked("table/2".into()))
    );
    assert_eq!(desk.texts(0), ["one", "", "cells", "two"]);
    desk.act(0, |e, c, now| e.move_block(c, now, table, None));
    assert_eq!(desk.texts(0), ["cells", "one", "", "two"]);
    desk.act(0, |e, c, now| e.remove_block(c, now, table));
    assert_eq!(desk.texts(0), ["one", "", "two"]);
}

/// A newer version may write entries this one cannot read.
#[test]
fn unknown_entries_are_kept_and_reported() {
    let mut desk = Desk::with(2, &["one"]);
    desk.act(0, |_, c, _| {
        Ok(c.rga_push(super::harness::DOC, &vec![0x82u8, 0x01, 0x18, 0x63])?)
    });
    desk.sync();
    desk.check();
    assert_eq!(desk.structure(1).unknown_entries, 1);
    let one = desk.behind(1, "one");
    desk.act(1, |e, c, now| e.split(c, now, one, None));
    desk.sync();
    desk.check();
    assert_eq!(desk.structure(0).unknown_entries, 1);
    assert_eq!(desk.texts(0), ["one", ""]);
}
