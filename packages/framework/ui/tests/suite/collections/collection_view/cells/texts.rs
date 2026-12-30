//! Editing texts and numbers.

use nativeview_text_input::{InputMode, TextInputEvent};

use super::*;

const TITLE: &str = "deals-cell-1-0-editor-input";
const AMOUNT: &str = "deals-cell-1-1-editor-input";

fn sheet() -> Sheet {
    Sheet::show("table", seeing(&["title", "amount"]))
}

#[test]
fn an_editor_starts_with_the_value_or_with_what_was_typed() {
    let mut sheet = sheet();
    assert!(!sheet.has(TITLE));
    sheet.set("b", "title", text("Grün"));
    sheet.open(1, 0, None);
    // Everything is selected, so that typing replaces it. The places count bytes.
    assert_eq!(sheet.input(TITLE), ("Grün".to_owned(), 0, 5));
    assert!(sheet.has("deals-cell-1-0-editor") && !sheet.has("deals-cell-0-0-editor"));

    // Back on a phone does the same.
    sheet.key(TITLE, "GoBack");
    sheet.open(1, 0, Some("ü"));
    assert_eq!(sheet.input(TITLE), ("ü".to_owned(), 2, 2));

    sheet.open(1, 1, None);
    assert!(!sheet.has(TITLE));
    assert_eq!(sheet.input(AMOUNT), ("20".to_owned(), 0, 2));
    let row = sheet.surface.store().try_row::<TextInput>(sheet.node(AMOUNT)).unwrap();
    assert_eq!(row.input_mode(), InputMode::Decimal);
    assert!(sheet.tag_of(AMOUNT).contains("aria-label=\"Amount\""));
}

#[test]
fn typing_in_an_editor_does_not_make_a_new_one() {
    let mut sheet = sheet();
    sheet.open(1, 0, None);
    let node = sheet.node(TITLE);
    for text in ["N", "Ne", "New"] {
        sheet.type_in(TITLE, text);
        assert_eq!((sheet.node(TITLE), sheet.input(TITLE).0.as_str()), (node, text));
    }
    assert_eq!(sheet.value("b", "title"), text("B"), "nothing is written before people are done");
}

#[test]
fn keys_write_and_go_on() {
    for (key, to) in [("Enter", (2, 0)), ("Shift+Enter", (0, 0)), ("Tab", (1, 1)), ("Shift+Tab", (1, 0))] {
        let mut sheet = sheet();
        sheet.open(1, 0, None);
        sheet.type_in(TITLE, "New");
        let asked = sheet.asks();
        sheet.key(TITLE, key);
        assert_eq!(sheet.value("b", "title"), text("New"), "{key}");
        assert_eq!((sheet.cursor(), sheet.is_editing(), sheet.has(TITLE)), (to, false, false), "{key}");
        assert_ne!(sheet.asks(), asked, "{key} gives the focus back");
        sheet.act(|table| table.run(Command::Undo));
        assert_eq!(sheet.value("b", "title"), text("B"), "{key} writes once");
    }
}

#[test]
fn escape_leaves_the_cell_as_it_was() {
    let mut sheet = sheet();
    sheet.open(1, 0, None);
    sheet.type_in(TITLE, "New");
    let asked = sheet.asks();
    sheet.key(TITLE, "Escape");
    assert_eq!(sheet.value("b", "title"), text("B"));
    assert_eq!((sheet.cursor(), sheet.is_editing()), ((1, 0), false));
    assert_ne!(sheet.asks(), asked);
}

#[test]
fn a_keyboard_on_the_screen_writes_as_enter_does() {
    let mut sheet = sheet();
    sheet.open(1, 0, None);
    sheet.type_in(TITLE, "New");
    let node = sheet.node(TITLE);
    sheet.send(|batch, at| batch.push_submit(SurfaceId::ROOT, node, at, "New"));
    assert_eq!((sheet.value("b", "title"), sheet.cursor()), (text("New"), (2, 0)));
}

#[test]
fn a_key_that_also_submits_goes_one_cell_further_and_not_two() {
    let mut sheet = sheet();
    sheet.open(1, 0, None);
    let node = sheet.node(TITLE);
    sheet.send(|batch, timestamp| {
        batch.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT, node, timestamp, key: "Enter", code: "Enter", flags: EventFlags::EMPTY, key_code: 13,
        });
        batch.push_submit(SurfaceId::ROOT, node, timestamp, "B");
        batch.push_blur(SurfaceId::ROOT, node, timestamp);
    });
    assert_eq!(sheet.cursor(), (2, 0));
}

#[test]
fn keys_that_compose_a_letter_do_not_end_the_edit() {
    let mut sheet = sheet();
    sheet.open(1, 0, Some("に"));
    let node = sheet.node(TITLE);
    sheet.send(|batch, at| batch.push_composition(SurfaceId::ROOT, node, at, TextInputEvent::CompositionStart, "に"));
    for key in ["Enter", "Tab", "Escape"] {
        sheet.send(|batch, timestamp| {
            batch.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT, node, timestamp, key, code: key, flags: EventFlags::COMPOSING, key_code: 229,
            });
        });
        assert!(sheet.is_editing(), "{key}");
    }
    sheet.send(|batch, at| batch.push_composition(SurfaceId::ROOT, node, at, TextInputEvent::CompositionEnd, "日"));
    sheet.type_in(TITLE, "日");
    sheet.key(TITLE, "Enter");
    assert_eq!(sheet.value("b", "title"), text("日"));
}

#[test]
fn a_text_that_is_no_number_stays_and_says_why() {
    let mut sheet = sheet();
    sheet.open(1, 1, None);
    let calm = sheet.tag_of(AMOUNT);
    assert!(!calm.contains("aria-invalid=\"true\"") && !sheet.has("deals-cell-1-1-editor-problem"), "{calm}");
    sheet.type_in(AMOUNT, "ten");
    let asked = sheet.asks();
    sheet.key(AMOUNT, "Enter");

    assert_eq!((sheet.cursor(), sheet.is_editing()), ((1, 1), true));
    assert_eq!(sheet.input(AMOUNT).0, "ten");
    assert_eq!(sheet.asks(), asked, "the focus stays in the field");
    let tag = sheet.tag_of(AMOUNT);
    assert!(tag.contains("aria-invalid=\"true\""), "{tag}");
    assert!(tag.contains("aria-describedby=\"deals-cell-1-1-editor-problem\""), "{tag}");
    assert_eq!(sheet.says("deals-cell-1-1-editor-problem"), "This is not a number");
    assert!(sheet.tag_of("deals-cell-1-1-editor-problem").contains("role=\"alert\""));

    // Whoever types on may still get there.
    sheet.type_in(AMOUNT, "10");
    assert!(!sheet.has("deals-cell-1-1-editor-problem"));
    sheet.key(AMOUNT, "Tab");
    assert_eq!(sheet.value("b", "amount"), EntityValue::Float(10.0));
}

#[test]
fn every_kind_of_field_says_what_it_takes() {
    let fields = vec![
        Field::new("count", FieldType::Integer), Field::new("day", FieldType::Date), Field::new("seen", FieldType::DateTime),
    ];
    let mut sheet = table_of(fields, &[]);
    let says = ["This is not a whole number", "This is not a date", "This is not a date and a time"];
    for (field, says) in says.into_iter().enumerate() {
        sheet.open(0, field, Some("x"));
        sheet.key(&format!("deals-cell-0-{field}-editor-input"), "Enter");
        assert_eq!(sheet.says(&format!("deals-cell-0-{field}-editor-problem")), says);
    }
}

#[test]
fn going_elsewhere_writes_what_was_typed() {
    let mut sheet = sheet();
    sheet.open(1, 0, None);
    sheet.type_in(TITLE, "New");
    let asked = sheet.asks();
    sheet.blur(TITLE);
    assert_eq!((sheet.value("b", "title"), sheet.is_editing()), (text("New"), false));
    assert_eq!(sheet.asks(), asked, "the focus stays where people went");

    // A field that lost the focus because the next one opened does not close that one.
    sheet.open(1, 0, None);
    let node = sheet.node(TITLE);
    sheet.act(|table| table.select(CellAt { record: 1, field: 1 }));
    sheet.act(|table| table.edit(None));
    sheet.send(|batch, at| batch.push_blur(SurfaceId::ROOT, node, at));
    assert!(sheet.has(AMOUNT));

    // What the field cannot hold is not written.
    sheet.type_in(AMOUNT, "ten");
    sheet.blur(AMOUNT);
    assert_eq!(sheet.value("b", "amount"), EntityValue::Float(20.0));
    assert_eq!(sheet.act(|table| table.problem()), Some(Problem::Refused(1)));
}

#[test]
fn no_text_is_no_value() {
    let mut sheet = sheet();
    sheet.open(1, 1, None);
    sheet.type_in(AMOUNT, "");
    sheet.key(AMOUNT, "Enter");
    assert_eq!(sheet.value("b", "amount"), EntityValue::Null);
}

#[test]
fn the_table_does_not_hear_what_happens_in_an_editor() {
    let mut sheet = sheet();
    sheet.open(1, 0, None);
    for key in ["ArrowLeft", "ArrowDown", "Home", "Backspace", "Delete", " ", "a", "Meta+a", "Meta+z", "Meta+c", "F2"] {
        sheet.key(TITLE, key);
        assert_eq!((sheet.cursor(), sheet.is_editing()), ((1, 0), true), "{key}");
    }
    sheet.click(TITLE, 1, EventFlags::EMPTY);
    sheet.click(TITLE, 2, EventFlags::EMPTY);
    assert!(sheet.is_editing());
    assert_eq!((sheet.value("b", "title"), sheet.value("a", "title")), (text("B"), text("A")));
}

#[test]
fn an_app_can_bring_its_own_editor() {
    let columns = || vec![Column::new("title").editor(|cell: CellContext| {
        Node::new()
            .test_id("own")
            .aria(AriaProps::new().label("Call it own"))
            .on_press(move |_| {
                cell.set(&EntityValue::Text("own".to_owned()));
                cell.close();
            })
            .into_any_view()
    })];
    let mut sheet = table_with(columns, seeing(&["title", "amount"]));
    sheet.open(1, 0, None);
    assert!(sheet.has("own") && !sheet.has(TITLE));
    // It lies in the cell as all others do, and the table hears nothing of what happens there.
    assert!(sheet.has("deals-cell-1-0-editor"));
    sheet.focus("own");
    for key in ["ArrowDown", "Delete", "x", "Meta+a"] {
        sheet.key("own", key);
        assert_eq!((sheet.cursor(), sheet.is_editing()), ((1, 0), true), "{key}");
    }
    // When people are done in it, the focus goes back to the table.
    let (own, asked) = (sheet.node("own"), sheet.asks());
    sheet.press(own);
    assert_eq!((sheet.value("b", "title"), sheet.is_editing(), sheet.has("own")), (text("own"), false, false));
    assert_ne!(sheet.asks(), asked);

    // If they went elsewhere before, it stays there.
    sheet.open(1, 0, None);
    let asked = sheet.asks();
    sheet.act(|table| table.leave());
    assert_eq!((sheet.asks(), sheet.has("own")), (asked, false));
    // These keys end every edit.
    for (key, to) in [("Escape", (1, 0)), ("Tab", (1, 1))] {
        sheet.open(1, 0, None);
        sheet.key("own", key);
        assert_eq!((sheet.is_editing(), sheet.cursor()), (false, to), "{key}");
        // Also if the editor did not take the focus. Nothing else happens then.
        sheet.open(1, 0, None);
        for other in ["ArrowDown", "Delete", "x"] {
            sheet.key("deals-grid", other);
            assert_eq!((sheet.cursor(), sheet.is_editing()), ((1, 0), true), "{other}");
        }
        sheet.key("deals-grid", key);
        assert_eq!((sheet.is_editing(), sheet.cursor()), (false, to), "{key}");
    }
}

/// A new record gets another id once the server knows it, and others can bring it to another line. Nothing is selected
/// then that people typed: the next letter would replace it.
#[test]
fn an_editor_that_moves_keeps_what_was_typed() {
    let mut sheet = Sheet::show("table", ViewSpec { sort: vec![Sort::ascending("amount")], ..seeing(&["title", "amount"]) });
    sheet.open(1, 0, None);
    sheet.type_in(TITLE, "Bern");
    sheet.set("b", "amount", EntityValue::Float(45.0));
    let moved = "deals-cell-3-0-editor-input";
    assert_eq!(sheet.input(moved), ("Bern".to_owned(), 4, 4));

    let new = sheet.act(|table| table.add_record(&[])).unwrap();
    let editor = (0..6).map(|line| format!("deals-cell-{line}-0-editor-input")).find(|id| sheet.has(id)).unwrap();
    sheet.type_in(&editor, "Oslo");
    let node = sheet.node(&editor);
    sheet.confirm("n");
    assert_eq!(sheet.act(|table| table.editing()).unwrap().record, EntityId::from("n"));
    assert_eq!((sheet.node(&editor), sheet.input(&editor).0), (node, "Oslo".to_owned()), "it is the same field");
    // It still writes, under the old name.
    sheet.key(&editor, "Enter");
    assert_eq!(sheet.value(new.as_str(), "title"), text("Oslo"));
}
