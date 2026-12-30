//! Cells are copied and pasted.

use super::*;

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

/// On the page of a record, its fields are below each other. Nobody sees the other records there.
#[test]
fn a_record_gets_its_values_from_the_clipboard_and_the_others_nothing() {
    let sheet = Sheet::plain();
    let paste = |rows: &[&[&str]]| {
        sheet.act(|table| table.paste_into_record(cells(rows)));
        let (lines, problem) = (sheet.lines(), sheet.problem());
        sheet.undo();
        assert_eq!(sheet.lines(), "A lead 10 | B lead 20 | C won 30 | D won 40 | E lead 50");
        (lines, problem)
    };
    let all = |b: &str| format!("A lead 10 | {b} | C won 30 | D won 40 | E lead 50");
    sheet.click(1, 0);
    // A column goes down the fields, and so does a row.
    assert_eq!(paste(&[&["X"], &["won"], &["7"]]), (all("X won 7"), None));
    assert_eq!(paste(&[&["X", "won", "7"]]), (all("X won 7"), None));
    // Of a table, only the first row has a place.
    assert_eq!(paste(&[&["X", "won"], &["Y", "lead"], &["Z", "lead"]]), (all("X won 20"), Some(Problem::Refused(4))));
    // What comes after the last field has none either.
    sheet.click(1, 1);
    assert_eq!(paste(&[&["won"], &["7"], &["8"], &["9"]]), (all("B won 7"), Some(Problem::Refused(2))));
    // One value goes into all fields that are selected.
    sheet.drag((1, 0), (1, 2));
    assert_eq!(paste(&[&["5"]]), (all("5 lead 5"), Some(Problem::Refused(1))));
    // The last record gets no new one below it.
    sheet.click(4, 0);
    assert_eq!(
        paste(&[&["X", "won"], &["Y", "lead"]]),
        ("A lead 10 | B lead 20 | C won 30 | D won 40 | X won 50".to_owned(), Some(Problem::Refused(2)))
    );
}

#[test]
fn nothing_is_pasted_into_a_record_that_is_gone() {
    let sheet = Sheet::plain();
    sheet.act(|_| sheet.surface.store.clear());
    sheet.act(|table| table.paste_into_record(cells(&[&["X"], &["won"]])));
    assert_eq!((sheet.lines().as_str(), sheet.problem()), ("", Some(Problem::Refused(2))));
}

/// A column that was copied here keeps its values when it goes down the fields.
#[test]
fn a_turned_value_is_the_one_that_was_copied() {
    let sheet = Sheet::new(seeing(&["owner", "above"]));
    sheet.act(|table| table.set(&"a".into(), "owner", &EntityValue::Ref("x-1".into())));
    sheet.act(|table| table.set(&"b".into(), "owner", &EntityValue::Ref("x-2".into())));
    sheet.drag((0, 0), (1, 0));
    assert!(matches!(sheet.press("Mod+c"), Outcome::Copied(_)));
    let copied = cells(&[&["x-1"], &["x-2"]]);
    assert!(sheet.act(|table| table.has_copied(&copied)) && !sheet.act(|table| table.has_copied(&cells(&[&["x-1"]]))));
    sheet.click(2, 0);
    sheet.act(|table| table.paste_into_record(copied));
    let value = |field: &str| sheet.act(|table| table.value(&"c".into(), field));
    // The second one is a person, and no deal.
    assert_eq!(value("owner"), EntityValue::Ref("x-1".into()));
    assert_eq!((value("above"), sheet.problem()), (EntityValue::Null, Some(Problem::Refused(1))));
}

/// A picture on the page of a record is no field for the keys. What people do to all fields leaves it alone.
#[test]
fn fields_that_are_set_aside_are_not_copied_or_emptied() {
    let sheet = Sheet::plain();
    let seen = sheet.surface.watch({
        let table = sheet.table;
        move || table.fields()
    });
    sheet.click(0, 1);
    sheet.act(|table| table.set_aside(vec!["stage".to_owned()]));
    assert_eq!(sheet.lines(), "A 10 | B 20 | C 30 | D 40 | E 50");
    assert_eq!(sheet.selected(), "A.amount", "the cursor goes to the field that has the place now");
    sheet.act(|table| table.set_aside(vec!["stage".to_owned()]));
    assert_eq!(taken(&seen), [vec!["title", "stage", "amount"], vec!["title", "amount"]], "the same again is no news");
    sheet.drag((0, 0), (0, 1));
    let Outcome::Copied(block) = sheet.press("Mod+c") else { panic!("copied") };
    assert_eq!(block.size(), (1, 2));
    assert_eq!(sheet.press("Delete"), Outcome::Done);
    sheet.act(|table| table.set_aside(Vec::new()));
    assert_eq!(sheet.lines(), "- lead - | B lead 20 | C won 30 | D won 40 | E lead 50");
}
