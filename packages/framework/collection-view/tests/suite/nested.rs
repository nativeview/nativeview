//! Records below others in a table: opening and closing them, moving them in and out, adding and deleting them.

use std::collections::BTreeMap;

use nativeview_collection_view::prelude::*;
use nativeview_query::{CommitOutcome, EntityId, EntityValue, MutationKind};
use nativeview_reactive::untrack;

use crate::{Sheet, by_stage, seeing, sorted};

/// `B` and `C` are below `A`, `D` is below `C`, and `E` is at the top.
const ABOVE: [(&str, &str); 3] = [("b", "a"), ("c", "a"), ("d", "c")];

fn nesting(spec: ViewSpec) -> ViewSpec {
    ViewSpec { nest: Some("above".to_owned()), ..spec }
}

fn nested() -> Sheet {
    Sheet::nested(nesting(seeing(&["title", "amount"])), &ABOVE)
}

/// The lines, with a dash for each record one is below, and `+` if it is closed: `A -B -C+ E`.
fn tree(sheet: &Sheet) -> String {
    sheet.act(|table| {
        untrack(|| {
            let line = |at| {
                table.line(at, |_, line| match line {
                    Line::Heading { group, .. } => format!("[{}]", group.value().as_str().unwrap_or("none")),
                    Line::Record { id, depth, children, is_open, .. } => {
                        let title = table.value(id, "title").as_str().unwrap_or("new").to_owned();
                        let closed = if children > 0 && !is_open { "+" } else { "" };
                        format!("{}{title}{closed}", "-".repeat(depth))
                    }
                })
            };
            (0..table.lines()).map(|at| line(at).unwrap()).collect::<Vec<_>>().join(" ")
        })
    })
}

/// The server has the record that was added last, under this id.
fn name_last(sheet: &Sheet, id: &str) {
    sheet.surface.store.with_cache_and_outbox(|cache, outbox| {
        let last = outbox.mutations().iter().rfind(|mutation| matches!(mutation.kind, MutationKind::Insert { .. }));
        let token = outbox.begin_dispatch(last.unwrap().id, 2_000).unwrap();
        let outcome = CommitOutcome { server_id: Some(id.into()), server_row: None, stamp: None };
        assert!(outbox.commit_mutation(cache, token, outcome));
    });
    sheet.surface.frame();
}

#[test]
fn keys_open_and_close_what_is_below_a_record() {
    let sheet = nested();
    assert_eq!(tree(&sheet), "A -B -C --D E");
    sheet.click(3, 1);
    for (key, cursor, lines) in [
        // Nothing is below `D`, so it goes to the one above.
        ("Alt+ArrowLeft", "C.amount", "A -B -C --D E"),
        ("Alt+ArrowLeft", "C.amount", "A -B -C+ E"),
        ("Alt+ArrowLeft", "A.amount", "A -B -C+ E"),
        ("Alt+ArrowLeft", "A.amount", "A+ E"),
        ("Alt+ArrowLeft", "A.amount", "A+ E"),
        ("Alt+ArrowRight", "A.amount", "A -B -C+ E"),
        ("Alt+ArrowRight", "B.amount", "A -B -C+ E"),
        ("Alt+ArrowRight", "B.amount", "A -B -C+ E"),
        // Without Alt they go to other cells, whatever is open.
        ("ArrowLeft", "B.title", "A -B -C+ E"),
        ("ArrowDown", "C.title", "A -B -C+ E"),
        ("ArrowDown", "E.title", "A -B -C+ E"),
    ] {
        assert_eq!(sheet.press(key), Outcome::Done, "{key}");
        assert_eq!((sheet.selected().as_str(), tree(&sheet).as_str()), (cursor, lines), "{key}");
    }
}

#[test]
fn several_records_close_at_once() {
    let sheet = nested();
    sheet.drag((0, 0), (2, 1));
    sheet.press("Alt+ArrowLeft");
    // `C` is not shown any more, so only the cursor is left.
    assert_eq!((tree(&sheet).as_str(), sheet.selected().as_str()), ("A+ E", "A.title"));
    sheet.press("Alt+ArrowRight");
    assert_eq!(tree(&sheet), "A -B -C+ E");
    sheet.drag((3, 0), (0, 0));
    sheet.press("Alt+ArrowRight");
    assert_eq!((tree(&sheet).as_str(), sheet.selected().as_str()), ("A -B -C --D E", "E.title"));
}

#[test]
fn the_cursor_goes_to_the_record_that_closes_around_it() {
    let sheet = nested();
    sheet.click(3, 0);
    sheet.press("Enter");
    sheet.enter("Dora");
    sheet.act(|table| table.set_record_open(&"a".into(), false));
    assert_eq!((sheet.editor(), sheet.selected().as_str(), tree(&sheet).as_str()), (None, "A.title", "A+ E"));
    // What was typed is kept.
    sheet.act(|table| table.set_record_open(&"a".into(), true));
    assert_eq!((tree(&sheet).as_str(), sheet.selected().as_str()), ("A -B -C --Dora E", "A.title"));
    assert!(!sheet.act(|table| {
        table.set_record_open(&"a".into(), false);
        table.select_record(&"d".into())
    }));
}

#[test]
fn the_same_keys_close_groups() {
    let sheet = Sheet::new(by_stage());
    sheet.click(1, 0);
    assert_eq!(sheet.press("Alt+ArrowLeft"), Outcome::Done);
    assert_eq!((sheet.lines().as_str(), sheet.selected().as_str()), ("lead (3) | won (2) | C 30 | D 40", "D.title"));
    sheet.press("Alt+ArrowLeft");
    assert_eq!((sheet.lines().as_str(), sheet.selected().as_str()), ("lead (3) | won (2)", "nothing"));
    assert_eq!(sheet.press("Alt+ArrowLeft"), Outcome::Done);
    // The closest one, from the top if there is no cursor.
    sheet.press("Alt+ArrowRight");
    assert_eq!(sheet.lines(), "lead (3) | A 10 | B 20 | E 50 | won (2)");
    sheet.press("Alt+ArrowRight");
    assert_eq!(sheet.press("Alt+ArrowRight"), Outcome::Done);
    assert_eq!(sheet.act(UseTable::lines), 7);

    // With records below others, the group is what is around the ones at the top.
    let sheet = Sheet::nested(nesting(by_stage()), &ABOVE);
    assert_eq!(tree(&sheet), "[lead] A -B -C --D E [won]");
    sheet.click(1, 0);
    let mut seen = Vec::new();
    for _ in 0..3 {
        sheet.press("Alt+ArrowLeft");
        seen.push(tree(&sheet));
    }
    assert_eq!(seen, ["[lead] A -B -C --D E [won]", "[lead] A+ E [won]", "[lead] [won]"]);
    sheet.press("Alt+ArrowRight");
    assert_eq!(tree(&sheet), "[lead] A+ E [won]");
}

#[test]
fn a_flat_table_leaves_these_keys_to_others() {
    let sheet = Sheet::plain();
    sheet.click(1, 1);
    for key in ["Alt+ArrowLeft", "Alt+ArrowRight", "Alt+Shift+ArrowLeft", "Alt+Shift+ArrowRight"] {
        assert_eq!(sheet.press(key), Outcome::Ignored, "{key}");
    }
    assert_eq!(sheet.selected(), "B.stage");
    // Nothing is below anything, so these do as little as they can.
    assert_eq!(sheet.act(|table| table.view().with_below(&["b".into(), "b".into()])), [EntityId::from("b")]);
    assert_eq!(sheet.act(|table| table.add_below(&"b".into())), None);
    assert_eq!(sheet.problem(), Some(PlaceError::Flat.into()));
}

#[test]
fn records_go_a_level_down_and_up() {
    let sheet = nested();
    sheet.click(4, 0);
    let press = |key: &str| {
        assert_eq!(sheet.press(key), Outcome::Done);
        assert_eq!(sheet.selected(), "E.title");
        tree(&sheet)
    };
    assert_eq!(press("Alt+Shift+ArrowRight"), "A -B -C --D -E");
    assert_eq!(press("Alt+Shift+ArrowRight"), "A -B -C --D --E");
    assert_eq!(press("Alt+Shift+ArrowRight"), "A -B -C --D ---E");
    assert_eq!(press("Alt+Shift+ArrowRight"), "A -B -C --D ---E", "it is the only one below `D`");
    assert_eq!(press("Alt+Shift+ArrowLeft"), "A -B -C --D --E");
    // Each was one step, and the one that did nothing was none.
    assert_eq!(press("Mod+z"), "A -B -C --D ---E");
    assert_eq!(press("Mod+z"), "A -B -C --D --E");
    for _ in 0..3 {
        press("Alt+Shift+ArrowLeft");
    }
    assert_eq!(press("Alt+Shift+ArrowLeft"), "A -B -C --D E");

    sheet.drag((1, 0), (2, 1));
    sheet.press("Alt+Shift+ArrowLeft");
    assert_eq!((tree(&sheet).as_str(), sheet.selected().as_str()), ("A B C -D E", "B.title [B C] [title amount]"));
    sheet.press("Alt+Shift+ArrowRight");
    assert_eq!((tree(&sheet).as_str(), sheet.selected().as_str()), ("A -B -C --D E", "B.title [B C] [title amount]"));
}

#[test]
fn a_record_that_goes_into_a_closed_one_opens_it() {
    let sheet = nested();
    sheet.act(|table| table.set_record_open(&"a".into(), false));
    sheet.click(1, 1);
    sheet.press("Alt+Shift+ArrowRight");
    assert_eq!((tree(&sheet).as_str(), sheet.selected().as_str()), ("A -B -C --D -E", "E.amount"));
}

#[test]
fn records_only_move_where_the_field_can_change() {
    let sheet = nested();
    sheet.click(4, 0);
    let fields = BTreeMap::from([("above".to_owned(), EditOn::NEVER)]);
    sheet.act(|_| sheet.rules.set(Rules { fields, ..Rules::default() }));
    assert_eq!(sheet.press("Alt+Shift+ArrowRight"), Outcome::Done);
    assert_eq!((tree(&sheet).as_str(), sheet.problem()), ("A -B -C --D E", Some(Problem::Refused(1))));
    // Opening and closing changes no record.
    sheet.act(|_| sheet.rules.set(Rules::read_only()));
    sheet.click(0, 0);
    sheet.press("Alt+ArrowLeft");
    assert_eq!(tree(&sheet), "A+ E");
    assert_eq!(sheet.act(|table| table.add_below(&"a".into())), None);
    assert!(!sheet.act(|table| table.delete_record(&"a".into())));
    assert_eq!(tree(&sheet), "A+ E");
}

#[test]
fn a_record_is_added_below_another() {
    let sheet = nested();
    for id in ["a", "c"] {
        sheet.act(|table| table.set_record_open(&id.into(), false));
    }
    // It is shown, whatever was closed.
    assert!(sheet.act(|table| table.add_below(&"c".into())).is_some());
    assert_eq!((sheet.editor().as_deref(), sheet.selected().as_str()), (Some(""), "-.title"));
    sheet.enter("Dune");
    assert!(sheet.act(|table| table.commit(true, false)));
    assert_eq!(tree(&sheet), "A -B -C --D --Dune E");
    sheet.undo();
    sheet.undo();
    assert_eq!(tree(&sheet), "A -B -C --D E");

    assert_eq!(sheet.act(|table| table.add_below(&"nobody".into())), None);
    assert_eq!(sheet.problem(), Some(PlaceError::NoRecord("nobody".into()).into()));
    // At the top, it is below nobody.
    sheet.act(|table| table.add_record(&[]));
    assert_eq!(tree(&sheet), "A -B -C --D E new");
}

#[test]
fn what_is_below_a_record_is_deleted_with_it() {
    let sheet = nested();
    sheet.click(2, 0);
    assert!(sheet.act(UseTable::delete));
    assert_eq!((tree(&sheet).as_str(), sheet.selected().as_str()), ("A -B E", "E.title"));
    sheet.undo();
    assert_eq!(tree(&sheet), "A -B -C --D E", "it was one step");

    // Also what is not shown, because it is closed or the filter leaves it out.
    sheet.act(|table| table.set_record_open(&"c".into(), false));
    assert!(sheet.act(|table| table.delete_record(&"c".into())));
    assert_eq!(tree(&sheet), "A -B E");
    sheet.undo();
    let all = sheet.act(|_| sheet.spec.get());
    sheet.act(|_| sheet.spec.set(ViewSpec { filter: Some(field("amount").at_most(30)), ..all.clone() }));
    assert_eq!(tree(&sheet), "A -B -C");
    let below = sheet.act(|table| table.view().with_below(&["c".into()]));
    assert_eq!(below, ["c", "d"].map(EntityId::from));
    sheet.drag((1, 0), (2, 0));
    assert!(sheet.act(UseTable::delete));
    sheet.act(|_| sheet.spec.set(all));
    assert_eq!(tree(&sheet), "A E");
}

#[test]
fn pasted_records_stand_beside_the_last_one() {
    let above = [("b", "a"), ("c", "a"), ("d", "c"), ("e", "c")];
    let sheet = Sheet::nested(nesting(ViewSpec { fields: vec!["title".to_owned()], ..sorted("title") }), &above);
    assert_eq!(tree(&sheet), "A -B -C --D --E");
    sheet.click(4, 0);
    sheet.paste(&[&["Elm"], &["Fir"], &["Gum"]]);
    assert_eq!(tree(&sheet), "A -B -C --D --Elm --Fir --Gum");
    assert_eq!(sheet.selected(), "Elm.title [Elm Fir Gum] [title]");
    // What is closed is left out, as it is when it is copied.
    sheet.act(|table| table.set_record_open(&"c".into(), false));
    sheet.drag((0, 0), (2, 0));
    let Outcome::Copied(block) = sheet.press("Mod+c") else {
        panic!("nothing was copied");
    };
    assert_eq!((block.size(), block.text(2, 0)), ((3, 1), "C"));
    sheet.paste(&[&["1"], &["2"], &["3"]]);
    assert_eq!(tree(&sheet), "1 -2 -3+");
}

#[test]
fn a_new_record_stays_what_it_was_when_the_server_names_it() {
    let sheet = nested();
    let first = sheet.act(|table| table.add_below(&"b".into())).unwrap();
    sheet.enter("Elm");
    let edit = sheet.act(UseTable::editing).unwrap();
    name_last(&sheet, "z1");
    // People still type.
    let editing = sheet.act(UseTable::editing).unwrap();
    assert_eq!((editing.record.as_str(), editing.text.as_str(), editing.id), ("z1", "Elm", edit.id));
    assert!(editing.is_changed, "there is nothing to select");
    // An editor that was made before that still belongs to this cell.
    assert!(sheet.act(|table| table.is_edited(&first, "title")));
    assert!(!sheet.act(|table| table.is_edited(&first, "amount")));
    sheet.act(|table| table.leave_cell(&first, "amount"));
    assert_eq!(sheet.editor().as_deref(), Some("Elm"));
    assert!(sheet.act(|table| table.set(&first, "amount", &EntityValue::Float(5.0))));
    assert!(sheet.act(|table| table.commit(false, false)));
    assert_eq!((tree(&sheet).as_str(), sheet.selected().as_str()), ("A -B --Elm -C --D E", "Elm.amount"));

    // Whoever still has the old id means the same record.
    assert_eq!(sheet.act(|table| table.value(&"z1".into(), "amount")), EntityValue::Float(5.0));
    sheet.press("Mod+Home");
    sheet.press("Home");
    assert_eq!(sheet.selected(), "A.title");
    assert!(sheet.act(|table| table.select_record(&first)));
    assert_eq!(sheet.selected(), "Elm.title");
    sheet.press("Enter");
    assert_ne!(sheet.act(UseTable::editing).unwrap().id, edit.id, "it is another edit");
    sheet.act(|table| table.leave_cell(&first, "title"));
    assert_eq!(sheet.editor(), None);
    let second = sheet.act(|table| table.add_below(&first)).unwrap();
    sheet.enter("Fir");
    sheet.act(UseTable::leave);
    sheet.act(|table| table.add_below(&second));
    sheet.act(UseTable::cancel);
    assert_eq!(tree(&sheet), "A -B --Elm ---Fir ----new -C --D E");
    sheet.act(|table| table.set_record_open(&second, false));
    assert_eq!(sheet.selected(), "Fir.title");
    sheet.act(|table| table.set_record_open(&first, false));
    assert_eq!((tree(&sheet).as_str(), sheet.selected().as_str()), ("A -B --Elm+ -C --D E", "Elm.title"));
    sheet.act(|table| table.set_record_open(&first, true));
    assert_eq!(tree(&sheet), "A -B --Elm ---Fir+ -C --D E");
    assert!(sheet.act(|table| table.delete_record(&first)));
    assert_eq!(tree(&sheet), "A -B -C --D E");
}

#[test]
fn a_closed_record_stays_closed_when_the_server_names_it() {
    let sheet = nested();
    let new = sheet.act(|table| table.add_below(&"b".into())).unwrap();
    sheet.enter("Elm");
    sheet.act(UseTable::leave);
    // `D` goes below it, and it closes.
    sheet.act(|table| table.set(&"d".into(), "above", &EntityValue::Ref(new.clone())));
    sheet.act(|table| table.set_record_open(&new, false));
    assert_eq!(tree(&sheet), "A -B --Elm+ -C E");
    name_last(&sheet, "z1");
    assert_eq!((tree(&sheet).as_str(), sheet.selected().as_str()), ("A -B --Elm+ -C E", "Elm.title"));
    sheet.press("Alt+ArrowRight");
    assert_eq!(tree(&sheet), "A -B --Elm ---D -C E");
}
