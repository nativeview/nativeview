//! Copy, paste, clear and drag cells further.

use nativeview_collection::{
    Block, Cells, ChoiceOption, Collection, Edit, Environment, FieldType, Names, Records, Towards, rank_between,
};
use nativeview_i18n::{CalendarDate, LocaleId, TimeZoneId};
use nativeview_query::{EntityId, EntityValue, FieldMap, FieldOp, apply_field_patch};

use crate::random::{KINDS, Random};
use crate::{Table, collection, fields, reference, text};

const DAY: i64 = 86_400_000;

/// Ann and two people called Bob.
struct People;

impl Names for People {
    fn name(&self, table: &str, id: &EntityId) -> Option<String> {
        let names = [("ann", "Ann"), ("bob", "Bob"), ("rob", "Bob"), ("p1", "One, Person"), ("p2", "Two")];
        let named = names.iter().find(|(known, _)| *known == id.as_str())?;
        (table == "people").then(|| named.1.to_owned())
    }

    fn find(&self, table: &str, name: &str) -> Option<EntityId> {
        let ids = ["ann", "bob", "p1", "p2"].map(EntityId::from);
        ids.into_iter().find(|id| self.name(table, id).as_deref() == Some(name))
    }

    fn search(&self, _: &str, _: &str, _: usize) -> Vec<(EntityId, String)> {
        Vec::new()
    }
}

fn locale(tag: &str) -> Environment {
    Environment { locale: LocaleId::parse(tag).unwrap(), ..Environment::default() }
}

fn day(year: i32, month: u8, day: u8) -> i64 {
    CalendarDate::new(year, month, day).unwrap().days_since_unix_epoch()
}

fn list<const N: usize>(items: [EntityValue; N]) -> EntityValue {
    EntityValue::List(items.into())
}

fn write(table: &mut Table, collection: &mut Collection, edit: &Edit) {
    for (id, patch) in &edit.changes {
        apply_field_patch(table.entry(id.clone()).or_default(), patch);
    }
    collection.apply(edit.changes.iter().map(|(id, _)| (id, table.get(id))));
}

fn names<const N: usize>(names: [&str; N]) -> Vec<String> {
    names.map(str::to_owned).into()
}

fn ids<const N: usize>(ids: [&str; N]) -> Vec<EntityId> {
    ids.map(EntityId::from).into()
}

#[test]
fn what_is_written_is_read_back() {
    let options = |many| FieldType::Choice {
        options: vec![
            ChoiceOption::new("a").named("Alpha, Beta"),
            ChoiceOption::new("b").named("Alpha"),
            ChoiceOption::new("c").named("Beta"),
        ],
        many,
    };
    let int = EntityValue::Int;
    let float = EntityValue::Float;
    for tag in ["en-US", "de-DE", "fr-FR", "en-IN", "sv-SE"] {
        let mut environment = locale(tag);
        environment.time_zone = TimeZoneId::parse("Europe/Berlin").unwrap();
        for (kind, values) in [
            (FieldType::Text, vec![text("a"), text(" padded "), text("1.5"), text("a\tb\n\"c\"")]),
            (FieldType::Number, [0.0, 1.5, -1234.25, 1e-9, 0.1, 1e21, 123_456_789.125, f64::MAX, 5e-324].map(float).into()),
            (FieldType::Integer, [0, -1234, 1_000_000, 1 << 52].map(int).into()),
            (FieldType::Checkbox, vec![EntityValue::Bool(true), EntityValue::Bool(false)]),
            (FieldType::Date, [0, day(2024, 2, 29), day(1, 1, 1), day(-44, 3, 15), day(12_024, 12, 31)].map(int).into()),
            (FieldType::DateTime, [0, 1, 999, 61_000, day(2024, 7, 1) * DAY + 34_200_000, -1].map(int).into()),
            (options(false), vec![text("a"), text("b"), text("c")]),
            (options(true), vec![list([text("a")]), list([text("b"), text("a"), text("c")]), list([])]),
            (FieldType::reference("people"), vec![reference("ann"), reference("p1")]),
            (FieldType::references("people"), vec![list([reference("p1"), reference("ann"), reference("bob")])]),
        ] {
            for value in values {
                let written = kind.write(&value, &environment, &People);
                let read = kind.read(&written, &environment, &People);
                assert_eq!(read, Some(value.clone()), "{written:?} as {kind:?} in {tag}");
            }
            assert_eq!(kind.write(&EntityValue::Bytes(vec![1]), &environment, &People), if kind == FieldType::Checkbox { "FALSE" } else { "" });
            assert_eq!(kind.read("", &environment, &People), Some(kind.empty()));
        }
    }
}

#[test]
fn people_can_type_a_value_as_they_are_used_to() {
    let berlin = |environment: Environment| Environment {
        time_zone: TimeZoneId::parse("Europe/Berlin").unwrap(),
        ..environment
    };
    let int = |number| Some(EntityValue::Int(number));
    let float = |number| Some(EntityValue::Float(number));
    let time = |hour: i64, minute: i64| int(day(2024, 2, 29) * DAY + (hour * 60 + minute - 60) * 60_000);
    let stage = || FieldType::choice(["Lead", "Won"]);
    let checked = |is| Some(EntityValue::Bool(is));
    for (kind, tag, typed, expected) in [
        (FieldType::Number, "en-US", " 1,234.5 ", float(1234.5)),
        (FieldType::Number, "de-DE", "1.234,5", float(1234.5)),
        (FieldType::Number, "en-US", "$1,200.50", float(1200.5)),
        (FieldType::Number, "de-DE", "1.200,50 \u{20ac}", float(1200.5)),
        (FieldType::Number, "en-US", "twelve", None),
        (FieldType::Number, "en-US", "NaN", None),
        (FieldType::Integer, "en-US", "1,200", int(1200)),
        (FieldType::Integer, "en-US", "1.5", None),
        (FieldType::Integer, "en-US", "1e30", None),
        (FieldType::Checkbox, "en-US", "Yes", checked(true)),
        (FieldType::Checkbox, "en-US", "x", checked(true)),
        (FieldType::Checkbox, "en-US", "0", checked(false)),
        (FieldType::Checkbox, "en-US", "maybe", None),
        (FieldType::Date, "en-US", "2/29/2024", int(day(2024, 2, 29))),
        (FieldType::Date, "de-DE", "29.02.2024", int(day(2024, 2, 29))),
        (FieldType::Date, "de-DE", "2024-02-29", int(day(2024, 2, 29))),
        (FieldType::Date, "en-US", "2/30/2024", None),
        (FieldType::DateTime, "en-US", "2024-02-29T09:30", time(9, 30)),
        (FieldType::DateTime, "en-US", "2/29/2024, 9:30 PM", time(21, 30)),
        (FieldType::DateTime, "en-US", "2/29/2024 12:05 am", time(0, 5)),
        (FieldType::DateTime, "de-DE", "29.02.2024 09:30", time(9, 30)),
        (FieldType::DateTime, "en-US", "2024-02-29T08:30:00Z", time(9, 30)),
        (FieldType::DateTime, "en-US", "2024-02-29T10:30:00.000+02:00", time(9, 30)),
        (FieldType::DateTime, "en-US", "2024-02-29 03:30-0500", time(9, 30)),
        (FieldType::DateTime, "en-US", "2024-02-29", time(0, 0)),
        (FieldType::DateTime, "en-US", "2024-02-29 25:00", None),
        (FieldType::DateTime, "en-US", "2024-02-29 13:00 pm", None),
        (FieldType::DateTime, "en-US", "2024-02-29 09:30:00:00", None),
        (FieldType::DateTime, "en-US", "2024-02-29 09:30:0.1.2", None),
        (FieldType::DateTime, "en-US", "09:30", None),
        (FieldType::DateTime, "en-US", "2024-02-29 09:30 +2", None),
        // On that day clocks went from two to three.
        (FieldType::DateTime, "en-US", "2024-03-31 02:30", int(day(2024, 3, 31) * DAY + 90 * 60_000)),
        (stage(), "en-US", "won", Some(text("Won"))),
        (stage(), "en-US", "Open", None),
        (FieldType::choices(["hot", "big"]), "en-US", "big; hot,big", Some(list([text("big"), text("hot")]))),
        (FieldType::choices(["hot", "big"]), "en-US", "big, cold", None),
        (FieldType::reference("people"), "en-US", "Ann", Some(reference("ann"))),
        (FieldType::reference("people"), "en-US", "Eve", None),
        (FieldType::reference("companies"), "en-US", "Ann", None),
        (FieldType::Rank, "en-US", "i5", None),
        (FieldType::Rank, "en-US", "", None),
        (FieldType::Text, "en-US", " ", Some(text(" "))),
    ] {
        let environment = berlin(locale(tag));
        assert_eq!(kind.read(typed, &environment, &People), expected, "{typed:?} as {kind:?} in {tag}");
    }
}

#[test]
fn copied_cells_are_the_same_where_they_are_pasted() {
    let everything = KINDS.map(str::to_owned);
    for seed in 0..300 {
        let mut random = Random::new(seed);
        let mut table: Table = (0..12).map(|at| (EntityId(format!("r{at:02}")), random.record())).collect();
        let mut collection = collection(&table, random.environment());
        let records: Vec<EntityId> = table.keys().cloned().collect();
        let (rows, first) = (random.below(4) + 1, random.below(KINDS.len()));
        let fields = &everything[first..first + random.below(KINDS.len() - first) + 1];
        let block = collection.copy(Cells { records: &records[..rows], fields }, &table, &());
        assert_eq!(block.size(), (rows, fields.len()));

        // Twice, below each other.
        assert_eq!(block.size_over(rows * 2, fields.len()), (rows * 2, fields.len()));
        let into = Cells { records: &records[4..4 + rows * 2], fields };
        let before = table.clone();
        let edit = collection.paste(&block, into, &table, &());
        let ranks = if fields.iter().any(|field| field == "place") { rows * 2 } else { 0 };
        assert_eq!(edit.refused, ranks, "only the order is nothing to paste");
        write(&mut table, &mut collection, &edit);
        for (at, record) in into.records.iter().enumerate() {
            for field in fields.iter().filter(|field| *field != "place") {
                let kind = &collection.schema().field(field).unwrap().kind;
                let shown = |record| {
                    let value = table.value(record, field).unwrap_or(EntityValue::Null);
                    kind.write(&value, collection.environment(), &())
                };
                assert_eq!(shown(record), shown(&records[at % rows]), "seed {seed}: {field}");
            }
        }
        // Nothing else changed, and doing it again is nothing.
        assert!(table.iter().all(|(id, fields)| into.records.contains(id) || before[id] == *fields));
        assert_eq!(collection.paste(&block, into, &table, &()).changes, []);
    }
}

#[test]
fn a_block_is_repeated_only_if_it_fits_without_a_rest() {
    let block = Block::from_text(vec![vec!["a".into(), "b".into()], vec!["c".into()]]);
    assert_eq!(block.size(), (2, 2));
    assert_eq!((block.text(0, 1), block.text(1, 0), block.text(1, 1), block.text(7, 7)), ("b", "c", "", ""));
    for (selected, expected) in
        [((1, 1), (2, 2)), ((4, 2), (4, 2)), ((2, 6), (2, 6)), ((3, 2), (2, 2)), ((4, 3), (2, 2)), ((0, 0), (2, 2))]
    {
        assert_eq!(block.size_over(selected.0, selected.1), expected, "{selected:?}");
    }
    assert_eq!(Block::default().size_over(3, 3), (0, 0));
}

#[test]
fn a_text_goes_into_every_field_that_understands_it() {
    let table = Table::from([("a".into(), fields([("done", EntityValue::Bool(true))])), ("b".into(), FieldMap::new())]);
    let collection = collection(&table, Environment::default());
    let block = Block::from_text(vec![vec!["5".into(), "Deal 5".into()], vec!["no".into()]]);
    let into = names(["amount", "done"]);
    let edit = collection.paste(&block, Cells { records: &ids(["a", "b"]), fields: &into }, &table, &());
    // `Deal 5` is no box, `no` is no number, and what is missing is empty.
    assert_eq!(edit.refused, 2);
    assert_eq!(edit.changes, [("a".into(), [("amount".to_owned(), FieldOp::Set(EntityValue::Float(5.0)))].into())]);
    let nowhere = names(["amount", "what?"]);
    let edit = collection.paste(&block, Cells { records: &ids(["a"]), fields: &nowhere }, &table, &());
    assert_eq!((edit.changes.len(), edit.refused), (1, 1));
    let nothing = collection.paste(&Block::default(), Cells { records: &ids(["a"]), fields: &into }, &table, &());
    assert_eq!(nothing, Edit::default());
}

#[test]
fn clearing_takes_out_what_is_there() {
    let full = fields([
        ("title", text("x")), ("done", EntityValue::Bool(true)), ("tags", list([text("hot")])),
        ("place", text(&rank_between(None, None).unwrap())),
    ]);
    let table = Table::from([("a".into(), full), ("b".into(), FieldMap::new())]);
    let collection = collection(&table, Environment::default());
    let all = names(["title", "done", "tags", "amount", "place"]);
    let edit = collection.clear(Cells { records: &ids(["a", "b"]), fields: &all }, &table);
    let expected = [
        ("title".to_owned(), FieldOp::Set(EntityValue::Null)),
        ("done".to_owned(), FieldOp::Set(EntityValue::Bool(false))),
        ("tags".to_owned(), FieldOp::Set(list([]))),
    ];
    assert_eq!(edit.changes, [("a".into(), expected.into())]);
    assert_eq!(edit.refused, 2, "the order stays");
}

/// Drags `values` over `count` more records and tells what is there then.
fn dragged(field: &str, values: &[EntityValue], count: usize, towards: Towards, environment: Environment) -> Vec<EntityValue> {
    let id = |at: usize| EntityId(format!("r{at:02}"));
    let table: Table = (0..values.len() + count)
        .map(|at| (id(at), values.get(at).map(|value| fields([(field, value.clone())])).unwrap_or_default()))
        .collect();
    let collection = collection(&table, environment);
    let records: Vec<EntityId> = (0..values.len()).map(id).collect();
    let to: Vec<EntityId> = (values.len()..values.len() + count).map(id).collect();
    let mut after = table.clone();
    let edit = collection.extend(Cells { records: &records, fields: &names([field]) }, &to, towards, &table);
    for (id, patch) in &edit.changes {
        apply_field_patch(after.get_mut(id).unwrap(), patch);
    }
    to.iter().map(|id| after.value(id, field).unwrap_or(EntityValue::Null)).collect()
}

#[test]
fn a_step_goes_on_and_everything_else_is_repeated() {
    let int = EntityValue::Int;
    let float = EntityValue::Float;
    let texts = |all: &[&str]| all.iter().map(|one| text(one)).collect::<Vec<_>>();
    let floats = |all: &[f64]| all.iter().map(|one| float(*one)).collect::<Vec<_>>();
    let days = |all: &[(i32, u8, u8)]| all.iter().map(|one| int(day(one.0, one.1, one.2))).collect::<Vec<_>>();
    let ints = |all: &[i64]| all.iter().map(|one| int(*one)).collect::<Vec<_>>();
    for (field, values, expected) in [
        ("amount", floats(&[5.0]), floats(&[5.0, 5.0, 5.0])),
        ("amount", floats(&[1.0, 2.0]), floats(&[3.0, 4.0, 5.0])),
        // Without 0.30000000000000004.
        ("amount", floats(&[0.1, 0.2]), floats(&[0.3, 0.4, 0.5])),
        ("amount", floats(&[10.0, 7.5]), floats(&[5.0, 2.5, 0.0])),
        ("amount", floats(&[1.0, 2.0, 4.0]), floats(&[1.0, 2.0, 4.0])),
        ("amount", floats(&[3.0, 3.0]), floats(&[3.0, 3.0, 3.0])),
        ("amount", vec![float(1.0), EntityValue::Null], vec![float(1.0), EntityValue::Null, float(1.0)]),
        ("seats", ints(&[10, 20]), ints(&[30, 40, 50])),
        ("due", days(&[(2024, 2, 27)]), days(&[(2024, 2, 27); 3])),
        ("due", days(&[(2024, 2, 27), (2024, 2, 28)]), days(&[(2024, 2, 29), (2024, 3, 1), (2024, 3, 2)])),
        ("due", days(&[(2024, 1, 1), (2024, 1, 8)]), days(&[(2024, 1, 15), (2024, 1, 22), (2024, 1, 29)])),
        ("due", days(&[(2023, 12, 1), (2024, 1, 1)]), days(&[(2024, 2, 1), (2024, 3, 1), (2024, 4, 1)])),
        ("due", days(&[(2023, 12, 31), (2024, 1, 31)]), days(&[(2024, 2, 29), (2024, 3, 31), (2024, 4, 30)])),
        ("due", days(&[(2024, 1, 31), (2024, 2, 29)]), days(&[(2024, 3, 31), (2024, 4, 30), (2024, 5, 31)])),
        ("due", days(&[(2024, 2, 29), (2025, 2, 28)]), days(&[(2026, 2, 28), (2027, 2, 28), (2028, 2, 29)])),
        ("title", texts(&["Item 1", "Item 2"]), texts(&["Item 3", "Item 4", "Item 5"])),
        ("title", texts(&["A-008", "A-009"]), texts(&["A-010", "A-011", "A-012"])),
        ("title", texts(&["A 1", "B 2"]), texts(&["A 1", "B 2", "A 1"])),
        ("title", texts(&["Item 9"]), texts(&["Item 9"; 3])),
        ("title", texts(&["x", "y"]), texts(&["x", "y", "x"])),
        ("stage", texts(&["lead", "won"]), texts(&["lead", "won", "lead"])),
        ("done", vec![EntityValue::Bool(true)], vec![EntityValue::Bool(true); 3]),
        ("owner", vec![reference("ann")], vec![reference("ann"); 3]),
    ] {
        let found = dragged(field, &values, 3, Towards::End, Environment::default());
        assert_eq!(found, expected, "{field}: {values:?}");
    }
    // Upwards, the first value is the one that goes on.
    let up = |field, values: &[EntityValue]| dragged(field, values, 3, Towards::Start, Environment::default());
    assert_eq!(up("seats", &ints(&[5, 7])), ints(&[3, 1, -1]));
    assert_eq!(up("title", &texts(&["a", "b", "c"])), texts(&["c", "b", "a"]));
    // There is no item below zero, and no day after the last.
    assert_eq!(up("title", &texts(&["Item 1", "Item 2"])), [text("Item 0"), EntityValue::Null, EntityValue::Null]);
    let last = dragged("due", &ints(&[99_999_998, 99_999_999]), 2, Towards::End, Environment::default());
    assert_eq!(last, [int(100_000_000), EntityValue::Null]);
    let huge = dragged("seats", &ints(&[0, i64::MAX]), 2, Towards::End, Environment::default());
    assert_eq!(huge, [EntityValue::Null, EntityValue::Null]);
}

#[test]
fn an_appointment_goes_on_at_the_same_time_of_day() {
    let berlin = || Environment { time_zone: TimeZoneId::parse("Europe/Berlin").unwrap(), ..Environment::default() };
    let nine = |month, date, ahead: i64| EntityValue::Int(day(2024, month, date) * DAY + (9 - ahead) * 3_600_000);
    // Clocks go forward on 31 March.
    let found = dragged("made", &[nine(3, 29, 1), nine(3, 30, 1)], 2, Towards::End, berlin());
    assert_eq!(found, [nine(3, 31, 2), nine(4, 1, 2)]);
    let months = dragged("made", &[nine(2, 1, 1), nine(3, 1, 1)], 2, Towards::End, berlin());
    assert_eq!(months, [nine(4, 1, 2), nine(5, 1, 2)]);
    // Every ninety minutes is a step in time, whatever clocks do.
    let at = |minutes: i64| EntityValue::Int(day(2024, 3, 30) * DAY + minutes * 60_000);
    let steps = dragged("made", &[at(1_290), at(1_380)], 3, Towards::End, berlin());
    assert_eq!(steps, [at(1_470), at(1_560), at(1_650)]);
}

#[test]
fn a_record_that_is_selected_twice_is_written_once() {
    let table = Table::from([("a".into(), fields([("amount", EntityValue::Float(1.0))]))]);
    let collection = collection(&table, Environment::default());
    let twice = ids(["a", "a"]);
    let amount = names(["amount"]);
    let cells = Cells { records: &twice, fields: &amount };
    let paste = |first: &str, second: &str| {
        let block = Block::from_text(vec![vec![first.to_owned()], vec![second.to_owned()]]);
        collection.paste(&block, cells, &table, &()).changes
    };
    let set = |value| vec![("a".into(), [("amount".to_owned(), FieldOp::Set(EntityValue::Float(value)))].into())];
    assert_eq!(paste("2", "3"), set(3.0));
    // What it is already in the end is no change.
    assert_eq!(paste("2", "1"), []);
    assert_eq!(collection.clear(cells, &table).changes.len(), 1);
}

fn berlin() -> Environment {
    Environment { time_zone: TimeZoneId::parse("Europe/Berlin").unwrap(), ..Environment::default() }
}

#[test]
fn a_time_after_the_last_day_is_refused() {
    let read = |text: &str| FieldType::DateTime.read(text, &Environment::default(), &());
    for text in ["300000000-01-01T00:00Z", "300000000-01-01", "584556019-04-04T00:00:00Z", "-300000000-01-01 10:00", "2147483647-12-31 10:00+02:00"] {
        assert_eq!(read(text), None, "{text}");
    }
    let last = 100_000_000 * DAY;
    assert_eq!(read("275760-09-13"), Some(EntityValue::Int(last)));
    assert_eq!(read("275760-09-13 00:01"), None);
}

#[test]
fn an_offset_is_written_as_everywhere() {
    let read = |zone: &str| FieldType::DateTime.read(&format!("2024-02-29 09:30{zone}"), &Environment::default(), &());
    let at = |hours: i64| Some(EntityValue::Int(day(2024, 2, 29) * DAY + hours * 3_600_000 + 1_800_000));
    assert_eq!([read("+02:00"), read("+0200"), read(" -01:00"), read("Z"), read(" z")], [at(7), at(7), at(10), at(9), at(9)]);
    for zone in ["+0:2:0:0", "+020:0", "+2", "+25:00", " Europe/Berlin", " noon"] {
        assert_eq!(read(zone), None, "{zone}");
    }
}

#[test]
fn an_hour_that_comes_twice_keeps_its_place() {
    // Clocks go back from three to two.
    let half_past_two = |second: i64| EntityValue::Int(day(2024, 10, 27) * DAY + 1_800_000 + second * 3_600_000);
    let write = |value: &EntityValue| FieldType::DateTime.write(value, &berlin(), &());
    assert_eq!(write(&half_past_two(0)), "2024-10-27 02:30");
    assert_eq!(write(&half_past_two(1)), "2024-10-27 02:30+01:00");
    for value in [half_past_two(0), half_past_two(1)] {
        assert_eq!(FieldType::DateTime.read(&write(&value), &berlin(), &()), Some(value));
    }
    // An hour is an hour, even if clocks show the same time.
    let on = dragged("made", &[half_past_two(0), half_past_two(1)], 2, Towards::End, berlin());
    assert_eq!(on, [half_past_two(2), half_past_two(3)]);
}

#[test]
fn a_word_with_a_number_is_no_amount_of_money() {
    let amount = |tag: &str, text: &str| FieldType::Number.read(text, &locale(tag), &());
    let float = |number| Some(EntityValue::Float(number));
    for text in ["TOP 10", "TRY 3", "ALL 5", "all 5", "CVE 2024", "PEN 7", "500Ft", "50KM", "12 EUR"] {
        assert_eq!(amount("en-US", text), None, "{text}");
        assert_eq!(FieldType::Integer.read(text, &locale("en-US"), &()), None, "{text}");
    }
    // A sign is clear in every language, a name in its own.
    assert_eq!([amount("en-US", "$5"), amount("en-US", "€ 1,200"), amount("en-US", "USD 12")], [5.0, 1200.0, 12.0].map(float));
    assert_eq!([amount("de-DE", "1.200,50 €"), amount("de-DE", "12 EUR"), amount("sv-SE", "100 kr")], [1200.5, 12.0, 100.0].map(float));
}

#[test]
fn a_whole_number_stays_exact() {
    let kind = FieldType::Integer;
    let read = |text: &str| kind.read(text, &Environment::default(), &());
    for number in [i64::MAX, i64::MIN, (1 << 53) + 1, -(1 << 53) - 1] {
        assert_eq!(kind.write(&EntityValue::Int(number), &Environment::default(), &()), number.to_string());
        assert_eq!(read(&number.to_string()), Some(EntityValue::Int(number)));
    }
    assert_eq!(read("9,007,199,254,740,993"), Some(EntityValue::Int(9_007_199_254_740_993)));
    for text in ["9223372036854775808", "-9223372036854775809", "1e19", "9223372036854776000"] {
        assert_eq!(read(text), None, "{text}");
    }
}

#[test]
fn what_gets_into_a_cell_is_what_its_field_holds() {
    let odd = fields([
        ("amount", text("bad")),
        ("watchers", list([reference("ann"), reference("ann"), text("x")])),
        ("owner", list([reference("ann")])),
    ]);
    let full = fields([
        ("done", EntityValue::Bool(true)), ("tags", list([text("hot")])), ("amount", EntityValue::Float(5.0)),
        ("watchers", list([reference("bob")])), ("owner", reference("bob")), ("title", text("Deal")),
    ]);
    let table = Table::from([("a".into(), odd), ("b".into(), full)]);
    let collection = collection(&table, Environment::default());
    let all = names(["done", "tags", "amount", "watchers", "owner", "title"]);
    let from = Cells { records: &ids(["a"]), fields: &all };
    let set = |field: &str, value| (field.to_owned(), FieldOp::Set(value));
    let expected = [
        set("done", EntityValue::Bool(false)), set("tags", list([])), set("amount", EntityValue::Null),
        set("watchers", list([reference("ann")])), set("owner", EntityValue::Null), set("title", EntityValue::Null),
    ];
    let expected = vec![("b".into(), expected.into())];
    let block = collection.copy(from, &table, &());
    assert_eq!(block.text(0, 4), "", "one owner is not a list of them");
    let into = Cells { records: &ids(["b"]), fields: &all };
    assert_eq!(collection.paste(&block, into, &table, &()).changes, expected);
    assert_eq!(collection.extend(from, &ids(["b"]), Towards::End, &table).changes, expected);
}

#[test]
fn some_fields_cannot_be_changed_here() {
    let table = Table::from([("a".into(), fields([("title", text("x")), ("amount", EntityValue::Float(1.0))])), ("b".into(), fields([("amount", EntityValue::Float(2.0))]))]);
    let collection = collection(&table, Environment::default());
    let both = names(["title", "amount"]);
    let edit = collection.clear(Cells { records: &ids(["a", "b"]), fields: &both }, &table);
    let edit = edit.only(|field| field == "title");
    assert_eq!(edit.changes, [("a".into(), [("title".to_owned(), FieldOp::Set(EntityValue::Null))].into())]);
    assert_eq!(edit.refused, 2);
}

/// Its rows become fields, and a row that was shorter than others gets empty cells.
#[test]
fn a_block_can_be_turned() {
    let block = Block::from_text(vec![vec!["a".into(), "b".into(), "c".into()], vec!["d".into()]]).turned();
    assert_eq!(block.size(), (3, 2));
    let texts = [0, 1, 2].map(|row| [block.text(row, 0).to_owned(), block.text(row, 1).to_owned()]);
    assert_eq!(texts, [["a", "d"], ["b", ""], ["c", ""]].map(|row| row.map(str::to_owned)));
    assert_eq!(Block::default().turned(), Block::default());
}

#[test]
fn a_block_knows_its_text() {
    let table = Table::from([("a".into(), fields([("title", text("x")), ("done", EntityValue::Bool(true))]))]);
    let collection = collection(&table, Environment::default());
    let fields = names(["title", "done"]);
    let block = collection.copy(Cells { records: &ids(["a"]), fields: &fields }, &table, &());
    let row = |cells: &[&str]| cells.iter().map(|cell| (*cell).to_owned()).collect::<Vec<_>>();
    assert!(block.has_text(&[row(&["x", "TRUE"])]));
    for other in [vec![], vec![row(&["x"])], vec![row(&["x", "FALSE"])], vec![row(&["x", "TRUE"]), row(&[])], vec![row(&["x", "TRUE", ""])]] {
        assert!(!block.has_text(&other), "{other:?}");
    }
}

#[test]
fn cells_get_a_value_and_add_up() {
    let table = Table::from([
        ("a".into(), fields([("amount", EntityValue::Float(0.1)), ("seats", EntityValue::Int(2)), ("due", EntityValue::Int(7))])),
        ("b".into(), fields([("amount", EntityValue::Float(0.2)), ("seats", text("many"))])),
        ("c".into(), fields([("amount", EntityValue::Float(-0.3))])),
    ]);
    let collection = collection(&table, Environment::default());
    let all = names(["amount", "seats", "due", "title", "what?"]);
    let records = ids(["a", "b", "c"]);
    let totals = collection.add_up(Cells { records: &records, fields: &all }, &table);
    assert_eq!((totals.cells, totals.numbers, totals.average()), (15, 4, Some(0.5)));
    // Exactly what the three doubles add up to, and not what is left after rounding twice.
    let three = collection.add_up(Cells { records: &records, fields: &all[..1] }, &table);
    assert_eq!(three.sum, 2.775_557_561_562_891_4e-17);
    let none = collection.add_up(Cells { records: &records, fields: &all[2..] }, &table);
    assert_eq!((none.cells, none.numbers, none.sum, none.average()), (9, 0, 0.0, None));

    let done = names(["done", "place"]);
    let edit = collection.set(Cells { records: &records[..2], fields: &done }, &EntityValue::Bool(true), &table);
    let checked = |id: &str| (EntityId::from(id), [("done".to_owned(), FieldOp::Set(EntityValue::Bool(true)))].into());
    assert_eq!((edit.changes, edit.refused), (vec![checked("a"), checked("b")], 2));
}
