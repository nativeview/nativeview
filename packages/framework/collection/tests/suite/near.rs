//! Groups of dates by how far they are from today.

use nativeview_collection::{
    Collection, Environment, Group, GroupBy, GroupRef, Moved, Near, Order, PlaceError, Sort, ViewError, ViewId,
    ViewSpec,
};
use nativeview_i18n::TimeZoneId;
use nativeview_query::{EntityId, EntityValue, FieldOp};

use crate::{Table, collection, fields, place_at};

const DAY: i64 = 86_400_000;
/// The day all of this happens on.
const TODAY: i64 = 20_000;
const HOUR: i64 = 3_600_000;

fn at(now_ms: i64) -> Environment {
    Environment { now_ms, ..Environment::default() }
}

fn spec(groups: Vec<Group>) -> ViewSpec {
    ViewSpec { groups, sort: vec![Sort::ascending("title")], ..ViewSpec::default() }
}

/// Records that are this many days from today, and are called so.
fn table(away: &[i64]) -> Table {
    let record = |away: &i64| {
        let made = (TODAY + away) * DAY + 9 * HOUR;
        fields([("due", EntityValue::Int(TODAY + away)), ("made", EntityValue::Int(made))])
    };
    away.iter().map(|away| (EntityId(away.to_string()), record(away))).collect()
}

/// The groups there are, and the records in them.
fn shown(collection: &Collection, view: ViewId) -> Vec<(EntityValue, Vec<String>)> {
    let root = collection.view(view).unwrap().root();
    let records = |group: GroupRef<'_>| {
        let mut ids: Vec<i64> = group.records().map(|id| id.as_str().parse().unwrap()).collect();
        ids.sort_unstable();
        ids.into_iter().map(|id| id.to_string()).collect()
    };
    root.groups().map(|group| (group.value(), records(group))).collect()
}

/// The same with the names of the groups.
fn named(collection: &Collection, view: ViewId, by: GroupBy) -> Vec<(Near, Vec<String>)> {
    let named = |(value, records)| (Near::of(by, &value).unwrap(), records);
    shown(collection, view).into_iter().map(named).collect()
}

#[test]
fn a_date_is_in_the_group_that_says_how_far_it_is() {
    let away = [-400, -31, -30, -8, -7, -2, -1, 0, 1, 2, 7, 8, 30, 31, 400];
    let table = table(&away);
    let is = |near, records: &[i64]| (near, records.iter().map(ToString::to_string).collect::<Vec<_>>());
    let ahead = [
        is(Near::Earlier, &[-400, -31, -30, -8, -7, -2, -1]),
        is(Near::Today, &[0]),
        is(Near::Tomorrow, &[1]),
        is(Near::Next(7), &[2, 7]),
        is(Near::Next(30), &[8, 30]),
        is(Near::Later, &[31, 400]),
    ];
    let ago = [
        is(Near::Earlier, &[-400, -31]),
        is(Near::Last(30), &[-30, -8]),
        is(Near::Last(7), &[-7, -2]),
        is(Near::Yesterday, &[-1]),
        is(Near::Today, &[0]),
        is(Near::Later, &[1, 2, 7, 8, 30, 31, 400]),
    ];
    // In the morning, and a moment before midnight.
    for now in [TODAY * DAY, TODAY * DAY + DAY - 1] {
        let mut collection = collection(&table, at(now));
        for field in ["due", "made"] {
            for (by, expected) in [(GroupBy::Ahead, &ahead), (GroupBy::Ago, &ago)] {
                let view = collection.open(spec(vec![Group::by(field, by)]), &table).unwrap();
                assert_eq!(named(&collection, view, by), expected, "{field} {by:?}");
                let descending = Group { order: Order::Descending, ..Group::by(field, by) };
                let view = collection.open(spec(vec![descending]), &table).unwrap();
                let mut expected = expected.to_vec();
                expected.reverse();
                assert_eq!(named(&collection, view, by), expected, "{field} {by:?}");
            }
        }
    }
}

/// The group keeps its value, so that it stays open or closed.
#[test]
fn at_midnight_tomorrow_becomes_today() {
    let table = table(&[1]);
    let mut collection = collection(&table, at(TODAY * DAY));
    let group = Group { hide_empty: true, ..Group::by("due", GroupBy::Ahead) };
    let view = collection.open(spec(vec![group]), &table).unwrap();
    let revision = |collection: &Collection| collection.view(view).unwrap().revision();
    let first = revision(&collection);
    let only = |near| vec![(near, vec!["1".to_owned()])];
    assert_eq!(named(&collection, view, GroupBy::Ahead), only(Near::Tomorrow));
    collection.set_environment(at((TODAY + 1) * DAY - 1));
    assert_eq!((named(&collection, view, GroupBy::Ahead), revision(&collection)), (only(Near::Tomorrow), first));
    collection.set_environment(at((TODAY + 1) * DAY));
    assert_eq!(named(&collection, view, GroupBy::Ahead), only(Near::Today));
    assert!(revision(&collection) > first);
    collection.set_environment(at((TODAY + 2) * DAY));
    assert_eq!(named(&collection, view, GroupBy::Ahead), only(Near::Earlier));
}

/// Where it is already tomorrow, an appointment in the evening is one of today.
#[test]
fn today_is_the_day_where_people_are() {
    let evening = fields([("made", EntityValue::Int(TODAY * DAY + 23 * HOUR))]);
    let table = Table::from([("1".into(), evening)]);
    let mut collection = collection(&table, at(TODAY * DAY + 22 * HOUR));
    let group = Group { hide_empty: true, ..Group::by("made", GroupBy::Ahead) };
    let view = collection.open(spec(vec![group]), &table).unwrap();
    let near = |collection: &Collection| named(collection, view, GroupBy::Ahead)[0].0;
    assert_eq!(near(&collection), Near::Today);
    for (zone, expected) in [("+01:30", Near::Tomorrow), ("+03:00", Near::Today), ("-05:00", Near::Today)] {
        let time_zone = TimeZoneId::parse(zone).unwrap();
        collection.set_environment(Environment { time_zone, ..at(TODAY * DAY + 22 * HOUR) });
        assert_eq!(near(&collection), expected, "{zone}");
    }
}

#[test]
fn today_and_the_day_next_to_it_are_there_without_a_record() {
    let table = Table::new();
    let mut collection = collection(&table, at(TODAY * DAY));
    let mut values = |by, hide_empty, order| {
        let group = Group { hide_empty, order, ..Group::by("due", by) };
        let view = collection.open(spec(vec![group]), &table).unwrap();
        named(&collection, view, by).into_iter().map(|(near, _)| near).collect::<Vec<_>>()
    };
    assert_eq!(values(GroupBy::Ahead, false, Order::Ascending), [Near::Today, Near::Tomorrow]);
    assert_eq!(values(GroupBy::Ahead, false, Order::Descending), [Near::Tomorrow, Near::Today]);
    assert_eq!(values(GroupBy::Ago, false, Order::Ascending), [Near::Yesterday, Near::Today]);
    assert!(values(GroupBy::Ahead, true, Order::Ascending).is_empty());
}

#[test]
fn only_dates_are_near_and_only_these_values_are_groups() {
    let table = Table::new();
    let mut collection = collection(&table, at(TODAY * DAY));
    for field in ["title", "amount", "seats", "done", "stage"] {
        let refused = collection.open(spec(vec![Group::by(field, GroupBy::Ago)]), &table).unwrap_err();
        assert_eq!(refused, ViewError::Group(field.into()));
    }
    let known = |by| (-40..=40).filter(|start| Near::of(by, &EntityValue::Int(*start)).is_some()).collect::<Vec<_>>();
    assert_eq!(known(GroupBy::Ahead), [-1, 0, 1, 2, 8, 31]);
    assert_eq!(known(GroupBy::Ago), [-31, -8, -2, -1, 0, 1]);
    assert!(known(GroupBy::Day).is_empty());
    assert_eq!(Near::of(GroupBy::Ahead, &EntityValue::Null), None);
    assert_eq!(Near::of(GroupBy::Ahead, &EntityValue::Float(1.0)), None);
}

/// Only a group of one day says which day it is.
#[test]
fn a_record_moves_to_a_day_and_not_to_many() {
    let day = |away: i64| EntityValue::Int(TODAY + away);
    let time = |away: i64, hour: i64| EntityValue::Int((TODAY + away) * DAY + hour * HOUR);
    let unclear = |field: &str| Err(PlaceError::Ambiguous(field.into()));
    let none = || EntityValue::Null;
    for (field, by, old, group, new) in [
        ("due", GroupBy::Ahead, day(12), 0, Ok(Some(day(0)))),
        ("due", GroupBy::Ahead, day(-3), 1, Ok(Some(day(1)))),
        ("due", GroupBy::Ahead, none(), 1, Ok(Some(day(1)))),
        ("due", GroupBy::Ago, day(12), -1, Ok(Some(day(-1)))),
        ("due", GroupBy::Ago, none(), 0, Ok(Some(day(0)))),
        // An appointment keeps its time of day, and a new one gets the first of it.
        ("made", GroupBy::Ahead, time(12, 9), 1, Ok(Some(time(1, 9)))),
        ("made", GroupBy::Ahead, none(), 1, Ok(Some(time(1, 0)))),
        // It is there already.
        ("due", GroupBy::Ahead, day(12), 8, Ok(None)),
        ("due", GroupBy::Ahead, day(-12), -1, Ok(None)),
        ("made", GroupBy::Ago, time(-12, 9), -8, Ok(None)),
        // Which one?
        ("due", GroupBy::Ahead, day(0), 2, unclear("due")),
        ("due", GroupBy::Ahead, day(0), -1, unclear("due")),
        ("due", GroupBy::Ahead, none(), 31, unclear("due")),
        ("due", GroupBy::Ago, day(0), 1, unclear("due")),
        ("made", GroupBy::Ago, time(0, 9), -2, unclear("made")),
        // No group begins there.
        ("due", GroupBy::Ahead, day(0), 3, Err(PlaceError::NoGroup)),
        ("due", GroupBy::Ahead, day(0), -8, Err(PlaceError::NoGroup)),
        ("made", GroupBy::Ago, time(0, 9), TODAY, Err(PlaceError::NoGroup)),
    ] {
        let context = format!("{field} {old:?} {by:?} {group}");
        let table = Table::from([("1".into(), fields([(field, old)]))]);
        let mut collection = collection(&table, at(TODAY * DAY + 5 * HOUR));
        let view = collection.open(spec(vec![Group::by(field, by)]), &table).unwrap();
        let moved = [Moved { record: "1".into(), from: Vec::new() }];
        let to = [EntityValue::Int(group)];
        let changes = collection.place(view, &moved, place_at(&to, None));
        let set = |value| vec![("1".into(), [(field.to_owned(), FieldOp::Set(value))].into())];
        assert_eq!(changes, new.map(|new| new.map(set).unwrap_or_default()), "{context}");
    }
}

#[test]
fn a_day_in_a_group_of_many_says_which_one() {
    let record = fields([("due", EntityValue::Int(TODAY)), ("amount", EntityValue::Float(1.0))]);
    let table = Table::from([("1".into(), record)]);
    let mut collection = collection(&table, at(TODAY * DAY));
    let range = GroupBy::Range { start: 0.0, size: 10.0 };
    let twice = |field: &str, by| spec(vec![Group::by(field, by), Group::new(field)]);
    let days = collection.open(twice("due", GroupBy::Ahead), &table).unwrap();
    let numbers = collection.open(twice("amount", range), &table).unwrap();
    let place = |view, to: [EntityValue; 2]| {
        let moved = [Moved { record: "1".into(), from: Vec::new() }];
        collection.place(view, &moved, place_at(&to, None))
    };
    let set = |field: &str, value| Ok(vec![("1".into(), [(field.to_owned(), FieldOp::Set(value))].into())]);
    let day = |away| EntityValue::Int(TODAY + away);
    assert_eq!(place(days, [EntityValue::Int(2), day(5)]), set("due", day(5)));
    // The next 7 days do not have a day in two weeks.
    assert_eq!(place(days, [EntityValue::Int(2), day(14)]), Err(PlaceError::Ambiguous("due".into())));
    let float = EntityValue::Float;
    assert_eq!(place(numbers, [float(10.0), float(12.5)]), set("amount", float(12.5)));
    assert_eq!(place(numbers, [float(10.0), float(22.5)]), Err(PlaceError::Ambiguous("amount".into())));
}
