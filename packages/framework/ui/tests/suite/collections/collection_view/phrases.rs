//! What a collection says in words of its own, and that an app can say all of it in another language.

use std::cell::RefCell;
use std::collections::BTreeSet;

use nativeview_collection_view::prelude::field;
use nativeview_i18n::LocaleId;
use nativeview_tables::tables::Typography;
use nativeview_abi::NV_POINTER_TYPE_MOUSE;
use nativeview_test_support::text::{TextScope, subtree_text};

use super::board::{carry, drop_at, ordered, take};
use super::*;

thread_local! {
    /// The phrases that were asked for.
    static ASKED: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

/// The name of a phrase, without what it is about.
fn name_of(phrase: &Phrase<'_>) -> String {
    let all = format!("{phrase:?}");
    all.split([' ', '(']).next().unwrap_or_default().to_owned()
}

/// Puts marks around everything.
fn mark(phrase: &Phrase<'_>) -> String {
    ASKED.with_borrow_mut(|asked| asked.insert(name_of(phrase)));
    format!("⟦{phrase}⟧")
}

/// What an app calls things in the tests, how values are written, and keys. No phrase has any of these words, besides
/// those that are about them.
const NOT_OURS: &str = "Deal Stage Owner Amount Closes Tags Done Part of A B C D E Lead Won Ann Bell AB hot Dec C Z Ctrl \
    December Sun Mon Tue Wed Thu Fri Sat";

/// The words in a text that are not in marks.
fn unmarked(text: &str) -> Vec<&str> {
    let (mut depth, mut from, mut outside) = (0, 0, Vec::new());
    for (at, mark) in text.match_indices(['⟦', '⟧']) {
        if depth == 0 {
            outside.push(&text[from..at]);
        }
        depth += if mark == "⟦" { 1 } else { -1 };
        from = at + mark.len();
    }
    assert_eq!(depth, 0, "a text begins that does not end: {text}");
    outside.push(&text[from..]);
    let words = outside.iter().flat_map(|text| text.split(|char: char| !char.is_alphanumeric()));
    let words = words.filter(|word| word.contains(char::is_alphabetic));
    words.filter(|word| !NOT_OURS.split_whitespace().any(|known| known == *word)).collect()
}

/// Everything that people read or hear in a page and that nobody marked.
fn forgotten(html: &str) -> Vec<String> {
    let (mut texts, mut text) = (Vec::new(), String::new());
    for part in html.split_inclusive('>') {
        let (before, tag) = part.split_once('<').unwrap_or((part, ""));
        text.push_str(before);
        text.push('\n');
        for name in ["aria-label", "aria-description", "aria-roledescription", "aria-valuetext", "placeholder", "title", "alt"] {
            let value = tag.split_once(&format!(" {name}=\"")).and_then(|(_, rest)| rest.split_once('"'));
            texts.extend(value.map(|(value, _)| value.to_owned()));
        }
    }
    texts.push(text);
    let texts = texts.iter().map(|text| text.replace("&lt;", "<").replace("&gt;", ">").replace("&#39;", "'"));
    texts.flat_map(|text| unmarked(&text).into_iter().map(str::to_owned).collect::<Vec<_>>()).collect()
}

#[test]
fn what_was_forgotten_is_found() {
    let page = "<p aria-label=\"⟦Add to ⟦No stage⟧⟧, Amount 12\">⟦<b>3</b> records⟧ <i>Lead</i></p>";
    assert!(forgotten(page).is_empty());
    let page = "<p aria-label=\"⟦Delete⟧ it\"><input placeholder=\"Find\"/>⟦<b>3</b>⟧ records <i>Lead</i></p>";
    assert_eq!(forgotten(page), ["it", "Find", "records"]);
}

/// The deals in a language that can change.
struct Spoken {
    sheet: Sheet,
    /// Whether the app has its own texts.
    is_own: LocalSignal<bool>,
}

fn spoken(kind: &str, spec: ViewSpec, say: fn(&Phrase<'_>) -> String) -> Spoken {
    let made = Rc::new(Cell::new(None));
    let slot = Rc::clone(&made);
    let spec = ViewSpec { layout: Layout { kind: kind.to_owned(), ..spec.layout }, ..spec };
    let view = move |table| {
        let is_own = LocalSignal::new(false);
        slot.set(Some(is_own));
        CollectionView::builder()
            .table(table)
            .test_id("deals")
            .on_open(|_: EntityId| {})
            .on_follow(|_: Reference| {})
            .phrases(move |phrase: &Phrase<'_>| is_own.get().then(|| say(phrase)))
            .build()
            .into_any_view()
    };
    // What a board has depends on the room there is. Its cards are in an order that people can change.
    let sheet = if kind == "board" {
        Sheet::on(Some(screen(1_200.0, 900.0)), ordered(), spec, view)
    } else {
        Sheet::new(spec, view)
    };
    Spoken { sheet, is_own: made.get().expect("the view is there") }
}

impl Spoken {
    fn switch(&mut self, is_own: bool) {
        let signal = self.is_own;
        self.sheet.act(|_| signal.set(is_own));
    }

    fn text(&self, id: &str) -> String {
        subtree_text(self.sheet.surface.store(), self.sheet.node(id), TextScope::Accessible)
    }

    fn label(&self, id: &str) -> String {
        let label = self.sheet.surface.store().try_row::<nativeview_tables::tables::Accessibility>(self.sheet.node(id));
        label.map(|row| row.label().to_owned()).unwrap_or_default()
    }

    /// Edits the field of a record, with a text that people typed.
    fn edit(&mut self, field: usize, typed: Option<&str>) {
        self.sheet.act(|table| {
            table.select(CellAt { record: 0, field });
            assert!(table.edit(typed));
        });
    }
}

const FIELDS: [&str; 6] = ["title", "stage", "owner", "amount", "closes", "done"];

fn every_total() -> Vec<Total> {
    let total = |field: &str, aggregate| Total { field: Some(field.to_owned()), aggregate };
    let mut all: Vec<_> = [Aggregate::Sum, Aggregate::Average, Aggregate::Min, Aggregate::Max].map(|of| total("amount", of)).into();
    all.extend([Aggregate::Filled, Aggregate::Empty, Aggregate::Distinct].map(|of| total("stage", of)));
    all.push(total("closes", Aggregate::Max));
    all
}

fn grouped(field: &str, by: GroupBy) -> ViewSpec {
    ViewSpec { groups: vec![Group { by, ..Group::new(field) }], totals: every_total(), ..seeing(&FIELDS) }
}

/// Every state in which a collection says something that it does not say elsewhere.
fn scenes(kind: &'static str) -> Vec<(&'static str, Box<Spoken>)> {
    let show = |spec: ViewSpec| Box::new(spoken(kind, spec, mark));
    let mut all = Vec::new();

    let mut groups = show(grouped("stage", GroupBy::Value));
    groups.sheet.act(|table| table.collection().delete(["d", "e"].map(Into::into)).expect("they are there"));
    groups.sheet.act(|table| table.set(&"b".into(), "stage", &EntityValue::Null));
    groups.sheet.act(|table| table.set(&"b".into(), "title", &EntityValue::Null));
    all.push(("groups with totals", groups));
    all.push(("ranges of numbers", show(grouped("amount", GroupBy::Range { start: 0.0, size: 25.0 }))));
    all.push(("quarters", show(grouped("closes", GroupBy::Quarter))));
    all.push(("dates around today", show(grouped("closes", GroupBy::Ahead))));
    let mut boxes = show(grouped("done", GroupBy::Value));
    boxes.sheet.act(|table| table.set(&"b".into(), "done", &EntityValue::Bool(true)));
    all.push(("groups of checkboxes", boxes));

    let mut nested = show(ViewSpec { nest: Some("parent".to_owned()), ..seeing(&["title", "done"]) });
    nested.sheet.act(|table| table.set(&"c".into(), "parent", &EntityValue::Ref("a".into())));
    all.push(("records below others", nested));

    let mut selected = show(seeing(&FIELDS));
    selected.sheet.act(|table| table.select(CellAt { record: 0, field: 3 }));
    all.push(("a cursor", selected));
    let mut range = show(seeing(&FIELDS));
    range.sheet.act(|table| {
        table.select(CellAt { record: 0, field: 3 });
        table.extend(CellAt { record: 2, field: 3 });
    });
    all.push(("some cells", range));

    let mut refused = show(seeing(&FIELDS));
    refused.sheet.act(|table| {
        table.select(CellAt { record: 0, field: 3 });
        table.paste(vec![vec!["ten".to_owned()]]);
    });
    all.push(("a problem", refused));

    let mut empty = show(seeing(&FIELDS));
    empty.sheet.act(|table| table.collection().delete(["a", "b", "c", "d", "e"].map(Into::into)).expect("they are there"));
    all.push(("no records", empty));
    all.push(("no match", show(ViewSpec { filter: Some(field("title").equals("nobody")), ..seeing(&FIELDS) })));
    let sort = vec![Sort { field: "gone".into(), order: Order::Descending }];
    all.push(("a view that cannot be shown", show(ViewSpec { sort, ..seeing(&FIELDS) })));
    all
}

/// What only a table has.
fn scenes_of_a_table() -> Vec<(&'static str, Box<Spoken>)> {
    let show = |spec: ViewSpec| Box::new(spoken("table", spec, mark));
    let mut all = Vec::new();
    for field in ["title", "stage", "amount", "closes"] {
        let sort = vec![Sort { field: field.into(), order: Order::Ascending }];
        let mut menu = show(ViewSpec { sort, ..seeing(&[field]) });
        menu.sheet.pointer("deals-head-0", InteractionEvent::PointerEnter, 10.0, 10.0, EventFlags::EMPTY);
        menu.sheet.key("deals-grid", "Alt+ArrowDown");
        assert!(menu.sheet.has("deals-menu-item-hide"));
        all.push(("the menu of a column", menu));
    }
    for (field, typed) in [(3, "ten"), (4, "someday")] {
        let mut editor = show(seeing(&FIELDS));
        editor.edit(field, Some(typed));
        editor.sheet.act(|table| assert!(!table.commit(false, false)));
        all.push(("a refused editor", editor));
    }
    let mut calendar = show(seeing(&FIELDS));
    calendar.edit(4, None);
    all.push(("a calendar", calendar));
    let mut options = show(seeing(&FIELDS));
    options.edit(1, None);
    all.push(("options to pick from", options));
    let mut nothing = show(seeing(&FIELDS));
    nothing.edit(2, Some("zz"));
    all.push(("an empty search", nothing));
    all
}

/// What only a board has.
fn scenes_of_a_board() -> Vec<(&'static str, Box<Spoken>)> {
    let show = || Box::new(spoken("board", grouped("stage", GroupBy::Value), mark));
    let mut all = Vec::new();
    for (scene, keys) in [("the menu of a stage", "ArrowDown ArrowUp Alt+ArrowDown"), ("the menu of a card", "ArrowDown Alt+ArrowDown")] {
        let mut menu = show();
        for key in keys.split(' ') {
            menu.sheet.key("deals-lanes", key);
        }
        assert!(menu.sheet.has("deals-menu"), "{scene}");
        all.push((scene, menu));
    }
    for (scene, width) in [("a hidden stage", 1_200.0), ("a hidden stage on a phone", 390.0)] {
        let mut hidden = show();
        hidden.sheet.act(|table| table.set_open(&[text("lead")], false));
        hidden.sheet.resize_screen(width, 900.0);
        assert_eq!(hidden.sheet.has("deals-names"), width < 600.0, "{scene}");
        all.push((scene, hidden));
    }
    all
}

/// What only the page of a record has.
fn scenes_of_a_record() -> Vec<(&'static str, Box<Spoken>)> {
    let show = || Box::new(spoken("record", seeing(&FIELDS), mark));
    let mut blank = show();
    for field in ["title", "stage", "amount"] {
        blank.sheet.act(|table| table.set(&"a".into(), field, &EntityValue::Null));
    }
    let mut gone = show();
    gone.sheet.act(|table| table.collection().delete(["a", "b", "c", "d", "e"].map(Into::into)).expect("they are there"));
    vec![("a page", show()), ("a page without values", blank), ("a page without its record", gone)]
}

/// The collection first speaks English, so this also finds a text that does not follow when the language changes.
#[test]
fn an_app_can_translate_everything() {
    let mut left = Vec::new();
    let kinds = [
        ("table", scenes("table")),
        ("list", scenes("list")),
        ("board", scenes("board")),
        ("table", scenes_of_a_table()),
        ("board", scenes_of_a_board()),
        ("record", scenes_of_a_record()),
    ];
    for (kind, (scene, mut spoken)) in kinds.into_iter().flat_map(|(kind, all)| all.into_iter().map(move |scene| (kind, scene))) {
        spoken.switch(true);
        let page = spoken.sheet.html();
        assert!(page.contains('⟦'), "{scene} in a {kind}");
        let words = forgotten(&page);
        if !words.is_empty() {
            left.push(format!("{scene} in a {kind}: {words:?}"));
        }
        spoken.switch(false);
        if spoken.sheet.html().contains('⟦') {
            left.push(format!("{scene} in a {kind} does not go back to English"));
        }
    }
    assert!(left.is_empty(), "{left:#?}");
    assert_eq!(heard(mark), ["⟦A picked up⟧", "⟦Over Won⟧", "⟦A moved to Won⟧", "⟦B picked up⟧", "⟦B put back⟧"]);
    let asked = ASKED.take();
    let never: Vec<_> = english().iter().map(|(phrase, _)| name_of(phrase)).filter(|name| !asked.contains(name)).collect();
    assert_eq!(never, [""; 0], "nothing in the scenes says this");
}

/// What screen readers hear when people drag a card to another stage, and when they take one and press Escape.
fn heard(say: fn(&Phrase<'_>) -> String) -> Vec<String> {
    let mut spoken = spoken("board", grouped("stage", GroupBy::Value), say);
    spoken.switch(true);
    let (mut all, board) = (Vec::new(), &mut spoken.sheet);
    let mut listen = |board: &Sheet| {
        let (_, rest) = board.html().split_once("dnd-live-region").map(|(a, b)| (a.len(), b.to_owned())).expect("a place for it");
        let said = rest.split('>').skip(1).filter_map(|part| part.split('<').next()).find(|text| !text.is_empty());
        let said = said.unwrap_or_default().to_owned();
        if all.last() != Some(&said) {
            all.push(said);
        }
    };
    take(board, "deals-card-1", NV_POINTER_TYPE_MOUSE);
    listen(board);
    let won = board.middle("deals-lane-4");
    carry(board, "deals-card-1", NV_POINTER_TYPE_MOUSE, won);
    listen(board);
    drop_at(board, "deals-card-1", NV_POINTER_TYPE_MOUSE, won);
    listen(board);
    take(board, "deals-card-1", NV_POINTER_TYPE_MOUSE);
    listen(board);
    board.key("deals-lanes", "Escape");
    listen(board);
    all
}

fn german(phrase: &Phrase<'_>) -> String {
    match phrase {
        Phrase::Records { count: 1, .. } => "Ein Datensatz".to_owned(),
        Phrase::Records { number, .. } => format!("Insgesamt {number} Datensätze"),
        Phrase::No(field) => format!("Ohne {field}"),
        other => other.to_string(),
    }
}

#[test]
fn a_language_decides_where_a_number_stands() {
    let mut spoken = spoken("table", seeing(&["title"]), german);
    assert_eq!(spoken.text("deals-count"), "5 records");
    spoken.switch(true);
    assert_eq!(spoken.text("deals-count"), "Insgesamt 5 Datensätze");
    let bold = |spoken: &Spoken| {
        let store = spoken.sheet.surface.store();
        let runs = store.children(spoken.sheet.node("deals-count")).iter().copied();
        let bold = runs.filter(|run| store.try_row::<Typography>(*run).is_some_and(|style| style.font_weight() == 600));
        bold.map(|run| subtree_text(store, run, TextScope::Accessible)).collect::<String>()
    };
    assert_eq!(bold(&spoken), "5", "the number stands out");

    spoken.sheet.act(|table| table.collection().delete(["a", "b", "c", "d"].map(Into::into)).expect("they are there"));
    assert_eq!((spoken.text("deals-count"), bold(&spoken)), ("Ein Datensatz".to_owned(), String::new()));
    spoken.switch(false);
    assert_eq!((spoken.text("deals-count"), bold(&spoken)), ("1 record".to_owned(), "1".to_owned()));
}

#[test]
fn numbers_in_phrases_are_written_as_everywhere() {
    let mut spoken = spoken("table", seeing(&["title"]), german);
    let rows = (0..1_200).map(|at| EntityRow::new(format!("r{at}"), FieldMap::new(), 1));
    spoken.sheet.store.apply_table_snapshot("deals", rows, SnapshotStamp::new(2, 2), true);
    spoken.sheet.frame();
    assert_eq!(spoken.text("deals-count"), "1,200 records");
    let environment = spoken.sheet.environment;
    let locale = LocaleId::parse("de-DE").expect("a language");
    spoken.sheet.act(|_| environment.set(Environment { locale, ..Environment::default() }));
    spoken.switch(true);
    assert_eq!(spoken.text("deals-count"), "Insgesamt 1.200 Datensätze");
}

#[test]
fn names_of_fields_stay_as_the_app_writes_them() {
    for kind in ["table", "list", "board"] {
        let mut spoken = spoken(kind, by_stage(), german);
        spoken.sheet.act(|table| table.collection().delete(["d", "e"].map(Into::into)).expect("they are there"));
        spoken.sheet.act(|table| table.set(&"a".into(), "stage", &EntityValue::Null));
        let page = spoken.sheet.html();
        assert!(page.contains("No stage") && !page.contains("Ohne"), "{kind}");
        spoken.switch(true);
        let page = spoken.sheet.html();
        assert!(page.contains("Ohne Stage") && !page.contains("No stage"), "{kind}");
    }
}

#[test]
fn a_collection_with_a_name_is_called_that() {
    let named = |table| {
        let name = LocalSignal::new("Deals");
        let view = CollectionView::builder().table(table).test_id("deals").accessibility_label(name);
        view.phrases(|phrase: &Phrase<'_>| Some(mark(phrase))).build().into_any_view()
    };
    for kind in ["table", "list"] {
        let spec = || ViewSpec { layout: Layout { kind: kind.to_owned(), ..Layout::default() }, ..seeing(&["title"]) };
        let sheet = Sheet::new(spec(), named);
        assert!(sheet.html().contains("aria-label=\"Deals\"") && !sheet.html().contains("⟦Records⟧"), "{kind}");
        let mut spoken = spoken(kind, spec(), mark);
        assert_eq!(spoken.label("deals-grid"), "Records");
        spoken.switch(true);
        assert_eq!(spoken.label("deals-grid"), "⟦Records⟧");
    }
}

/// Every phrase in English, those with a number for one and for two.
fn english() -> Vec<(Phrase<'static>, &'static str)> {
    use FieldType::{Checkbox, Date, DateTime, Integer, Number, Text};
    use Order::{Ascending, Descending};
    let total = |aggregate| Phrase::Total { aggregate, value: "12" };
    let sort = |kind, order| Phrase::Sort { kind, order };
    let mut all = vec![
        (Phrase::Collection, "Records"),
        (Phrase::Records { count: 0, number: "0" }, "0 records"),
        (Phrase::Records { count: 1, number: "1" }, "1 record"),
        (Phrase::Records { count: 2, number: "2" }, "2 records"),
        (Phrase::Cells { count: 1, number: "1" }, "1 cell"),
        (Phrase::Cells { count: 2, number: "2" }, "2 cells"),
        (Phrase::Selected { count: 1, number: "1" }, "1 selected"),
        (Phrase::Selected { count: 2, number: "2" }, "2 selected"),
        (Phrase::Totals, "Total"),
        (total(Aggregate::Count), "Count 12"),
        (total(Aggregate::Filled), "Filled 12"),
        (total(Aggregate::Empty), "Empty 12"),
        (total(Aggregate::Distinct), "Different 12"),
        (total(Aggregate::Sum), "Sum 12"),
        (total(Aggregate::Average), "Average 12"),
        (total(Aggregate::Min), "Min 12"),
        (total(Aggregate::Max), "Max 12"),
        (Phrase::Empty, "No records yet"),
        (Phrase::NoMatch, "No records match the filter"),
        (Phrase::Gone, "This record is not here"),
        (Phrase::Problem(&Problem::Refused(1)), "One cell could not take the value"),
        (Phrase::Problem(&Problem::Refused(2)), "2 cells could not take the value"),
        (Phrase::Problem(&Problem::NotShown), "The new record is not in this view"),
        (Phrase::Untitled, "Untitled"),
        (Phrase::Blank, "Empty"),
        (Phrase::Follow("Harbour Logistics"), "Open Harbour Logistics"),
        (Phrase::No("Stage"), "No stage"),
        (Phrase::Checked, "Checked"),
        (Phrase::NotChecked, "Not checked"),
        (Phrase::Range { from: "10", to: "20" }, "10 to 20"),
        (Phrase::Quarter { quarter: 4, year: "2026" }, "Q4 2026"),
        (Phrase::Near(Near::Earlier), "Earlier"),
        (Phrase::Near(Near::Last(30)), "Last 30 days"),
        (Phrase::Near(Near::Yesterday), "Yesterday"),
        (Phrase::Near(Near::Today), "Today"),
        (Phrase::Near(Near::Tomorrow), "Tomorrow"),
        (Phrase::Near(Near::Next(7)), "Next 7 days"),
        (Phrase::Near(Near::Later), "Later"),
        (Phrase::New, "New"),
        (Phrase::NewRecord, "New record"),
        (Phrase::AddTo("Won"), "Add a record to Won"),
        (Phrase::Delete, "Delete"),
        (Phrase::DeleteRecord("Harbour bridge"), "Delete Harbour bridge"),
        (Phrase::Open, "Open"),
        (Phrase::Below, "Show or hide what is below"),
        (Phrase::Find("Owner"), "Find owner"),
        (Phrase::NothingFound, "Nothing found"),
        (Phrase::Refused(&Number), "This is not a number"),
        (Phrase::Refused(&Integer), "This is not a whole number"),
        (Phrase::Refused(&Date), "This is not a date"),
        (Phrase::Refused(&DateTime), "This is not a date and a time"),
        (Phrase::Refused(&Text), "This does not fit here"),
        (Phrase::PreviousMonth, "Previous month"),
        (Phrase::NextMonth, "Next month"),
        (Phrase::Hidden, "Hidden"),
        (Phrase::MoveUp, "Move up"),
        (Phrase::MoveDown, "Move down"),
        (Phrase::MoveTo, "Move to"),
        (Phrase::PickedUp("Harbour bridge"), "Harbour bridge picked up"),
        (Phrase::Over("Won"), "Over Won"),
        (Phrase::MovedTo { record: "Harbour bridge", group: "Won" }, "Harbour bridge moved to Won"),
        (Phrase::PutBack("Harbour bridge"), "Harbour bridge put back"),
        (Phrase::OptionsOf("Amount"), "Options of Amount"),
        (sort(&Text, Ascending), "Sort A to Z"),
        (sort(&Text, Descending), "Sort Z to A"),
        (sort(&Number, Ascending), "Sort smallest first"),
        (sort(&Integer, Descending), "Sort largest first"),
        (sort(&Date, Ascending), "Sort earliest first"),
        (sort(&DateTime, Descending), "Sort latest first"),
        (sort(&Checkbox, Ascending), "Sort ascending"),
        (sort(&Checkbox, Descending), "Sort descending"),
        (Phrase::DoNotSort, "Do not sort"),
        (Phrase::MoveLeft, "Move left"),
        (Phrase::MoveRight, "Move right"),
        (Phrase::Wider, "Wider"),
        (Phrase::Narrower, "Narrower"),
        (Phrase::UsualWidth, "Usual width"),
        (Phrase::Hide, "Hide"),
        (Phrase::ShowAfter, "Show after this column"),
        (Phrase::EditKey, "edit"),
        (Phrase::SelectKey, "select"),
        (Phrase::CopyKey, "copy"),
        (Phrase::UndoKey, "undo"),
    ];
    static GONE: std::sync::LazyLock<ViewError> = std::sync::LazyLock::new(|| ViewError::UnknownField("gone".to_owned()));
    all.push((Phrase::BadView(&GONE), "This view cannot be shown: there is no field `gone`"));
    all
}

#[test]
fn the_english_texts() {
    for (phrase, text) in english() {
        assert_eq!(phrase.to_string(), text);
    }
}

#[test]
fn one_record_is_not_called_records() {
    let mut spoken = spoken("table", seeing(&["title", "amount"]), german);
    let cells = |spoken: &mut Spoken, to: usize| {
        spoken.sheet.act(|table| {
            table.select(CellAt { record: 0, field: 0 });
            table.extend(CellAt { record: to, field: 0 });
        });
        spoken.text("deals-footer")
    };
    assert_eq!(cells(&mut spoken, 1), "2 cells");
    spoken.sheet.act(|table| table.select(CellAt::default()));
    spoken.sheet.act(|table| table.collection().delete(["c", "d", "e"].map(Into::into)).expect("they are there"));
    assert_eq!(spoken.text("deals-count"), "2 records");
    spoken.sheet.act(|table| table.collection().delete(["b".into()]).expect("it is there"));
    assert_eq!(spoken.text("deals-count"), "1 record");
}
