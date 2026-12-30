//! Putting a record in a place writes the fields that make the view show it there.

use nativeview_collection::{
    Changes, Collection, Environment, Formula, Group, GroupBy, Moved, PlaceError, Sort, ViewId,
    ViewSpec, field,
};
use nativeview_i18n::{CalendarDate, CalendarTime, TimeZoneId, ZonedDateTime};
use nativeview_query::{EntityId, EntityValue, FieldMap, FieldOp, apply_field_patch};

use crate::oracle::Oracle;
use crate::random::Random;
use crate::{Table, collection, fields, place_at, reference, text};

fn write(table: &mut Table, collection: &mut Collection, changes: &Changes) {
    for (id, patch) in changes {
        apply_field_patch(table.get_mut(id).unwrap(), patch);
    }
    collection.apply(changes.iter().map(|(id, _)| (id, table.get(id))));
}

fn shown(collection: &Collection, view: ViewId, path: &[EntityValue]) -> Vec<EntityId> {
    let group = collection.view(view).unwrap().group(path);
    group.map(|group| group.records().cloned().collect()).unwrap_or_default()
}

/// Whether many values belong to a group, so that a record from elsewhere cannot be put there.
fn is_ambiguous(group: &Group) -> bool {
    matches!(group.by, GroupBy::Range { .. } | GroupBy::Initial | GroupBy::Ahead | GroupBy::Ago)
}

/// Whether a path can ask one field for two things at once.
fn can_contradict(spec: &ViewSpec) -> bool {
    let fields: Vec<_> = spec.groups.iter().map(|group| &group.field).collect();
    fields.iter().enumerate().any(|(at, field)| fields[..at].contains(field))
}

#[test]
fn a_record_is_where_it_was_put() {
    let (mut moves, mut refused) = (0, 0);
    for seed in 0..1_500 {
        let mut random = Random::new(seed);
        let mut table = Table::new();
        for _ in 0..random.below(25) + 2 {
            table.insert(random.id(), random.record());
        }
        let mut collection = collection(&table, random.environment());
        let mut spec = ViewSpec { nest: None, ..random.view() };
        if random.one_in(2) {
            spec.filter = None;
        }
        if random.one_in(2) {
            spec.sort.clear();
        }
        let view = collection.open(spec.clone(), &table).unwrap();
        for _ in 0..6 {
            let environment = collection.environment().clone();
            let schema = collection.schema().clone();
            let expected = Oracle { schema: &schema, environment: &environment, table: &table }.view(&spec);
            let paths = expected.paths(spec.groups.len());
            if paths.is_empty() {
                break;
            }
            // One or two records from one group to another, in front of a third or at the end.
            let from = random.pick(&paths).clone();
            let to = random.pick(&paths).clone();
            let there = shown(&collection, view, &from);
            if there.is_empty() {
                continue;
            }
            let mut records = vec![random.pick(&there).clone()];
            if random.one_in(3) {
                let other = random.pick(&there).clone();
                if other != records[0] {
                    records.push(other);
                }
            }
            let old = shown(&collection, view, &to);
            let before = (!old.is_empty() && !random.one_in(4)).then(|| random.pick(&old).clone());
            let moved: Vec<Moved> =
                records.iter().map(|id| Moved { record: id.clone(), from: from.clone() }).collect();
            let context = format!("seed {seed}: {records:?} {from:?} -> {to:?} before {before:?} in {spec:?}");

            let changes = match collection.place(view, &moved, place_at(&to, before.as_ref())) {
                Ok(changes) => changes,
                Err(PlaceError::Ambiguous(id)) => {
                    assert!(spec.groups.iter().any(|group| group.field == id && is_ambiguous(group)));
                    refused += 1;
                    continue;
                }
                Err(PlaceError::NoGroup) if can_contradict(&spec) => continue,
                Err(error) => panic!("{error}: {context}"),
            };
            moves += 1;
            let old_table = table.clone();
            write(&mut table, &mut collection, &changes);
            let new = shown(&collection, view, &to);
            // What the filter does not let in at its new place is gone from the view.
            let oracle = Oracle { schema: &schema, environment: &environment, table: &table };
            let accepts = |id: &&EntityId| {
                spec.filter.as_ref().is_none_or(|filter| oracle.accepts(filter, (id, &table[*id])))
            };
            let visible: Vec<EntityId> = records.iter().filter(accepts).cloned().collect();
            assert!(records.iter().all(|id| new.contains(id) == visible.contains(id)), "{context}\n{changes:?}");

            let by_hand = collection.view(view).unwrap().is_ordered_by_hand();
            if by_hand && spec.sort.len() < 2 {
                // They are next to each other in front of `before`, and nothing else moved.
                let stays = |id: &&EntityId| !records.contains(id);
                let rest: Vec<_> = old.iter().filter(stays).cloned().collect();
                let place = before.as_ref().and_then(|before| old.iter().position(|id| id == before));
                let at = old[..place.unwrap_or(old.len())].iter().filter(stays).count();
                let mut expected = rest;
                expected.splice(at..at, visible.iter().cloned());
                assert_eq!(new, expected, "{context}\n{changes:?}");
            }
            for (id, patch) in &changes {
                // Whoever stands in the way only gets another place in the order.
                let own = records.contains(id);
                assert!(own || (by_hand && patch.keys().all(|field| field == "place")), "{context}");
                assert!(own || patch.len() == 1);
                // Nothing is written that is there already.
                let old = &old_table[id];
                assert!(patch.iter().all(|(field, op)| {
                    !matches!(op, FieldOp::Set(value) if old.get(field) == Some(value))
                }), "{context}\n{changes:?}");
            }

            // Doing the same again changes nothing.
            let again: Vec<Moved> =
                records.iter().map(|id| Moved { record: id.clone(), from: to.clone() }).collect();
            if visible == records && before.as_ref().is_none_or(|before| !records.contains(before)) {
                let changes = collection.place(view, &again, place_at(&to, before.as_ref())).unwrap();
                assert_eq!(changes, Vec::new(), "{context}");
            }
        }
    }
    assert!(moves > 3_000 && refused > 100, "{moves} {refused}");
}

#[test]
fn a_new_record_is_where_it_was_made() {
    let mut made = 0;
    for seed in 0..1_000 {
        let mut random = Random::new(seed);
        let mut table = Table::new();
        for _ in 0..random.below(20) + 1 {
            table.insert(random.id(), random.record());
        }
        let mut collection = collection(&table, random.environment());
        let mut spec = ViewSpec { nest: None, ..random.view() };
        if random.one_in(2) {
            spec.filter = None;
        }
        let view = collection.open(spec.clone(), &table).unwrap();
        let (environment, schema) = (collection.environment().clone(), collection.schema().clone());
        let expected = Oracle { schema: &schema, environment: &environment, table: &table }.view(&spec);
        let paths = expected.paths(spec.groups.len());
        let Some(to) = (!paths.is_empty()).then(|| random.pick(&paths).clone()) else {
            continue;
        };
        let old = shown(&collection, view, &to);
        let before = (!old.is_empty()).then(|| random.pick(&old).clone());
        match collection.fields_at(view, place_at(&to, before.as_ref()), 1) {
            Ok((records, others)) => {
                let [record] = &records[..] else { panic!("one record") };
                let record = record.clone();
                made += 1;
                write(&mut table, &mut collection, &others);
                let id = EntityId::from("new");
                collection.apply([(&id, Some(&record))]);
                let new = shown(&collection, view, &to);
                // The filter can ask for more than one value says.
                let oracle = Oracle { schema: &schema, environment: &environment, table: &table };
                let accepted = spec.filter.as_ref().is_none_or(|filter| oracle.accepts(filter, (&id, &record)));
                assert_eq!(new.contains(&id), accepted, "seed {seed}: {record:?} {to:?} {spec:?}");
                if accepted && collection.view(view).unwrap().is_ordered_by_hand() && spec.sort.len() < 2 {
                    let mut expected = old;
                    let at = expected.iter().position(|id| Some(id) == before.as_ref());
                    expected.insert(at.unwrap_or(expected.len()), id);
                    assert_eq!(new, expected, "seed {seed}");
                }
            }
            Err(PlaceError::Ambiguous(_)) => assert!(spec.groups.iter().any(is_ambiguous)),
            Err(PlaceError::NoGroup) => assert!(can_contradict(&spec), "seed {seed}: {spec:?}"),
            Err(error) => panic!("seed {seed}: {error}"),
        }
    }
    assert!(made > 500, "{made}");
}

fn moved(record: &str, from: Vec<EntityValue>) -> [Moved; 1] {
    [Moved { record: record.into(), from }]
}

fn set(field: &str, value: EntityValue) -> nativeview_query::FieldPatch {
    [(field.to_owned(), FieldOp::Set(value))].into()
}

fn open(record: FieldMap, environment: Environment, spec: ViewSpec) -> (Collection, ViewId) {
    let table = Table::from([("a".into(), record)]);
    let mut collection = collection(&table, environment);
    let view = collection.open(spec, &table).unwrap();
    (collection, view)
}

/// Grouped by one field and sorted by another, so that only the group is written.
fn grouped(group: Group) -> ViewSpec {
    ViewSpec {
        groups: vec![group],
        sort: vec![Sort::ascending("title")],
        ..ViewSpec::default()
    }
}

#[test]
fn a_tag_is_replaced_and_the_others_stay_in_their_order() {
    let list = |tags: &[&str]| EntityValue::List(tags.iter().map(|tag| text(tag)).collect());
    let tagged = fields([("tags", list(&["new", "hot", "odd"]))]);
    let (collection, view) = open(tagged, Environment::default(), grouped(Group::new("tags")));
    let drop = |from: EntityValue, to: EntityValue| {
        let changes = collection.place(view, &moved("a", vec![from]), place_at(&[to], None)).unwrap();
        changes.into_iter().map(|(_, patch)| patch).next()
    };
    assert_eq!(drop(text("hot"), text("big")), Some(set("tags", list(&["new", "big", "odd"]))));
    assert_eq!(drop(text("hot"), text("new")), Some(set("tags", list(&["new", "odd"]))));
    assert_eq!(drop(text("hot"), text("hot")), None);
    assert_eq!(drop(text("hot"), EntityValue::Null), Some(set("tags", list(&[]))));
}

#[test]
fn a_date_keeps_what_the_group_does_not_say() {
    let day = |year, month, day| {
        EntityValue::Int(CalendarDate::new(year, month, day).unwrap().days_since_unix_epoch())
    };
    for (by, old, group, new) in [
        (GroupBy::Day, day(2024, 1, 31), day(2024, 3, 5), day(2024, 3, 5)),
        // From a Wednesday to the Wednesday of another week.
        (GroupBy::Week, day(2024, 1, 31), day(2024, 2, 5), day(2024, 2, 7)),
        (GroupBy::Month, day(2024, 1, 31), day(2024, 2, 1), day(2024, 2, 29)),
        (GroupBy::Month, day(2024, 1, 31), day(2023, 12, 1), day(2023, 12, 31)),
        (GroupBy::Quarter, day(2024, 5, 31), day(2024, 10, 1), day(2024, 11, 30)),
        (GroupBy::Year, day(2024, 2, 29), day(2025, 1, 1), day(2025, 2, 28)),
        (GroupBy::Month, EntityValue::Null, day(2024, 2, 1), day(2024, 2, 1)),
        (GroupBy::Month, day(2024, 1, 31), EntityValue::Null, EntityValue::Null),
    ] {
        let due = fields([("due", old)]);
        let (collection, view) = open(due, Environment::default(), grouped(Group::by("due", by)));
        let changes = collection.place(view, &moved("a", vec![]), place_at(&[group], None)).unwrap();
        assert_eq!(changes, [("a".into(), set("due", new))], "{by:?}");
    }
}

#[test]
fn an_appointment_keeps_its_time_of_day_over_a_change_of_the_clocks() {
    let berlin = TimeZoneId::parse("Europe/Berlin").unwrap();
    let at = |month, day, hour, minute| {
        let date = CalendarDate::new(2024, month, day).unwrap();
        let time = CalendarTime::new(hour, minute, 0).unwrap();
        let there = ZonedDateTime::from_local_compatible(date, time, berlin.clone()).unwrap();
        (EntityValue::Int(there.epoch_seconds() * 1_000), EntityValue::Int(date.days_since_unix_epoch()))
    };
    let environment = || Environment { time_zone: berlin.clone(), ..Environment::default() };
    for (old, target, new) in [
        // Clocks go forward on 31 March and back on 27 October.
        (at(3, 30, 9, 0), at(3, 31, 9, 0), at(3, 31, 9, 0)),
        (at(3, 31, 9, 0), at(3, 30, 9, 0), at(3, 30, 9, 0)),
        (at(10, 26, 9, 0), at(10, 27, 9, 0), at(10, 27, 9, 0)),
        // 02:30 does not exist on that day.
        (at(3, 30, 2, 30), at(3, 31, 0, 0), at(3, 31, 3, 30)),
        // And twice on this one. The first counts.
        (at(10, 26, 2, 30), at(10, 27, 0, 0), at(10, 27, 2, 30)),
    ] {
        let made = fields([("made", old.0)]);
        let (collection, view) = open(made, environment(), grouped(Group::by("made", GroupBy::Day)));
        let changes = collection.place(view, &moved("a", vec![]), place_at(&[target.1], None)).unwrap();
        assert_eq!(changes, [("a".into(), set("made", new.0))]);
    }
    let (collection, view) = open(FieldMap::new(), environment(), grouped(Group::by("made", GroupBy::Day)));
    let changes = collection.place(view, &moved("a", vec![]), place_at(&[at(3, 31, 0, 0).1], None)).unwrap();
    assert_eq!(changes, [("a".into(), set("made", at(3, 31, 0, 0).0))], "a day begins at midnight there");
}

#[test]
fn a_new_record_gets_what_the_filter_asks_for() {
    let filter = field("owner")
        .equals(Formula::Me)
        .and(field("tags").contains("hot"))
        .and(field("tags").contains("new"))
        .and(field("done"))
        .and(field("due").equals(Formula::Today))
        .and(field("title").contains("x"))
        .and(field("amount").above(5))
        .and(field("stage").one_of(["lead", "talk"]))
        .and(field("seats").empty().or(field("seats").equals(4)));
    let spec = ViewSpec {
        filter: Some(filter),
        ..grouped(Group::new("tags"))
    };
    let environment = Environment {
        me: Some("ann".into()),
        now_ms: 5 * 86_400_000,
        ..Environment::default()
    };
    let (collection, view) = open(FieldMap::new(), environment, spec);
    let (records, others) = collection.fields_at(view, place_at(&[text("big")], None), 1).unwrap();
    let record = records[0].clone();
    let tags = EntityValue::List(vec![text("hot"), text("new"), text("big")]);
    let expected = fields([
        ("owner", reference("ann")),
        ("tags", tags),
        ("done", EntityValue::Bool(true)),
        ("due", EntityValue::Int(5)),
    ]);
    assert_eq!((record, others), (expected, Vec::new()));
}

#[test]
fn places_that_are_not_there_are_refused() {
    let owned = fields([("amount", EntityValue::Float(3.0)), ("due", EntityValue::Int(40))]);
    let month = Group::by("due", GroupBy::Month);
    let (mut collection, view) = open(owned, Environment::default(), grouped(month));
    let place = |collection: &Collection, record: &str, to: &[EntityValue]| {
        collection.place(view, &moved(record, vec![]), place_at(to, None)).unwrap_err()
    };
    assert_eq!(place(&collection, "b", &[EntityValue::Null]), PlaceError::NoRecord("b".into()));
    assert_eq!(place(&collection, "a", &[]), PlaceError::NoGroup);
    assert_eq!(place(&collection, "a", &[text("x")]), PlaceError::NoGroup);
    assert_eq!(place(&collection, "a", &[EntityValue::Int(5)]), PlaceError::NoGroup, "no first of a month");
    collection.close(view);
    assert_eq!(place(&collection, "a", &[EntityValue::Null]), PlaceError::NoView);
    assert_eq!(collection.fields_at(view, place_at(&[], None), 1).unwrap_err(), PlaceError::NoView);

    let done = grouped(Group::new("done"));
    let (collection, view) = open(FieldMap::new(), Environment::default(), done);
    let nothing = [EntityValue::Null];
    let refused = collection.place(view, &moved("a", vec![]), place_at(&nothing, None));
    assert_eq!(refused, Err(PlaceError::NoGroup), "a box is checked or not");
}

#[test]
fn a_record_can_be_given_to_somebody_who_has_none() {
    let owned = fields([("owner", reference("ann"))]);
    let (mut collection, view) = open(owned, Environment::default(), grouped(Group::new("owner")));
    let to_bob = [reference("bob")];
    let expected = [("a".into(), set("owner", reference("bob")))];
    assert_eq!(collection.place(view, &moved("a", vec![]), place_at(&to_bob, None)).unwrap(), expected);
    let new = fields([("owner", reference("bob"))]);
    assert_eq!(collection.fields_at(view, place_at(&to_bob, None), 1).unwrap(), (vec![new.clone()], Vec::new()));
    // It is the same if there once was a record.
    let b = EntityId::from("b");
    collection.apply([(&b, Some(&new))]);
    collection.apply([(&b, None)]);
    assert_eq!(collection.place(view, &moved("a", vec![]), place_at(&to_bob, None)).unwrap(), expected);
    let refused = collection.place(view, &moved("a", vec![]), place_at(&[reference("")], None));
    assert_eq!(refused, Err(PlaceError::NoGroup));

    let twice = ViewSpec {
        groups: vec![Group::new("watchers"), Group::new("watchers")],
        ..grouped(Group::new("watchers"))
    };
    let (collection, view) = open(FieldMap::new(), Environment::default(), twice);
    let people = [reference("eve"), reference("dan")];
    let (records, _) = collection.fields_at(view, place_at(&people, None), 1).unwrap();
    assert_eq!(records, [fields([("watchers", EntityValue::List(people.into()))])]);
}

#[test]
fn an_option_that_is_gone_takes_no_records() {
    let staged = fields([("stage", text("lead"))]);
    let (mut collection, view) = open(staged, Environment::default(), grouped(Group::new("stage")));
    let place = |collection: &Collection| collection.place(view, &moved("a", vec![]), place_at(&[text("gone")], None));
    assert_eq!(place(&collection), Err(PlaceError::NoGroup));
    // Somebody still has it, so people see the group.
    let b = EntityId::from("b");
    collection.apply([(&b, Some(&fields([("stage", text("gone"))])))]);
    assert_eq!(place(&collection), Ok(vec![("a".into(), set("stage", text("gone")))]));
    collection.apply([(&b, None)]);
    assert_eq!(place(&collection), Err(PlaceError::NoGroup));
}

#[test]
fn a_place_for_values_a_field_cannot_hold_is_refused() {
    let day = 86_400_000;
    let record = || {
        fields([("made", EntityValue::Int(3_600_000)), ("title", text("x")), ("seats", EntityValue::Int(1))])
    };
    let float = EntityValue::Float;
    let int = EntityValue::Int;
    for (group, to) in [
        (Group::new("amount"), float(f64::INFINITY)),
        (Group::new("amount"), float(f64::NAN)),
        (Group::new("seats"), float(1.5)),
        (Group::new("due"), int(100_000_001)),
        (Group::new("made"), int(100_000_000 * day + 1)),
        // The last day has a midnight, but no one o'clock.
        (Group::by("made", GroupBy::Day), int(100_000_000)),
        (Group::by("due", GroupBy::Day), int(1 << 40)),
        (Group::new("title"), text("")),
        (Group::new("place"), text("not a rank")),
        (Group::by("title", GroupBy::Initial), text("Banana")),
        (Group::by("title", GroupBy::Initial), text("a")),
        (Group::by("title", GroupBy::Initial), text("\u{c4}")),
        (Group::new("stage"), text("")),
    ] {
        let (collection, view) = open(record(), Environment::default(), grouped(group.clone()));
        let to = [to];
        let refused = collection.place(view, &moved("a", vec![]), place_at(&to, None));
        assert_eq!(refused, Err(PlaceError::NoGroup), "{to:?} in {group:?}");
    }
    // The first day of a span can be before the first day a date can have. The group is there all the same.
    let due = fields([("due", int(-100_000_000))]);
    for by in [GroupBy::Week, GroupBy::Month, GroupBy::Quarter, GroupBy::Year] {
        let (collection, view) = open(due.clone(), Environment::default(), grouped(Group::by("due", by)));
        let root = collection.view(view).unwrap().root();
        let value = root.groups().next().unwrap().value();
        assert_eq!(root.group(&value).map(|group| group.len()), Some(1), "{by:?} {value:?}");
        assert_eq!(collection.place(view, &moved("a", vec![]), place_at(&[value], None)), Ok(Vec::new()));
    }
}

#[test]
fn a_record_that_is_moved_twice_is_moved_once() {
    let ranked = |rank: &str| fields([("place", text(rank))]);
    let table = Table::from([("a".into(), ranked("i0")), ("b".into(), ranked("i1")), ("c".into(), ranked("i2"))]);
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(ViewSpec::default(), &table).unwrap();
    let [a] = moved("a", vec![]);
    let changes = collection.place(view, &[a.clone(), a], place_at(&[], None)).unwrap();
    assert_eq!(changes, [("a".into(), set("place", text("i3")))]);
}

#[test]
fn each_division_a_record_comes_from_counts_by_itself() {
    let list = |tags: &[&str]| EntityValue::List(tags.iter().map(|tag| text(tag)).collect());
    let record = || fields([("tags", list(&["hot", "big"])), ("seats", EntityValue::Int(1))]);
    let spec = |groups| ViewSpec { groups, ..grouped(Group::new("tags")) };
    let two = [text("new"), EntityValue::Int(1)];
    let (collection, view) =
        open(record(), Environment::default(), spec(vec![Group::new("tags"), Group::new("seats")]));
    for from in [vec![text("hot"), text("what?")], vec![text("hot")]] {
        let changes = collection.place(view, &moved("a", from), place_at(&two, None)).unwrap();
        assert_eq!(changes, [("a".into(), set("tags", list(&["new", "big"])))]);
    }
    // One field divides twice: what one of them takes away and the other puts there stays.
    let (collection, view) =
        open(record(), Environment::default(), spec(vec![Group::new("tags"), Group::new("tags")]));
    let place = |from: [&str; 2], to: [&str; 2]| {
        let changes = collection.place(view, &moved("a", from.map(text).into()), place_at(&to.map(text), None)).unwrap();
        changes.into_iter().map(|(_, patch)| patch).next()
    };
    assert_eq!(place(["hot", "big"], ["big", "new"]), Some(set("tags", list(&["big", "new"]))));
    assert_eq!(place(["hot", "big"], ["big", "hot"]), None);
    assert_eq!(place(["hot", "big"], ["new", "old"]), Some(set("tags", list(&["new", "old"]))));
}

#[test]
fn a_new_record_gets_what_the_filter_asks_for_from_either_side() {
    let filter = Formula::Me
        .equals(field("owner"))
        .and(field("tags").contains("hot"))
        .and(field("tags").contains("hot"))
        .and(field("title").one_of(["Deal"]))
        .and(field("shelf").equals("not a rank"));
    let environment = Environment { me: Some("ann".into()), ..Environment::default() };
    let spec = ViewSpec { filter: Some(filter), ..grouped(Group::new("stage")) };
    let (collection, view) = open(FieldMap::new(), environment, spec);
    let (records, _) = collection.fields_at(view, place_at(&[text("won")], None), 1).unwrap();
    let record = records[0].clone();
    let expected = fields([
        ("owner", reference("ann")),
        ("tags", EntityValue::List(vec![text("hot")])),
        ("title", text("Deal")),
        ("stage", text("won")),
    ]);
    assert_eq!(record, expected);
}

#[test]
fn a_new_record_only_changes_others_that_have_to_move() {
    // Nothing fits in front of the least rank there is, so all of them get a new one, and `b` the one it has.
    let least = "0".repeat(19);
    let ranked = |rank: &str| fields([("place", text(rank))]);
    let table = Table::from([("a".into(), ranked(&least)), ("b".into(), ranked("i2"))]);
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(ViewSpec::default(), &table).unwrap();
    let (records, others) = collection.fields_at(view, place_at(&[], Some(&"a".into())), 1).unwrap();
    assert_eq!(records, [ranked("i0")]);
    assert_eq!(others, [("a".into(), set("place", text("i1")))]);
}

#[test]
fn an_appointment_stays_on_its_day_if_clocks_skip_the_end_of_it() {
    // On 29 March 2025, clocks in Nuuk went from 23:00 to midnight.
    let nuuk = TimeZoneId::parse("America/Nuuk").unwrap();
    let at = |day, hour, minute| {
        let date = CalendarDate::new(2025, 3, day).unwrap();
        let time = CalendarTime::new(hour, minute, 0).unwrap();
        ZonedDateTime::from_local_compatible(date, time, nuuk.clone()).unwrap().epoch_seconds() * 1_000
    };
    let made = fields([("made", EntityValue::Int(at(28, 23, 30)))]);
    let environment = Environment { time_zone: nuuk.clone(), ..Environment::default() };
    let (collection, view) = open(made, environment, grouped(Group::by("made", GroupBy::Day)));
    let target = CalendarDate::new(2025, 3, 29).unwrap().days_since_unix_epoch();
    let changes = collection.place(view, &moved("a", vec![]), place_at(&[EntityValue::Int(target)], None)).unwrap();
    assert_eq!(changes, [("a".into(), set("made", EntityValue::Int(at(29, 22, 30))))]);
}

#[test]
fn any_rank_a_view_sorts_by_is_an_order_people_set() {
    let ranked = |place: &str, shelf: &str| fields([("place", text(place)), ("shelf", text(shelf))]);
    let table = Table::from([("a".into(), ranked("i0", "i5")), ("b".into(), ranked("i1", "i4"))]);
    let mut collection = collection(&table, Environment::default());
    let spec = ViewSpec { sort: vec![Sort::ascending("shelf")], ..ViewSpec::default() };
    let view = collection.open(spec, &table).unwrap();
    assert!(collection.view(view).unwrap().is_ordered_by_hand());
    assert_eq!(shown(&collection, view, &[]), ["b".into(), "a".into()]);
    let changes = collection.place(view, &moved("a", vec![]), place_at(&[], Some(&"b".into()))).unwrap();
    assert_eq!(changes, [("a".into(), set("shelf", text("i3")))]);
    let down = ViewSpec { sort: vec![Sort::descending("shelf")], ..ViewSpec::default() };
    let view = collection.open(down, &table).unwrap();
    assert!(!collection.view(view).unwrap().is_ordered_by_hand());
}

#[test]
fn a_rank_that_divides_the_records_does_not_order_them_too() {
    let ranked = |rank: &str| fields([("place", text(rank))]);
    let table = Table::from([("a".into(), ranked("i1")), ("b".into(), ranked("i5")), ("c".into(), ranked("i5"))]);
    let mut collection = collection(&table, Environment::default());
    let groups = vec![Group::new("place")];
    let view = collection.open(ViewSpec { groups, ..ViewSpec::default() }, &table).unwrap();
    assert!(!collection.view(view).unwrap().is_ordered_by_hand());
    let expected = vec![("a".into(), set("place", text("i5")))];
    for before in [None, Some("c".into())] {
        let changes = collection.place(view, &moved("a", vec![text("i1")]), place_at(&[text("i5")], before.as_ref()));
        assert_eq!(changes.as_ref(), Ok(&expected));
    }
    assert_eq!(collection.fields_at(view, place_at(&[text("i7")], None), 1), Ok((vec![ranked("i7")], Vec::new())));
}

#[test]
fn a_new_record_gets_numbers_the_filter_works_out() {
    let environment = || Environment { now_ms: 5 * 86_400_000 + 7, ..Environment::default() };
    let int = EntityValue::Int;
    for (filter, expected) in [
        (field("due").equals(Formula::Today + 1), fields([("due", int(6))])),
        (field("due").equals(20_000.0), fields([("due", int(20_000))])),
        ((Formula::Now.day() - 2).equals(field("due")), fields([("due", int(3))])),
        (field("made").equals(Formula::Now), fields([("made", int(5 * 86_400_000 + 7))])),
        (field("amount").equals(3), fields([("amount", EntityValue::Float(3.0))])),
        (field("seats").equals(3.0), fields([("seats", int(3))])),
        // No record can have these.
        (field("seats").equals(1.5), FieldMap::new()),
        (field("due").equals(1.5), FieldMap::new()),
        (field("amount").equals(Formula::from(1) / 0), FieldMap::new()),
        // And these say nothing about one record alone.
        (field("amount").equals(field("seats") + 1), FieldMap::new()),
    ] {
        let spec = ViewSpec { filter: Some(filter.clone()), sort: vec![Sort::ascending("title")], ..ViewSpec::default() };
        let (collection, view) = open(FieldMap::new(), environment(), spec);
        let made = collection.fields_at(view, place_at(&[], None), 1);
        assert_eq!(made, Ok((vec![expected], Vec::new())), "{:?}", filter.to_value());
    }
}

#[test]
fn several_new_records_stand_below_each_other() {
    let ranked = |rank: &str| fields([("place", text(rank))]);
    let table = Table::from([("a".into(), ranked("i1")), ("b".into(), ranked("i2"))]);
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(ViewSpec::default(), &table).unwrap();
    for (before, expected) in [(None, ["a", "b", "x", "y", "z"]), (Some("b".into()), ["a", "x", "y", "z", "b"])] {
        let (records, others) = collection.fields_at(view, place_at(&[], before.as_ref()), 3).unwrap();
        assert_eq!((records.len(), others), (3, Vec::new()));
        let new: Vec<(EntityId, FieldMap)> = ["x".into(), "y".into(), "z".into()].into_iter().zip(records).collect();
        collection.apply(new.iter().map(|(id, fields)| (id, Some(fields))));
        assert_eq!(shown(&collection, view, &[]), expected.map(EntityId::from));
        collection.apply(new.iter().map(|(id, _)| (id, None)));
    }
    assert_eq!(collection.fields_at(view, place_at(&[], None), 0).unwrap(), (Vec::new(), Vec::new()));
}
