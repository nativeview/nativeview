//! How people change cells and records in a table.

use std::collections::BTreeMap;

use nativeview_collection_view::prelude::*;
use nativeview_query::{EntityValue, MutationQueue};

use crate::{Sheet, by_stage, seeing, sorted, text};

#[test]
fn a_cell_is_edited_as_in_a_sheet() {
    let sheet = Sheet::plain();
    sheet.click(1, 2);
    assert_eq!(sheet.editor(), None);
    assert_eq!(sheet.press("Enter"), Outcome::Done);
    assert_eq!(sheet.editor().as_deref(), Some("20"));
    let editing = sheet.act(UseTable::editing).unwrap();
    assert!(!editing.is_changed && editing.is_by_key);
    sheet.enter("25");
    assert!(sheet.act(|table| table.commit(true, false)));
    assert_eq!((sheet.editor(), sheet.selected().as_str()), (None, "C.amount"));

    // A letter replaces what is there.
    assert_eq!(sheet.press("7"), Outcome::Done);
    let editing = sheet.act(UseTable::editing).unwrap();
    assert!(editing.is_changed && editing.is_by_key);
    assert_eq!((editing.text.as_str(), editing.record.as_str(), editing.field.as_str()), ("7", "c", "amount"));
    assert!(sheet.act(|table| table.commit(false, true)));
    assert_eq!(sheet.selected(), "C.stage");
    assert_eq!(sheet.lines(), "A lead 10 | B lead 25 | C won 7 | D won 40 | E lead 50");

    // Two clicks edit, and Escape leaves everything as it was.
    assert_eq!(sheet.act(|table| table.press(CellAt { record: 0, field: 0 }, 2, false)), Outcome::Done);
    assert!(!sheet.act(UseTable::editing).unwrap().is_by_key);
    sheet.enter("Nonsense");
    sheet.act(UseTable::cancel);
    assert_eq!((sheet.editor(), sheet.selected().as_str()), (None, "A.title"));
    sheet.undo();
    sheet.undo();
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 30 | D won 40 | E lead 50");
}

#[test]
fn looking_into_a_cell_changes_nothing() {
    let sheet = Sheet::plain();
    sheet.click(0, 2);
    sheet.press("Enter");
    assert!(sheet.act(|table| table.commit(true, false)));
    assert!(!sheet.act(|table| table.collection().undo().unwrap()), "there is nothing to undo");
    sheet.press("Enter");
    sheet.enter("20");
    sheet.act(UseTable::leave);
    assert!(!sheet.act(|table| table.collection().undo().unwrap()));
}

#[test]
fn what_a_cell_cannot_hold_stays_in_the_editor() {
    let sheet = Sheet::plain();
    sheet.click(0, 2);
    sheet.press("Enter");
    sheet.enter("ten");
    assert!(!sheet.act(|table| table.commit(true, false)));
    assert_eq!((sheet.editor().as_deref(), sheet.selected().as_str()), (Some("ten!"), "A.amount"));
    sheet.enter("tent");
    assert_eq!(sheet.editor().as_deref(), Some("tent"), "it is another text now");
    // Who clicks somewhere else has given up on it, and gets to know that.
    sheet.click(2, 0);
    assert_eq!((sheet.editor(), sheet.problem()), (None, Some(Problem::Refused(1))));
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 30 | D won 40 | E lead 50");
    sheet.act(UseTable::forget_problem);
    assert_eq!(sheet.problem(), None);
}

#[test]
fn a_click_elsewhere_keeps_what_was_typed() {
    let sheet = Sheet::new(sorted("amount"));
    sheet.click(0, 2);
    sheet.press("9");
    sheet.enter("99");
    // `A` moves to the end, and `D` is no longer where people clicked. They mean `D`.
    sheet.click(3, 0);
    assert_eq!(sheet.lines(), "B lead 20 | C won 30 | D won 40 | E lead 50 | A lead 99");
    assert_eq!((sheet.editor(), sheet.selected().as_str()), (None, "D.title"));

    // The same for a drag, and for a heading.
    sheet.click(0, 2);
    sheet.press("9");
    sheet.act(|table| table.extend(CellAt { record: 1, field: 2 }));
    assert_eq!(sheet.lines(), "B lead 9 | C won 30 | D won 40 | E lead 50 | A lead 99");
    assert_eq!(sheet.selected(), "B.amount [B C] [amount]");
}

#[test]
fn enter_goes_to_the_record_that_was_below() {
    let sheet = Sheet::new(sorted("amount"));
    sheet.click(1, 2);
    for amount in ["60", "70"] {
        sheet.press("Enter");
        sheet.enter(amount);
        assert!(sheet.act(|table| table.commit(true, false)));
    }
    assert_eq!(sheet.lines(), "A lead 10 | D won 40 | E lead 50 | B lead 60 | C won 70");
    assert_eq!(sheet.selected(), "D.amount");
}

#[test]
fn an_edit_ends_if_its_record_is_gone() {
    let sheet = Sheet::plain();
    sheet.click(1, 0);
    sheet.press("Enter");
    sheet.enter("half a word");
    sheet.surface.store.delete_raw("deals", "b");
    sheet.surface.frame();
    assert_eq!((sheet.editor(), sheet.selected().as_str()), (None, "C.title"));
    // The editor hears that it lost the focus after the next one is open.
    sheet.press("Enter");
    sheet.act(|table| table.leave_cell(&"b".into(), "title"));
    assert_eq!(sheet.editor().as_deref(), Some("C"));
    sheet.enter("Castor");
    sheet.act(|table| table.leave_cell(&"c".into(), "title"));
    assert_eq!((sheet.editor(), sheet.lines().as_str()), (None, "A lead 10 | Castor won 30 | D won 40 | E lead 50"));
    // Hiding the column takes the editor away too, and keeps what was typed.
    sheet.press("Enter");
    sheet.enter("Pollux");
    sheet.act(|table| table.hide("title"));
    assert_eq!((sheet.editor(), sheet.lines().as_str()), (None, "lead 10 | won 30 | won 40 | lead 50"));
    assert_eq!(sheet.act(|table| table.value(&"c".into(), "title")), text("Pollux"));
}

#[test]
fn options_are_picked() {
    let sheet = Sheet::new(seeing(&["title", "stage", "tags", "owner"]));
    sheet.click(0, 1);
    assert_eq!(sheet.press("w"), Outcome::Done);
    // The letter is what people look for, not what the cell will hold.
    assert_eq!(sheet.editor().as_deref(), Some("w"));
    sheet.act(|table| table.pick(&text("won")));
    assert_eq!((sheet.editor(), sheet.lines().split(" | ").next()), (None, Some("A won - -")));
    sheet.press("Enter");
    assert_eq!(sheet.editor().as_deref(), Some(""));
    sheet.act(|table| table.pick(&text("won")));
    assert_eq!(sheet.lines().split(" | ").next(), Some("A - - -"), "picked again, it is taken away");

    // Leaving without a pick is no change, whatever was looked for.
    sheet.press("Enter");
    sheet.enter("lead");
    sheet.click(1, 1);
    assert_eq!(sheet.lines().split(" | ").next(), Some("A - - -"));

    // Of several tags, one after the other.
    let tags = |id: &str| sheet.act(|table| table.value(&id.into(), "tags"));
    let list = |tags: &[&str]| EntityValue::List(tags.iter().map(|tag| text(tag)).collect());
    sheet.click(1, 2);
    sheet.press("Enter");
    for (tag, expected) in [("big", list(&["big"])), ("hot", list(&["big", "hot"])), ("big", list(&["hot"]))] {
        sheet.act(|table| table.pick(&text(tag)));
        assert_eq!(tags("b"), expected);
        assert!(sheet.editor().is_some());
    }
    sheet.act(UseTable::cancel);
    assert_eq!(tags("b"), list(&["hot"]));
    // Without an editor, there is nothing to pick for.
    sheet.act(|table| table.pick(&text("big")));
    assert_eq!(tags("b"), list(&["hot"]));

    sheet.click(1, 3);
    sheet.press("Enter");
    sheet.act(|table| table.pick(&EntityValue::Ref("ann".into())));
    assert_eq!(sheet.act(|table| table.value(&"b".into(), "owner")), EntityValue::Ref("ann".into()));
}

#[test]
fn boxes_are_checked_at_once() {
    let sheet = Sheet::new(seeing(&["title", "done"]));
    let done = || sheet.act(|table| ["a", "b", "c"].map(|id| table.value(&id.into(), "done") == EntityValue::Bool(true)));
    sheet.click(0, 1);
    assert_eq!((sheet.press(" "), done()), (Outcome::Done, [true, false, false]));
    assert_eq!((sheet.press("Enter"), done()), (Outcome::Done, [false, false, false]));
    assert_eq!((sheet.press("x"), sheet.editor()), (Outcome::Ignored, None));
    // All of them become what the first one becomes.
    sheet.click(1, 1);
    sheet.press(" ");
    sheet.drag((0, 1), (2, 0));
    sheet.press(" ");
    assert_eq!(done(), [true, true, true]);
    sheet.undo();
    assert_eq!(done(), [false, true, false]);
    // On any other cell, the space key opens the record.
    sheet.click(2, 0);
    assert_eq!(sheet.press(" "), Outcome::Open("c".into()));
}

#[test]
fn apps_say_what_starts_an_edit() {
    let sheet = Sheet::plain();
    let two = CellAt { record: 0, field: 0 };
    sheet.act(|_| sheet.rules.with_mut(|rules| rules.edit = EditOn { click: true, typing: false, ..EditOn::NEVER }));
    assert_eq!(sheet.act(|table| table.press(two, 1, false)), Outcome::Done);
    assert_eq!(sheet.editor().as_deref(), Some("A"));
    sheet.act(UseTable::cancel);
    assert_eq!(sheet.press("x"), Outcome::Ignored);
    assert_eq!(sheet.press("Enter"), Outcome::Open("a".into()), "Enter is free for something else");

    // One column can only be read.
    let fields = BTreeMap::from([("title".to_owned(), EditOn::NEVER)]);
    sheet.act(|_| sheet.rules.set(Rules { fields, ..Rules::default() }));
    assert_eq!(sheet.act(|table| table.press(two, 1, false)), Outcome::Done);
    assert_eq!(sheet.press("x"), Outcome::Ignored);
    assert_eq!(sheet.act(|table| table.press(two, 2, false)), Outcome::Open("a".into()));
    assert!(!sheet.act(|table| table.edit(None)));
    sheet.drag((0, 0), (1, 2));
    sheet.press("Backspace");
    assert_eq!(sheet.lines(), "A - - | B - - | C won 30 | D won 40 | E lead 50");
    assert_eq!(sheet.problem(), Some(Problem::Refused(2)));
    assert_eq!(sheet.problem().unwrap().to_string(), "2 cells could not take the value");
}

#[test]
fn a_table_to_read_changes_nothing() {
    let sheet = Sheet::plain();
    let before = sheet.lines();
    sheet.act(|_| sheet.rules.set(Rules::read_only()));
    sheet.drag((0, 0), (1, 2));
    for key in ["Backspace", "Mod+x", "Mod+d", "x"] {
        sheet.press(key);
        assert_eq!(sheet.lines(), before, "{key}");
    }
    sheet.paste(&[&["1", "2", "3"][..]; 9]);
    sheet.act(|table| table.fill(4));
    assert_eq!(sheet.act(|table| table.add_record(&[])), None);
    assert!(!sheet.act(UseTable::delete));
    assert_eq!(sheet.lines(), before);
    assert!(matches!(sheet.press("Mod+c"), Outcome::Copied(_)));
    assert!(!sheet.act(|table| table.collection().undo().unwrap()));
}

#[test]
fn cells_are_copied_and_pasted() {
    let sheet = Sheet::plain();
    sheet.drag((0, 1), (1, 2));
    let Outcome::Copied(block) = sheet.press("Mod+c") else { panic!("copied") };
    let copied: Vec<Vec<&str>> = (0..2).map(|row| (0..2).map(|column| block.text(row, column)).collect()).collect();
    assert_eq!(copied, [["lead", "10"], ["lead", "20"]]);
    assert_eq!(sheet.press("Mod+v"), Outcome::Paste);
    sheet.click(2, 1);
    sheet.paste(&[&["lead", "10"], &["lead", "20"]]);
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C lead 10 | D lead 20 | E lead 50");
    assert_eq!(sheet.selected(), "C.stage [C D] [stage amount]");
    // Everything was one step.
    sheet.undo();
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 30 | D won 40 | E lead 50");

    // One cell goes into all that are selected.
    sheet.drag((0, 2), (4, 2));
    sheet.paste(&[&["1"]]);
    assert_eq!(sheet.lines(), "A lead 1 | B lead 1 | C won 1 | D won 1 | E lead 1");
    // What does not fit is left alone, and so is what goes over the edge.
    sheet.click(0, 1);
    sheet.paste(&[&["lost", "5", "over"]]);
    assert_eq!(sheet.lines().split(" | ").next(), Some("A lead 5"));
    assert_eq!(sheet.problem(), Some(Problem::Refused(2)));
    sheet.paste(&[]);
    assert_eq!(sheet.lines().split(" | ").next(), Some("A lead 5"));

    // Cutting takes the cells out.
    sheet.click(0, 2);
    assert!(matches!(sheet.press("Mod+x"), Outcome::Copied(_)));
    assert_eq!(sheet.lines().split(" | ").next(), Some("A lead -"));
}

#[test]
fn records_are_copied_with_all_that_is_shown() {
    let sheet = Sheet::plain();
    assert!(sheet.act(UseTable::copy_records).is_none());
    sheet.drag((1, 1), (2, 1));
    let block = sheet.act(UseTable::copy_records).unwrap();
    assert_eq!(block.size(), (2, 3));
    assert_eq!([0, 1, 2].map(|column| block.text(1, column)), ["C", "won", "30"]);
    // The selection is as it was.
    assert_eq!(sheet.selected(), "B.stage [B C] [stage]");
}

#[test]
fn a_pasted_value_is_the_one_that_was_copied() {
    let sheet = Sheet::new(seeing(&["title", "owner"]));
    // Two people with the same name.
    let owner = |id: &str| sheet.act(|table| table.value(&id.into(), "owner"));
    sheet.act(|table| table.set(&"a".into(), "owner", &EntityValue::Ref("x-1".into())));
    sheet.click(0, 1);
    sheet.press("Mod+c");
    sheet.click(1, 1);
    sheet.paste(&[&["x-1"]]);
    assert_eq!(owner("b"), EntityValue::Ref("x-1".into()));
    // From another program, it is only a text, and nobody is called that.
    sheet.act(|table| table.set(&"a".into(), "owner", &EntityValue::Ref("bob".into())));
    sheet.click(0, 1);
    sheet.press("Mod+c");
    sheet.click(2, 1);
    sheet.paste(&[&["x-1"]]);
    assert_eq!((owner("c"), sheet.problem()), (EntityValue::Null, Some(Problem::Refused(1))));
    sheet.paste(&[&["Ann"]]);
    assert_eq!(owner("c"), EntityValue::Ref("ann".into()));
}

#[test]
fn more_rows_than_records_make_new_ones() {
    let sheet = Sheet::plain();
    sheet.click(4, 0);
    sheet.paste(&[&["E2", "won"], &["F", "lead"], &["G", "?"]]);
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 30 | D won 40 | E2 won 50 | F lead - | G - -");
    assert_eq!(sheet.selected(), "E2.title [E2 F G] [title stage]");
    assert_eq!(sheet.problem(), Some(Problem::Refused(1)));
    sheet.undo();
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 30 | D won 40 | E lead 50");

    // Only if people can add some.
    sheet.act(|_| sheet.rules.with_mut(|rules| rules.add = false));
    sheet.paste(&[&["E2"], &["F"], &["G"]]);
    assert_eq!((sheet.act(UseTable::lines), sheet.problem()), (5, Some(Problem::Refused(2))));

    // They belong to the group of the last record.
    let sheet = Sheet::new(by_stage());
    sheet.click(4, 0);
    sheet.paste(&[&["D"], &["F"]]);
    assert_eq!(sheet.lines(), "lead (3) | A 10 | B 20 | E 50 | won (3) | C 30 | D 40 | F -");

    // An empty table becomes a full one.
    let sheet = Sheet::plain();
    sheet.act(|_| sheet.surface.store.clear());
    sheet.paste(&[&["X", "won", "1"], &["Y", "", "2"]]);
    assert_eq!(sheet.lines(), "X won 1 | Y - 2");
}

/// They come to the first group there is, and people see them there.
#[test]
fn rows_can_be_pasted_where_no_record_is_shown() {
    let sheet = Sheet::new(by_stage());
    for stage in ["lead", "won"] {
        sheet.act(|table| table.set_open(&[text(stage)], false));
    }
    assert_eq!(sheet.lines(), "lead (3) | won (2)");
    sheet.paste(&[&["F", "6"], &["G"]]);
    assert_eq!(sheet.problem(), None);
    assert_eq!(sheet.lines(), "lead (5) | A 10 | B 20 | E 50 | F 6 | G - | won (2)");

    // Without a record, and also if there is no group for one yet.
    let sheet = Sheet::new(by_stage());
    sheet.act(|_| sheet.surface.store.clear());
    sheet.paste(&[&["F", "6"]]);
    assert_eq!((sheet.problem(), sheet.lines().as_str()), (None, "lead (1) | F 6 | won (0)"));
    let sheet = Sheet::new(ViewSpec { groups: vec![Group::new("owner")], ..by_stage() });
    sheet.act(|_| sheet.surface.store.clear());
    sheet.paste(&[&["F", "6"]]);
    assert_eq!(sheet.problem(), None);
    assert!(sheet.lines().ends_with(" (1) | F 6"), "{}", sheet.lines());
}

/// Who ends an edit goes somewhere else. Who loses it stays, and needs the focus back.
#[test]
fn an_edit_that_people_did_not_end_is_an_interruption() {
    let sheet = Sheet::plain();
    let count = || sheet.act(UseTable::interruptions);
    sheet.click(1, 0);
    let ends: [fn(UseTable); 3] = [UseTable::leave, UseTable::cancel, |table| assert!(table.commit(false, false))];
    for end in ends {
        sheet.press("Enter");
        assert!(sheet.editor().is_some());
        sheet.act(end);
        assert_eq!((sheet.editor(), count()), (None, 0));
        sheet.click(1, 0);
    }
    // Others delete or change records without an edit in them.
    sheet.press("Enter");
    sheet.surface.store.delete_raw("deals", "a");
    sheet.surface.frame();
    assert_eq!((sheet.editor().is_some(), count()), (true, 0));
    sheet.surface.store.delete_raw("deals", "b");
    sheet.surface.frame();
    assert_eq!((sheet.editor(), count()), (None, 1));
    sheet.press("Enter");
    let never = [("title".to_owned(), EditOn::NEVER)].into();
    sheet.act(|_| sheet.rules.with_mut(|rules| rules.fields = never));
    assert_eq!((sheet.editor(), count()), (None, 2));
}

#[test]
fn a_new_record_gets_what_is_pasted_and_not_what_the_view_asks_for() {
    // The view shows what is done, and the last record is in the group `lead`. Pasted cells know better.
    let filter = Some(field("done").equals(true));
    let fields = ["title", "stage", "done"].map(str::to_owned).to_vec();
    let sheet = Sheet::new(ViewSpec { fields, filter, ..by_stage() });
    sheet.act(|table| table.set(&"e".into(), "done", &EntityValue::Bool(true)));
    assert_eq!(sheet.lines(), "lead (1) | E lead true | won (0)");
    sheet.click(0, 0);
    sheet.paste(&[&["E", "lead", "TRUE"], &["F", "", "TRUE"], &["G", "won", "FALSE"], &["H"]]);
    assert_eq!(sheet.lines(), "lead (1) | E lead true | won (0) | none (1) | F - true");
    // Rows can be shorter than others. What is missing is empty, as it is for records that were there.
    sheet.act(|_| sheet.spec.with_mut(|spec| spec.filter = None));
    let lines = sheet.lines();
    assert!(lines.contains("G won false") && lines.contains("| H - "), "{lines}");
}

#[test]
fn an_edit_ends_if_the_field_is_locked() {
    let sheet = Sheet::plain();
    sheet.click(1, 0);
    sheet.press("Enter");
    let lock = |fields: &[&str]| {
        let never = fields.iter().map(|field| ((*field).to_owned(), EditOn::NEVER)).collect();
        sheet.act(|_| sheet.rules.with_mut(|rules| rules.fields = never));
    };
    lock(&["amount"]);
    assert_eq!(sheet.editor().as_deref(), Some("B"), "another field is locked");
    lock(&["amount", "title"]);
    assert_eq!((sheet.editor(), sheet.problem()), (None, None));
    // What was typed is lost, and people get to know that.
    lock(&[]);
    sheet.press("Enter");
    sheet.enter("Berta");
    lock(&["title"]);
    assert_eq!((sheet.editor(), sheet.problem()), (None, Some(Problem::Refused(1))));
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 30 | D won 40 | E lead 50");
}

#[test]
fn values_are_dragged_further() {
    let sheet = Sheet::plain();
    sheet.drag((0, 2), (1, 2));
    sheet.act(|table| table.fill(4));
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 30 | D won 40 | E lead 50");
    sheet.act(|table| table.set(&"e".into(), "amount", &EntityValue::Float(7.0)));
    sheet.drag((0, 2), (1, 2));
    sheet.act(|table| table.fill(99));
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 30 | D won 40 | E lead 50");
    assert_eq!(sheet.selected(), "A.amount [A B C D E] [amount]");
    // Upwards.
    sheet.click(4, 2);
    sheet.act(|table| table.fill(2));
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 50 | D won 50 | E lead 50");
    sheet.undo();
    // Into itself is nowhere.
    sheet.drag((1, 2), (3, 2));
    sheet.act(|table| table.fill(2));
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 30 | D won 40 | E lead 50");

    // Mod+D repeats the first one, or the one above.
    sheet.press("Mod+d");
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 20 | D won 20 | E lead 50");
    sheet.click(4, 1);
    sheet.press("Mod+d");
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 20 | D won 20 | E won 50");
    sheet.click(0, 1);
    assert_eq!(sheet.press("Mod+d"), Outcome::Ignored);
}

#[test]
fn records_are_added_where_people_ask() {
    let sheet = Sheet::new(by_stage());
    sheet.act(|table| table.set_open(&[text("lead")], false));
    let new = sheet.act(|table| table.add_record(&[text("lead")])).unwrap();
    // The group opens, and the first cell waits for a title.
    assert_eq!(sheet.lines(), "lead (4) | A 10 | B 20 | E 50 | - - | won (2) | C 30 | D 40");
    assert_eq!(sheet.act(UseTable::editing).unwrap().record, new);
    sheet.enter("New");
    sheet.act(|table| table.commit(true, false));
    assert_eq!(sheet.lines(), "lead (4) | A 10 | B 20 | E 50 | New - | won (2) | C 30 | D 40");
    assert_eq!(sheet.selected(), "C.title");
    sheet.undo();
    sheet.undo();
    assert_eq!(sheet.lines(), "lead (3) | A 10 | B 20 | E 50 | won (2) | C 30 | D 40");
    assert_eq!(sheet.act(|table| table.add_record(&[text("nowhere")])), None);
    assert_eq!(sheet.problem(), Some(Problem::Failed(PlaceOrWriteError::Place(PlaceError::NoGroup))));

    // One that the filter keeps out is there, and people get to know it.
    let big = field("amount").above(25.0);
    let sheet = Sheet::new(ViewSpec { filter: Some(big), ..seeing(&["title", "amount"]) });
    assert!(sheet.act(|table| table.add_record(&[])).is_some());
    assert_eq!((sheet.editor(), sheet.problem()), (None, Some(Problem::NotShown)));
}

#[test]
fn a_record_is_added_where_people_are() {
    let sheet = Sheet::new(by_stage());
    let add = |line: Option<usize>| {
        assert!(sheet.act(|table| table.add_near(line)).is_some(), "{:?}", sheet.problem());
        sheet.enter("X");
        sheet.act(UseTable::leave);
        let lines = sheet.lines();
        sheet.undo();
        sheet.undo();
        lines
    };
    assert_eq!(add(Some(6)), "lead (3) | A 10 | B 20 | E 50 | won (3) | C 30 | D 40 | X -");
    assert_eq!(add(Some(4)), "lead (3) | A 10 | B 20 | E 50 | won (3) | C 30 | D 40 | X -", "on the heading");
    assert_eq!(add(None), "lead (4) | A 10 | B 20 | E 50 | X - | won (2) | C 30 | D 40", "nobody is anywhere yet");
    // Everything is closed: the group opens.
    sheet.act(|table| table.set_open(&[text("lead")], false));
    sheet.act(|table| table.set_open(&[text("won")], false));
    assert_eq!(sheet.selected(), "nothing");
    assert_eq!(add(None), "lead (4) | A 10 | B 20 | E 50 | X - | won (2)");

    // Around the heading of a group with others in it, it is the first of them.
    let sheet = Sheet::new(ViewSpec { groups: vec![Group::new("stage"), Group::new("done")], ..by_stage() });
    assert_eq!(sheet.lines(), "lead (3) | none (3) | A 10 | B 20 | E 50 | none (0) | won (2) | none (2) | C 30 | D 40 | none (0)");
    let new = sheet.act(|table| table.add_near(Some(6))).unwrap();
    let value = |field: &str| sheet.act(|table| table.value(&new, field));
    assert_eq!((value("stage"), value("done")), (text("won"), EntityValue::Null));

    // Without any group, it makes the one for records without a value.
    let groups = ["stage", "done"].map(|field| Group { hide_empty: true, ..Group::new(field) }).to_vec();
    let sheet = Sheet::new(ViewSpec { groups, ..by_stage() });
    sheet.act(|_| sheet.surface.store.clear());
    assert_eq!(sheet.lines(), "");
    assert!(sheet.act(|table| table.add_near(None)).is_some(), "{:?}", sheet.problem());
    sheet.enter("X");
    sheet.act(UseTable::leave);
    assert_eq!(sheet.lines(), "none (1) | none (1) | X -");
    // Nor without groups at all.
    let sheet = Sheet::plain();
    assert!(sheet.act(|table| table.add_near(Some(2))).is_some());
    assert_eq!(sheet.selected(), "-.title");
}

#[test]
fn records_are_deleted() {
    let sheet = Sheet::plain();
    sheet.drag((1, 0), (2, 1));
    assert!(sheet.act(UseTable::delete));
    assert_eq!(sheet.lines(), "A lead 10 | D won 40 | E lead 50");
    assert_eq!(sheet.selected(), "D.title");
    sheet.undo();
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 30 | D won 40 | E lead 50");
}

#[test]
fn a_button_deletes_its_record() {
    let sheet = Sheet::plain();
    sheet.click(3, 1);
    // What people typed elsewhere is kept.
    sheet.press("Enter");
    assert!(sheet.act(|table| table.delete_record(&"b".into())));
    assert_eq!(sheet.lines(), "A lead 10 | C won 30 | D won 40 | E lead 50");
    assert_eq!((sheet.editor(), sheet.selected().as_str()), (None, "D.stage"));
    // If it is the selected one, the next one has its place.
    assert!(sheet.act(|table| table.delete_record(&"d".into())));
    assert_eq!((sheet.lines().as_str(), sheet.selected().as_str()), ("A lead 10 | C won 30 | E lead 50", "E.stage"));
    sheet.undo();
    assert_eq!(sheet.lines(), "A lead 10 | C won 30 | D won 40 | E lead 50");
    sheet.act(|table| table.edit(None));
    sheet.act(|_| sheet.rules.set(Rules { delete: false, ..Rules::default() }));
    assert!(!sheet.act(|table| table.delete_record(&"a".into())));
    assert_eq!(sheet.lines(), "A lead 10 | C won 30 | D won 40 | E lead 50");
}

#[test]
fn a_full_outbox_is_a_problem_people_see() {
    let sheet = Sheet::plain();
    sheet.surface.store.with_cache_and_outbox(|_, outbox| {
        *outbox = MutationQueue::with_client_id(1).with_max_queue_len(1);
    });
    sheet.drag((0, 0), (1, 0));
    sheet.press("Backspace");
    assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 30 | D won 40 | E lead 50");
    assert_eq!(sheet.problem().unwrap().to_string(), "more than 1 changes would wait for the server");
    // The next thing that works takes it away.
    sheet.click(0, 0);
    sheet.press("Backspace");
    assert_eq!(sheet.problem(), None);
}
