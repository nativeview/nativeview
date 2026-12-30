//! Going around in a table, selecting cells, and finding them again after changes.

use nativeview_collection::{
    CellAt, Collection, Command, EditOn, Environment, Group, Key, Outline, Selection, Shown, Sort, CursorStep, ViewId,
    ViewSpec,
};
use nativeview_query::{EntityId, EntityValue};

use crate::random::Random;
use crate::{Table, collection, fields, text};

/// A table on five deals, `a` to `e`, sorted by amount, with three columns.
struct Sheet {
    table: Table,
    collection: Collection,
    view: ViewId,
    outline: Outline,
    columns: Vec<String>,
    selection: Selection,
}

impl Sheet {
    fn new() -> Self {
        Self::with(ViewSpec { sort: vec![Sort::ascending("amount")], ..ViewSpec::default() })
    }

    fn with(spec: ViewSpec) -> Self {
        let deal = |at: usize| {
            let stage = ["lead", "won"][at % 2];
            fields([("title", text(&format!("Deal {at}"))), ("stage", text(stage)), ("amount", EntityValue::Int(at as i64 * 10))])
        };
        let table: Table = ["a", "b", "c", "d", "e"].iter().zip(0..).map(|(id, at)| (EntityId::from(*id), deal(at))).collect();
        let mut collection = collection(&table, Environment::default());
        let view = collection.open(spec, &table).unwrap();
        let columns = ["title", "stage", "amount"].map(str::to_owned).to_vec();
        let mut sheet = Self { table, collection, view, outline: Outline::default(), columns, selection: Selection::default() };
        sheet.outline.update(sheet.collection.view(view).unwrap());
        sheet
    }

    fn act<R>(&mut self, act: impl FnOnce(&mut Selection, Shown<'_>) -> R) -> R {
        let shown = Shown {
            view: self.collection.view(self.view).unwrap(),
            outline: &self.outline,
            fields: &self.columns,
        };
        act(&mut self.selection, shown)
    }

    fn select(&mut self, record: usize, field: usize) {
        self.act(|selection, shown| selection.select(shown, CellAt { record, field }));
    }

    fn extend(&mut self, record: usize, field: usize) {
        self.act(|selection, shown| selection.extend(shown, CellAt { record, field }));
    }

    fn go(&mut self, step: CursorStep, extend: bool) {
        self.act(|selection, shown| selection.go(shown, step, extend));
    }

    fn next(&mut self, down: bool, back: bool) -> bool {
        self.act(|selection, shown| selection.next(shown, down, back))
    }

    /// Changes records, or deletes them, and finds the selection again.
    fn change(&mut self, changes: &[(&str, Option<i64>)]) {
        for (id, amount) in changes {
            let id = EntityId::from(*id);
            match amount {
                Some(amount) => {
                    let record = self.table.entry(id.clone()).or_default();
                    record.insert("amount".to_owned(), EntityValue::Int(*amount));
                }
                None => drop(self.table.remove(&id)),
            }
            self.collection.apply([(&id, self.table.get(&id))]);
        }
        self.refresh();
    }

    fn refresh(&mut self) {
        self.outline.update(self.collection.view(self.view).unwrap());
        self.act(Selection::follow);
    }

    /// The cursor and the selected cells: `b.stage [b c d] [stage amount]`.
    fn shown(&mut self) -> String {
        let Some((record, field)) = self.selection.current() else {
            assert_eq!((self.selection.cursor(), self.selection.range()), (None, None));
            return "nothing".to_owned();
        };
        let current = format!("{}.{field}", record.as_str());
        let cursor = self.selection.cursor().unwrap();
        self.act(|selection, shown| {
            assert!(selection.contains(cursor));
            assert_eq!(selection.current().unwrap().0, shown.outline.record(shown.view, cursor.record).unwrap());
            assert_eq!(selection.current().unwrap().1, shown.fields[cursor.field]);
            let (records, columns) = selection.cells(shown);
            assert_eq!(selection.is_range(), records.len() * columns.len() > 1);
            if !selection.is_range() {
                return current;
            }
            let records: Vec<&str> = records.iter().map(EntityId::as_str).collect();
            format!("{current} [{}] [{}]", records.join(" "), columns.join(" "))
        })
    }
}

#[test]
fn a_cell_is_selected_and_left() {
    let mut sheet = Sheet::new();
    assert_eq!(sheet.shown(), "nothing");
    assert!(!sheet.next(false, false));
    // The first key goes to the first cell.
    sheet.go(CursorStep::Down(1), false);
    assert_eq!(sheet.shown(), "a.title");
    for (step, to) in [
        (CursorStep::Down(2), "c.title"),
        (CursorStep::After, "c.stage"),
        (CursorStep::Last, "c.amount"),
        (CursorStep::After, "c.amount"),
        (CursorStep::Bottom, "e.amount"),
        (CursorStep::Down(1), "e.amount"),
        (CursorStep::Up(2), "c.amount"),
        (CursorStep::Before, "c.stage"),
        (CursorStep::Top, "a.stage"),
        (CursorStep::Up(9), "a.stage"),
        (CursorStep::First, "a.title"),
        (CursorStep::Before, "a.title"),
    ] {
        sheet.go(step, false);
        assert_eq!(sheet.shown(), to, "{step:?}");
    }
    // The closest cell there is.
    sheet.select(99, 99);
    assert_eq!(sheet.shown(), "e.amount");
    sheet.act(|selection, _| selection.clear());
    assert_eq!(sheet.shown(), "nothing");
}

#[test]
fn cells_are_selected_from_the_cursor_on() {
    let mut sheet = Sheet::new();
    sheet.select(2, 1);
    sheet.go(CursorStep::Down(1), true);
    assert_eq!(sheet.shown(), "c.stage [c d] [stage]");
    sheet.go(CursorStep::After, true);
    assert_eq!(sheet.shown(), "c.stage [c d] [stage amount]");
    // Back over the cursor to the other side.
    sheet.go(CursorStep::Up(1), true);
    sheet.go(CursorStep::Up(1), true);
    assert_eq!(sheet.shown(), "c.stage [b c] [stage amount]");
    sheet.go(CursorStep::First, true);
    assert_eq!(sheet.shown(), "c.stage [b c] [title stage]");
    sheet.extend(4, 1);
    assert_eq!(sheet.shown(), "c.stage [c d e] [stage]");
    // A key without Shift goes on from the cursor.
    sheet.go(CursorStep::Up(1), false);
    assert_eq!(sheet.shown(), "b.stage");

    assert!(!sheet.act(|selection, _| selection.collapse()));
    sheet.act(Selection::select_all);
    assert_eq!(sheet.shown(), "b.stage [a b c d e] [title stage amount]");
    assert!(sheet.act(|selection, _| selection.collapse()));
    assert_eq!(sheet.shown(), "b.stage");
    // Extending nothing selects the cell.
    sheet.act(|selection, _| selection.clear());
    sheet.extend(3, 0);
    assert_eq!(sheet.shown(), "d.title");
    sheet.act(|selection, _| selection.clear());
    sheet.act(Selection::select_all);
    assert_eq!(sheet.shown(), "a.title [a b c d e] [title stage amount]");
}

#[test]
fn several_cells_are_filled_in_one_by_one() {
    let mut sheet = Sheet::new();
    sheet.select(1, 0);
    assert!(sheet.next(false, false));
    assert_eq!(sheet.shown(), "b.stage");
    assert!(sheet.next(true, false));
    assert_eq!(sheet.shown(), "c.stage");
    assert!(sheet.next(true, true) && sheet.next(false, true));
    assert_eq!(sheet.shown(), "b.title");
    // Tab leaves the table where it ends.
    assert!(!sheet.next(false, true));
    sheet.select(4, 2);
    assert!(!sheet.next(false, false) && !sheet.next(true, false));

    sheet.select(1, 0);
    sheet.extend(2, 1);
    let around = |sheet: &mut Sheet, down, back| -> Vec<String> {
        let cells = (0..4).map(|_| {
            assert!(sheet.next(down, back));
            let shown = sheet.shown();
            let (cell, rest) = shown.split_once(' ').unwrap();
            assert_eq!(rest, "[b c] [title stage]");
            cell.to_owned()
        });
        cells.collect()
    };
    assert_eq!(around(&mut sheet, false, false), ["b.stage", "c.title", "c.stage", "b.title"]);
    assert_eq!(around(&mut sheet, true, false), ["c.title", "b.stage", "c.stage", "b.title"]);
    assert_eq!(around(&mut sheet, false, true), ["c.stage", "c.title", "b.stage", "b.title"]);
    assert_eq!(around(&mut sheet, true, true), ["c.stage", "b.stage", "c.title", "b.title"]);
}

#[test]
fn the_cursor_stays_with_its_record() {
    let mut sheet = Sheet::new();
    sheet.select(1, 2);
    sheet.change(&[("b", Some(99))]);
    assert_eq!(sheet.shown(), "b.amount");
    assert_eq!(sheet.selection.cursor(), Some(CellAt { record: 4, field: 2 }));
    // Its record is gone: the one in its place is next, or the last one.
    sheet.select(1, 2);
    assert_eq!(sheet.shown(), "c.amount");
    sheet.change(&[("c", None)]);
    assert_eq!(sheet.shown(), "d.amount");
    sheet.select(3, 0);
    sheet.change(&[("b", None)]);
    assert_eq!(sheet.shown(), "e.title");
    sheet.change(&[("a", None), ("d", None), ("e", None)]);
    assert_eq!(sheet.shown(), "nothing");
    sheet.go(CursorStep::Down(1), false);
    sheet.act(Selection::select_all);
    assert_eq!(sheet.shown(), "nothing");
}

#[test]
fn several_cells_stay_selected_while_they_are_next_to_each_other() {
    let mut sheet = Sheet::new();
    sheet.select(1, 0);
    sheet.extend(3, 1);
    // One comes in above them.
    sheet.change(&[("f", Some(-1))]);
    assert_eq!(sheet.shown(), "b.title [b c d] [title stage]");
    // One moves away below them.
    sheet.change(&[("e", Some(-2))]);
    assert_eq!(sheet.shown(), "b.title [b c d] [title stage]");
    // One of them is sorted away: what is between the corners now was never meant.
    sheet.change(&[("d", Some(5))]);
    assert_eq!(sheet.shown(), "b.title");

    let mut sheet = Sheet::new();
    sheet.select(1, 0);
    sheet.extend(3, 1);
    sheet.change(&[("x", Some(25))]);
    assert_eq!(sheet.shown(), "b.title", "a record came in between");

    // A cursor that has left the others takes the selection with it.
    let mut sheet = Sheet::new();
    sheet.select(1, 0);
    sheet.extend(3, 1);
    sheet.next(true, false);
    assert_eq!(sheet.shown(), "c.title [b c d] [title stage]");
    sheet.change(&[("c", Some(500)), ("x", Some(25))]);
    assert_eq!(sheet.shown(), "c.title");
}

#[test]
fn columns_come_go_and_move() {
    let mut sheet = Sheet::new();
    sheet.select(1, 2);
    sheet.columns = ["amount", "title", "stage"].map(str::to_owned).to_vec();
    sheet.refresh();
    assert_eq!(sheet.shown(), "b.amount");
    assert_eq!(sheet.selection.cursor(), Some(CellAt { record: 1, field: 0 }));
    sheet.columns.remove(0);
    sheet.refresh();
    assert_eq!(sheet.shown(), "b.title");
    sheet.columns.clear();
    sheet.refresh();
    assert_eq!(sheet.shown(), "nothing");
}

#[test]
fn closing_a_group_moves_the_cursor_to_what_is_left() {
    let spec = ViewSpec { groups: vec![Group::new("stage")], sort: vec![Sort::ascending("amount")], ..ViewSpec::default() };
    // lead: a c e, won: b d.
    let mut sheet = Sheet::with(spec);
    sheet.select(4, 0);
    assert_eq!(sheet.shown(), "d.title");
    assert!(sheet.outline.set_open(&[text("won")], false));
    sheet.refresh();
    assert_eq!(sheet.shown(), "e.title");
    sheet.outline.open_all();
    sheet.refresh();
    sheet.go(CursorStep::Down(1), false);
    assert_eq!(sheet.shown(), "b.title", "headings are no place for the cursor");
}

#[test]
fn whatever_happens_the_selection_is_what_is_shown() {
    let mut random = Random::new(5);
    let steps = [CursorStep::Up(1), CursorStep::Down(1), CursorStep::Down(3), CursorStep::Before, CursorStep::After, CursorStep::Top, CursorStep::Bottom, CursorStep::First, CursorStep::Last];
    for _ in 0..200 {
        let mut sheet = Sheet::new();
        for _ in 0..30 {
            match random.below(6) {
                0 => sheet.select(random.below(7), random.below(4)),
                1 => sheet.extend(random.below(7), random.below(4)),
                2 | 3 => {
                    let step = steps[random.below(steps.len())];
                    let extend = random.below(2) == 0;
                    sheet.go(step, extend);
                }
                4 => {
                    let (down, back) = (random.below(2) == 0, random.below(2) == 0);
                    sheet.next(down, back);
                }
                _ => {
                    let id = ["a", "b", "c", "d", "e", "f", "g"][random.below(7)];
                    let amount = (random.below(4) > 0).then(|| random.below(60) as i64);
                    sheet.change(&[(id, amount)]);
                }
            }
            // `shown` compares the cursor and the range with what the table shows.
            let _written = sheet.shown();
        }
    }
}

fn key(name: &str) -> Key<'_> {
    Key { name, ..Key::default() }
}

#[test]
fn keys_mean_the_same_everywhere() {
    let go = |step, extend| Some(Command::Go { step, extend });
    let read = |key: Key<'static>| key.command(12, false);
    for (key, command) in [
        (key("ArrowUp"), go(CursorStep::Up(1), false)),
        (Key { shift: true, ..key("ArrowDown") }, go(CursorStep::Down(1), true)),
        (Key { primary: true, ..key("ArrowDown") }, go(CursorStep::Bottom, false)),
        (Key { primary: true, shift: true, ..key("ArrowRight") }, go(CursorStep::Last, true)),
        (key("PageDown"), go(CursorStep::Down(12), false)),
        (key("PageUp"), go(CursorStep::Up(12), false)),
        (key("Home"), go(CursorStep::First, false)),
        (Key { primary: true, ..key("End") }, go(CursorStep::Bottom, false)),
        (key("Tab"), Some(Command::Next { back: false })),
        (Key { shift: true, ..key("Tab") }, Some(Command::Next { back: true })),
        (key("Enter"), Some(Command::Edit)),
        (key("F2"), Some(Command::Edit)),
        (key("Escape"), Some(Command::Collapse)),
        (key("Delete"), Some(Command::Clear)),
        (key(" "), Some(Command::Press)),
        (Key { primary: true, ..key("a") }, Some(Command::SelectAll)),
        (Key { primary: true, ..key("c") }, Some(Command::Copy)),
        (Key { primary: true, ..key("x") }, Some(Command::Cut)),
        (Key { primary: true, ..key("v") }, Some(Command::Paste)),
        (Key { primary: true, ..key("d") }, Some(Command::FillDown)),
        (Key { primary: true, ..key("z") }, Some(Command::Undo)),
        (Key { primary: true, shift: true, ..key("Z") }, Some(Command::Redo)),
        (Key { primary: true, ..key("y") }, Some(Command::Redo)),
        // Letters, digits and signs start an edit.
        (key("a"), Some(Command::Type("a"))),
        (Key { shift: true, ..key("A") }, Some(Command::Type("A"))),
        (key("7"), Some(Command::Type("7"))),
        (key("-"), Some(Command::Type("-"))),
        (key("ü"), Some(Command::Type("ü"))),
        (key("👍🏽"), Some(Command::Type("👍🏽"))),
        // Some signs need Option on a Mac, or AltGr, which counts as Control and Alt.
        (Key { other: true, ..key("@") }, Some(Command::Type("@"))),
        (Key { other: true, primary: true, ..key("€") }, Some(Command::Type("€"))),
        (Key { other: true, ..key("ArrowRight") }, Some(Command::SetOpen(true))),
        (Key { other: true, ..key("ArrowLeft") }, Some(Command::SetOpen(false))),
        (Key { other: true, shift: true, ..key("ArrowRight") }, Some(Command::Indent)),
        (Key { other: true, shift: true, ..key("ArrowUp") }, Some(Command::Raise)),
        (Key { other: true, shift: true, ..key("ArrowDown") }, Some(Command::Lower)),
        (Key { other: true, ..key("ArrowUp") }, None),
        (Key { other: true, shift: true, primary: true, ..key("ArrowUp") }, None),
        (Key { other: true, shift: true, ..key("ArrowLeft") }, Some(Command::Outdent)),
        // Everything else is for others.
        (Key { other: true, primary: true, ..key("ArrowLeft") }, None),
        (Key { other: true, ..key("f") }, None),
        (Key { other: true, ..key("ArrowUp") }, None),
        (Key { primary: true, ..key("s") }, None),
        (Key { primary: true, ..key("Tab") }, None),
        (Key { shift: true, ..key(" ") }, None),
        (Key { shift: true, ..key("Enter") }, None),
        (key("F5"), None),
        (key("Shift"), None),
        (key("Dead"), None),
        (key("Unidentified"), None),
        (key(""), None),
    ] {
        assert_eq!(read(key), command, "{key:?}");
    }
    // Pages have at least one record.
    assert_eq!(key("PageDown").command(0, false), go(CursorStep::Down(1), false));
}

#[test]
fn left_is_where_the_next_column_is_in_arabic() {
    let go = |step| Some(Command::Go { step, extend: false });
    assert_eq!(key("ArrowLeft").command(1, false), go(CursorStep::Before));
    assert_eq!(key("ArrowLeft").command(1, true), go(CursorStep::After));
    assert_eq!(key("ArrowRight").command(1, true), go(CursorStep::Before));
    assert_eq!(Key { primary: true, ..key("ArrowLeft") }.command(1, true), go(CursorStep::Last));
    assert_eq!(key("Home").command(1, true), go(CursorStep::First));
    assert_eq!(Key { other: true, ..key("ArrowLeft") }.command(1, true), Some(Command::SetOpen(true)));
    assert_eq!(Key { other: true, shift: true, ..key("ArrowRight") }.command(1, true), Some(Command::Outdent));
}

#[test]
fn what_starts_an_edit_can_be_chosen() {
    let usual = EditOn::default();
    assert!(!usual.click && usual.double_click && usual.enter && usual.typing && usual.is_possible());
    assert!(!EditOn::NEVER.is_possible());
    assert!(EditOn { enter: true, ..EditOn::NEVER }.is_possible());
    assert!(usual.is_by_pointer() && EditOn { click: true, ..EditOn::NEVER }.is_by_pointer());
    assert!(!EditOn { double_click: false, ..usual }.is_by_pointer() && !EditOn::NEVER.is_by_pointer());
}

#[test]
fn the_end_of_a_selection_is_where_people_came_to() {
    let mut sheet = Sheet::new();
    let end = |sheet: &Sheet| sheet.selection.end().map(|cell| (cell.record, cell.field));
    assert_eq!(end(&sheet), None);
    sheet.select(1, 1);
    assert_eq!(end(&sheet), Some((1, 1)));
    sheet.extend(3, 2);
    assert_eq!(end(&sheet), Some((3, 2)));
    sheet.extend(0, 0);
    assert_eq!(end(&sheet), Some((0, 0)));
    // While the cells are filled in one by one, it is the one that is next.
    sheet.extend(3, 2);
    sheet.next(true, false);
    assert_eq!(end(&sheet), Some((2, 1)));
}
