//! What cells show.

mod choices;
mod dates;
mod drawn;
mod texts;

use nativeview_i18n::{LocaleId, TimeZoneId};
use nativeview_reactive::untrack;
use nativeview_style::StyleEnv;
use nativeview_tables::tables::{Accessibility, AriaRole};
use nativeview_test_support::text::{TextScope, subtree_text};
use nativeview_text_input::{TextInput, TextInputEventBufExt};
use nativeview_view::{AriaProps, Node, ScopedTheme, Text};

use super::*;

const DAY_MS: i64 = 86_400_000;
/// 2026-12-31.
const LAST_DAY: i64 = 20_818;

impl Sheet {
    /// What people hear in a node.
    pub(super) fn says(&self, id: &str) -> String {
        subtree_text(self.surface.store(), self.node(id), TextScope::Accessible)
    }

    /// What the cells of a line say.
    fn line(&self, line: usize, cells: usize) -> Vec<String> {
        (0..cells).map(|cell| self.says(&format!("deals-cell-{line}-{cell}"))).collect()
    }

    /// The first tag in the HTML that has this in it.
    fn tag(&self, part: &str) -> String {
        let html = self.html();
        let at = html.find(part).expect(part);
        let (before, after) = html.split_at(at);
        let (start, end) = (before.rfind('<').expect("a tag begins"), after.find('>').expect("a tag ends"));
        html[start..=at + end].to_owned()
    }

    /// The tag of a node.
    pub(super) fn tag_of(&self, id: &str) -> String {
        self.tag(&format!("data-testid=\"{id}\""))
    }

    /// The first node below another one with this role.
    pub(super) fn with_role(&self, id: &str, role: AriaRole) -> NodeId {
        let store = self.surface.store();
        let mut left = vec![self.node(id)];
        loop {
            let node = left.pop().expect("a node with this role");
            if store.try_row::<Accessibility>(node).is_some_and(|row| row.role() == Some(role)) {
                return node;
            }
            left.extend(store.children(node).iter().rev());
        }
    }

    pub(super) fn set(&mut self, record: &str, field: &str, value: EntityValue) {
        self.act(|table| table.set(&record.into(), field, &value));
    }

    pub(super) fn value(&self, record: &str, field: &str) -> EntityValue {
        let table = self.table;
        self.surface.runtime().run(|| untrack(|| table.value(&record.into(), field)))
    }

    /// Goes to a cell and opens its editor, with a text if people typed one.
    fn open(&mut self, record: usize, field: usize, typed: Option<&str>) {
        self.act(|table| {
            table.select(CellAt { record, field });
            assert!(table.edit(typed));
        });
    }

    /// Taps the cell that is selected already, which opens its editor. A double click with a mouse does the same.
    fn tap(&mut self, record: usize, field: usize) {
        self.act(|table| table.press(CellAt { record, field }, 2, false));
        assert!(self.is_editing());
    }

    /// Whether a node asks for the focus as it appears.
    pub(super) fn takes_focus(&self, id: &str) -> bool {
        self.surface.store().try_row::<Interaction>(self.node(id)).is_some_and(|row| row.autofocus())
    }

    pub(super) fn cursor(&mut self) -> (usize, usize) {
        let cursor = self.act(|table| table.selection(|selection| selection.cursor())).expect("a cursor");
        (cursor.record, cursor.field)
    }

    pub(super) fn is_editing(&mut self) -> bool {
        self.act(|table| table.editing()).is_some()
    }

    /// Changes the text in a field, as people do with the keyboard.
    pub(super) fn type_in(&mut self, id: &str, text: &str) {
        let node = self.node(id);
        self.send(|batch, at| batch.push_text_change(SurfaceId::ROOT, node, at, text));
    }

    pub(super) fn blur(&mut self, id: &str) {
        let node = self.node(id);
        self.send(|batch, at| batch.push_blur(SurfaceId::ROOT, node, at));
    }

    pub(super) fn focus(&mut self, id: &str) {
        let node = self.node(id);
        self.send(|batch, at| batch.push_focus(SurfaceId::ROOT, node, at));
    }

    /// Presses a node that has the pointer on it.
    fn press(&mut self, node: NodeId) {
        self.send(|batch, at| batch.push_press(SurfaceId::ROOT, node, at, 1.0, 1.0));
    }

    /// The text in a field, and which part of it is selected.
    pub(super) fn input(&self, id: &str) -> (String, u32, u32) {
        let row = self.surface.store().try_row::<TextInput>(self.node(id)).expect("a field");
        (row.value().to_owned(), row.selection_start(), row.selection_end())
    }
}

pub(super) fn many(ids: &[&str]) -> EntityValue {
    EntityValue::List(ids.iter().map(|id| text(id)).collect())
}

/// A table with these columns. What an app draws itself belongs to the view, so they are made in there.
fn table_with(columns: fn() -> Vec<Column>, spec: ViewSpec) -> Sheet {
    Sheet::new(ViewSpec { layout: Layout { kind: "table".to_owned(), ..Layout::default() }, ..spec }, move |table| {
        CollectionView::builder().table(table).columns(columns()).test_id("deals").build().into_any_view()
    })
}

/// A table with these fields, and one record `a` for each list of values.
fn table_of(fields: Vec<Field>, values: &[(&str, EntityValue)]) -> Sheet {
    let ids: Vec<String> = fields.iter().map(|field| field.id.clone()).collect();
    let mut spec = seeing(&ids.iter().map(String::as_str).collect::<Vec<_>>());
    spec.layout.kind = "table".to_owned();
    let mut sheet = Sheet::of(Schema::new("deals", fields).expect("a schema"), spec, |table| {
        CollectionView::builder().table(table).test_id("deals").build().into_any_view()
    });
    for (field, value) in values {
        sheet.set("a", field, value.clone());
    }
    sheet
}

/// The table on a screen that people touch.
fn touched(schema: Schema, mut spec: ViewSpec) -> Sheet {
    spec.layout.kind = "table".to_owned();
    Sheet::of(schema, spec, |table| {
        let view = CollectionView::builder().table(table).test_id("deals").build();
        let env = StyleEnv { coarse_pointer: true, ..StyleEnv::default() };
        ScopedTheme::builder().env(env).children(view.into_any_view()).into_any_view()
    })
}

#[test]
fn values_are_written_as_people_read_them() {
    let sheet = Sheet::show("table", seeing(&["title", "stage", "owner", "amount", "closes", "tags"]));
    assert_eq!(sheet.line(0, 6), ["A", "Lead", "Ann Bell", "10", "Dec 31, 2026", "hot"]);
    assert_eq!(sheet.line(2, 6), ["C", "Won", "Ann Bell", "30", "Dec 31, 2026", "hot"]);
}

#[test]
fn numbers_and_dates_follow_the_language_and_the_time_zone() {
    let fields = vec![
        Field::new("amount", FieldType::Number),
        Field::new("count", FieldType::Integer),
        Field::new("day", FieldType::Date),
        Field::new("seen", FieldType::DateTime),
    ];
    let half_past_eleven = LAST_DAY * DAY_MS + 23 * 3_600_000 + 1_800_000;
    let mut sheet = table_of(fields, &[
        ("amount", EntityValue::Float(-1_234_567.5)),
        ("count", EntityValue::Int(9_007_199_254_740_993)),
        ("day", EntityValue::Int(LAST_DAY)),
        ("seen", EntityValue::Int(half_past_eleven)),
    ]);
    let spaces = |texts: Vec<String>| texts.into_iter().map(|text| text.replace(['\u{202f}', '\u{a0}'], " ")).collect::<Vec<_>>();
    assert_eq!(spaces(sheet.line(0, 4)), [
        "-1,234,567.5", "9,007,199,254,740,993", "Dec 31, 2026", "Dec 31, 2026, 11:30 PM",
    ]);

    // In Berlin that is the next day already.
    let environment = sheet.environment;
    sheet.act(|_| environment.set(Environment {
        locale: LocaleId::parse("de-DE").unwrap(), time_zone: TimeZoneId::parse("Europe/Berlin").unwrap(), ..Environment::default()
    }));
    assert_eq!(spaces(sheet.line(0, 4)), [
        "-1.234.567,5", "9.007.199.254.740.993", "31.12.2026", "01.01.2027, 00:30",
    ]);

    // Nobody needs to read which year it is now.
    sheet.act(|_| environment.set(Environment { now_ms: LAST_DAY * DAY_MS, ..Environment::default() }));
    assert_eq!(spaces(sheet.line(0, 4))[2..], ["Dec 31", "Dec 31, 11:30 PM"]);
}

#[test]
fn the_noise_of_calculating_is_not_shown() {
    let mut sheet = table_of(vec![Field::new("amount", FieldType::Number)], &[("amount", EntityValue::Float(0.1 + 0.2))]);
    assert_eq!(sheet.says("deals-cell-0-0"), "0.3");
    sheet.set("a", "amount", EntityValue::Float(0.000_001));
    assert_eq!(sheet.says("deals-cell-0-0"), "0.000001");
}

#[test]
fn a_cell_without_a_value_is_empty_and_only_the_name_says_so() {
    let mut sheet = Sheet::show("table", seeing(&["title", "stage", "owner", "amount", "closes", "tags"]));
    for field in ["title", "stage", "owner", "amount", "closes", "tags"] {
        sheet.set("a", field, EntityValue::Null);
    }
    assert_eq!(sheet.line(0, 6), ["Untitled", "", "", "", "", ""]);
    sheet.set("a", "title", text(""));
    sheet.set("a", "tags", many(&[]));
    assert_eq!(sheet.line(0, 6), ["Untitled", "", "", "", "", ""]);
    sheet.set("a", "title", text("Pine"));
    assert_eq!(sheet.says("deals-cell-0-0"), "Pine");

    // It is the first field that names a record, whichever that is.
    sheet.act(|table| table.spec().with_mut(|spec| spec.fields = vec!["amount".to_owned(), "title".to_owned()]));
    sheet.set("a", "title", EntityValue::Null);
    assert_eq!(sheet.line(0, 2), ["", ""]);
}

#[test]
fn values_that_do_not_fit_the_field_are_not_shown() {
    let mut sheet = table_of(vec![
        Field::new("title", FieldType::Text), Field::new("amount", FieldType::Number), Field::new("day", FieldType::Date),
        Field::new("seen", FieldType::DateTime),
    ], &[]);
    let rows = [EntityRow::new("a", FieldMap::from([
        ("title".to_owned(), EntityValue::Int(3)), ("amount".to_owned(), EntityValue::Float(f64::NAN)),
        ("day".to_owned(), EntityValue::Int(i64::MAX)), ("seen".to_owned(), EntityValue::Int(i64::MIN)),
    ]), 2)];
    sheet.store.apply_table_snapshot("deals", rows, SnapshotStamp::new(2, 2), true);
    sheet.frame();
    assert_eq!(sheet.line(0, 4), ["Untitled", "", "", ""]);
}

#[test]
fn options_and_records_without_a_name_say_their_id() {
    let mut sheet = Sheet::show("table", seeing(&["title", "stage", "owner", "tags"]));
    sheet.set("a", "stage", text("lost"));
    sheet.set("a", "owner", EntityValue::Ref("eve".into()));
    sheet.set("a", "tags", many(&["hot", "old", "hot"]));
    assert_eq!(sheet.line(0, 4), ["A", "lost", "eve", "hotold"]);
}

#[test]
fn a_new_name_of_a_record_is_shown() {
    struct Renamed;
    impl Names for Renamed {
        fn name(&self, _: &str, _: &EntityId) -> Option<String> { Some("Ann Hill".to_owned()) }
        fn find(&self, _: &str, _: &str) -> Option<EntityId> { None }
        fn search(&self, _: &str, _: &str, _: usize) -> Vec<(EntityId, String)> { Vec::new() }
    }
    let mut sheet = Sheet::show("table", seeing(&["owner"]));
    assert_eq!(sheet.says("deals-cell-0-0"), "Ann Bell");
    let rules = sheet.rules;
    sheet.act(|_| rules.set(Rules { names: Rc::new(Renamed), ..Rules::default() }));
    assert_eq!(sheet.says("deals-cell-0-0"), "Ann Hill");
}

#[test]
fn the_format_of_a_column_is_what_people_read() {
    fn euros(value: &EntityValue) -> String {
        match value {
            EntityValue::Float(amount) => format!("{amount:.2} €"),
            _ => "nothing".to_owned(),
        }
    }
    let columns = || vec![
        Column::new("amount").format(euros),
        Column::new("stage").format(|value| format!("<{}>", value.as_str().unwrap_or("-"))),
        Column::new("tags").format(|value| format!("{value:?}").matches("Text").count().to_string()),
        Column::new("done").format(|value| if value.as_bool() == Some(true) { "yes" } else { "no" }.to_owned()),
        Column::new("title").format(|_| String::new()),
    ];
    let mut sheet = table_with(columns, seeing(&["amount", "stage", "tags", "done", "title"]));
    assert_eq!(sheet.line(0, 5), ["10.00 €", "<lead>", "1", "no", ""]);
    sheet.set("a", "amount", EntityValue::Null);
    sheet.set("a", "done", EntityValue::Bool(true));
    assert_eq!(sheet.line(0, 5), ["nothing", "<lead>", "1", "yes", ""]);
}

#[test]
fn an_app_can_draw_a_cell_itself() {
    let columns = || vec![Column::new("stage").format(|_| "format".to_owned()).render(|cell: CellContext| {
        Text(move || format!("{} is {:?}", cell.record.as_str(), cell.value().as_str())).into_any_view()
    })];
    let mut sheet = table_with(columns, seeing(&["title", "stage"]));
    assert_eq!(sheet.says("deals-cell-1-1"), "b is Some(\"lead\")");
    sheet.set("b", "stage", text("won"));
    assert_eq!(sheet.says("deals-cell-1-1"), "b is Some(\"won\")");
}

#[test]
fn a_box_is_checked_with_a_press() {
    let mut sheet = Sheet::show("table", seeing(&["title", "done"]));
    let mark = sheet.with_role("deals-cell-1-1", AriaRole::Checkbox);
    let tag = |sheet: &Sheet| sheet.tag("role=\"checkbox\"");
    assert!(tag(&sheet).contains("aria-checked=\"false\"") && tag(&sheet).contains("aria-label=\"Done\""), "{}", tag(&sheet));

    sheet.press(mark);
    assert_eq!((sheet.value("b", "done"), sheet.value("a", "done")), (EntityValue::Bool(true), EntityValue::Null));
    assert!(sheet.html().contains("aria-checked=\"true\""));
    assert!(!sheet.is_editing());
    sheet.press(mark);
    assert_eq!(sheet.value("b", "done"), EntityValue::Bool(false));
    sheet.act(|table| table.run(Command::Undo));
    assert_eq!(sheet.value("b", "done"), EntityValue::Bool(true));

    // With Shift, people select up to it.
    sheet.click("deals-cell-0-0", 1, EventFlags::EMPTY);
    sheet.send(|batch, at| {
        batch.push_pointer(PointerEventInput {
            pointer_id: 1, buttons: 1, pointer_type: 0, flags: EventFlags::MOD_SHIFT,
            ..PointerEventInput::at(SurfaceId::ROOT, mark, at, InteractionEvent::PointerDown, 1.0, 1.0)
        });
        batch.push_press(SurfaceId::ROOT, mark, at, 1.0, 1.0);
    });
    let selected = sheet.act(|table| table.selection(Selection::range)).expect("some cells");
    assert_eq!(((selected.0.record, selected.1.record), sheet.value("b", "done")), ((0, 1), EntityValue::Bool(true)));

    // Where people cannot change anything, it only shows what is there.
    let rules = sheet.rules;
    sheet.act(|_| rules.set(Rules::read_only()));
    assert!(tag(&sheet).contains("aria-readonly=\"true\""), "{}", tag(&sheet));
    sheet.press(mark);
    assert_eq!(sheet.value("b", "done"), EntityValue::Bool(true));
}

#[test]
fn a_heading_shows_what_its_records_have_in_common() {
    let heading = |spec: ViewSpec, change: &dyn Fn(&mut Sheet)| {
        let mut sheet = Sheet::show("table", spec);
        change(&mut sheet);
        // The cells and headings of the first column, from top to bottom.
        let lines = (0..12).map(|line| format!("deals-cell-{line}-0")).filter(|id| sheet.has(id));
        lines.map(|id| sheet.says(&id)).collect::<Vec<_>>().join(" ")
    };
    let by = |field: &str, by: GroupBy| ViewSpec {
        groups: vec![Group { by, ..Group::new(field) }], ..seeing(&["title", "amount"])
    };
    let has = |said: String, texts: &[&str]| {
        for text in texts {
            assert!(said.contains(text), "{text} is not in {said}");
        }
    };
    has(heading(by("stage", GroupBy::Value), &|_| ()), &["Lead", "Won"]);
    has(heading(by("stage", GroupBy::Value), &|sheet| sheet.set("a", "stage", EntityValue::Null)), &["No stage"]);
    has(heading(by("owner", GroupBy::Value), &|_| ()), &["Ann Bell"]);
    has(heading(by("tags", GroupBy::Value), &|sheet| sheet.set("a", "tags", many(&["big"]))), &["hot", "big"]);
    has(heading(by("done", GroupBy::Value), &|sheet| sheet.set("a", "done", EntityValue::Bool(true))), &["Checked", "Not checked"]);
    has(heading(by("closes", GroupBy::Day), &|_| ()), &["Dec 31, 2026"]);
    has(heading(by("closes", GroupBy::Week), &|_| ()), &["Dec 28", "Jan 3, 2027"]);
    has(heading(by("closes", GroupBy::Month), &|_| ()), &["December 2026"]);
    has(heading(by("closes", GroupBy::Quarter), &|_| ()), &["Q4 2026"]);
    has(heading(by("closes", GroupBy::Year), &|_| ()), &["2026"]);
    let on = |day: i64| move |sheet: &mut Sheet| {
        let environment = sheet.environment;
        sheet.act(|_| environment.set(Environment { now_ms: day * DAY_MS, ..Environment::default() }));
    };
    has(heading(by("closes", GroupBy::Ahead), &on(LAST_DAY - 1)), &["Tomorrow"]);
    has(heading(by("closes", GroupBy::Ahead), &on(LAST_DAY - 5)), &["Today", "Next 7 days"]);
    has(heading(by("closes", GroupBy::Ago), &on(LAST_DAY + 1)), &["Yesterday"]);
    has(heading(by("closes", GroupBy::Ago), &on(LAST_DAY + 9)), &["Last 30 days"]);
    has(heading(by("amount", GroupBy::Range { start: 0.0, size: 25.0 }), &|_| ()), &["0 to 25", "25 to 50", "50 to 75"]);
}

/// The same field can divide twice, and a day of a time is no time.
#[test]
fn every_group_is_named_by_its_own_division() {
    let fields = vec![Field::new("title", FieldType::Text), Field::new("seen", FieldType::DateTime)];
    let groups = [GroupBy::Month, GroupBy::Day].map(|by| Group::by("seen", by)).to_vec();
    let view = |kind: &str| {
        let mut spec = ViewSpec { groups: groups.clone(), ..seeing(&["title"]) };
        spec.layout.kind = kind.to_owned();
        let mut sheet = Sheet::of(Schema::new("deals", fields.clone()).unwrap(), spec, |table| {
            CollectionView::builder().table(table).test_id("deals").build().into_any_view()
        });
        sheet.set("a", "seen", EntityValue::Int(LAST_DAY * DAY_MS + 52_260_000));
        sheet
    };
    let sheet = view("table");
    let lines: Vec<String> = (0..2).map(|line| sheet.says(&format!("deals-cell-{line}-0"))).collect();
    assert_eq!(lines, ["December 20261", "Dec 31, 20261"]);
    let mut sheet = view("list");
    sheet.resize("deals-grid", 390.0, 600.0);
    assert!(sheet.says("deals-line-0").starts_with("December 2026"), "{}", sheet.says("deals-line-0"));
    assert!(sheet.says("deals-line-1").starts_with("Dec 31, 2026"), "{}", sheet.says("deals-line-1"));
    // Another division of the same field is another heading, also where the group begins at the same time.
    sheet.act(|table| table.spec().with_mut(|spec| {
        spec.groups.remove(1);
        spec.groups[0].by = GroupBy::Quarter;
    }));
    sheet.act(|table| table.spec().with_mut(|spec| spec.groups[0].by = GroupBy::Year));
    assert!(sheet.says("deals-line-0").starts_with("2026"), "{}", sheet.says("deals-line-0"));
}

/// Another program can have stored something else.
#[test]
fn what_is_no_option_and_no_record_is_nothing() {
    let mut sheet = Sheet::show("table", seeing(&["title", "stage", "owner", "tags"]));
    let rows = [EntityRow::new("a", FieldMap::from([
        ("title".to_owned(), text("A")),
        ("stage".to_owned(), EntityValue::Ref("lead".into())),
        ("owner".to_owned(), EntityValue::Ref("".into())),
        ("tags".to_owned(), EntityValue::List(vec![text("hot"), EntityValue::Int(3), text(""), text("big")])),
    ]), 2)];
    sheet.store.apply_table_snapshot("deals", rows, SnapshotStamp::new(2, 2), true);
    sheet.frame();
    assert_eq!(sheet.line(0, 4), ["A", "", "", "hotbig"]);
}
