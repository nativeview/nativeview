//! Views that are kept up to date show what they would show if they were computed from nothing.

use nativeview_collection::{
    Aggregate, Collection, Comparison, Environment, Field, FieldType, Formula, FormulaError, Group, GroupBy,
    Moved, Schema, Sort, Total, ViewError, ViewId, ViewSpec, field,
};
use nativeview_query::{EntityId, EntityValue, FieldMap};

use crate::oracle::Oracle;
use crate::random::{KINDS, Random};
use crate::{Table, collection, collection_of, fields, place_at, schema, text};

fn check(collection: &Collection, table: &Table, view: ViewId, context: &dyn Fn() -> String) {
    let shown = collection.view(view).unwrap();
    let oracle = Oracle {
        schema: collection.schema(),
        environment: collection.environment(),
        table,
    };
    oracle.view(shown.spec()).check(shown, shown.root(), context);
}

/// Every fourth seed from `first`. A longer search: `NV_COLLECTION_SEEDS=5000`.
fn seeds(first: usize) -> impl Iterator<Item = u64> {
    let asked = std::env::var("NV_COLLECTION_SEEDS").ok();
    let count = asked.and_then(|seeds| seeds.parse().ok()).unwrap_or(120);
    (0..count).skip(first).step_by(4)
}

macro_rules! in_parts {
    ($($name:ident: $first:literal,)*) => {
        $(
            #[test]
            fn $name() {
                random_edits_leave_what_a_new_view_would_show(seeds($first));
            }
        )*
    };
}

in_parts! {
    random_edits_leave_what_a_new_view_would_show_1: 0,
    random_edits_leave_what_a_new_view_would_show_2: 1,
    random_edits_leave_what_a_new_view_would_show_3: 2,
    random_edits_leave_what_a_new_view_would_show_4: 3,
}

fn random_edits_leave_what_a_new_view_would_show(seeds: impl Iterator<Item = u64>) {
    for seed in seeds {
        let mut random = Random::new(seed);
        let mut table = Table::new();
        for _ in 0..random.below(30) {
            table.insert(random.id(), random.record());
        }
        let mut collection = collection(&table, random.environment());
        let mut views = Vec::new();
        for step in 0..40 {
            if views.len() < 3 || random.one_in(12) {
                views.push(collection.open(random.view(), &table).unwrap());
            }
            if views.len() > 3 {
                let closed = views.remove(random.below(views.len()));
                collection.close(closed);
                assert!(collection.view(closed).is_none());
            }
            if random.one_in(10) {
                collection.set_environment(random.environment());
            }

            // Several edits at once, some of them to the same record, some that change nothing.
            let mut batch: Vec<(EntityId, Option<FieldMap>)> = Vec::new();
            for _ in 0..*random.pick(&[1, 1, 2, 5, 25]) {
                let id = random.id();
                let fields = match table.get(&id) {
                    Some(_) if random.one_in(5) => None,
                    Some(old) if !random.one_in(8) => {
                        let mut new = old.clone();
                        for _ in 0..=random.below(2) {
                            let field = *random.pick(&KINDS);
                            match random.one_in(8) {
                                true => drop(new.remove(field)),
                                false => drop(new.insert(field.to_owned(), random.value(field))),
                            }
                        }
                        Some(new)
                    }
                    _ => Some(random.record()),
                };
                match &fields {
                    Some(fields) => drop(table.insert(id.clone(), fields.clone())),
                    None => drop(table.remove(&id)),
                }
                batch.push((id, fields));
            }
            collection.apply(batch.iter().map(|(id, fields)| (id, fields.as_ref())));

            assert_eq!(collection.len(), table.len());
            for view in &views {
                let spec = || format!("seed {seed}, step {step}: {:?}", collection.view(*view).unwrap().spec());
                check(&collection, &table, *view, &spec);
            }
        }
    }
}

fn deals() -> Table {
    let deal = |stage: &str, amount: f64| {
        fields([("stage", text(stage)), ("amount", EntityValue::Float(amount))])
    };
    Table::from([
        ("a".into(), deal("lead", 1.0)),
        ("b".into(), deal("won", 2.0)),
        ("c".into(), deal("lead", 3.0)),
    ])
}

#[test]
fn a_view_changes_only_if_something_it_uses_does() {
    let mut table = deals();
    let mut collection = collection(&table, Environment::default());
    let by_stage = collection
        .open(ViewSpec { groups: vec![Group::new("stage")], ..ViewSpec::default() }, &table)
        .unwrap();
    let revision = |collection: &Collection| collection.view(by_stage).unwrap().revision();
    let before = revision(&collection);

    let a = EntityId::from("a");
    table.get_mut(&a).unwrap().insert("amount".into(), EntityValue::Float(9.0));
    collection.apply([(&a, table.get(&a))]);
    assert_eq!(revision(&collection), before, "the view does not use the amount");
    collection.apply([(&a, table.get(&a))]);
    collection.apply([(&EntityId::from("never"), None)]);
    collection.apply([]);
    assert_eq!(revision(&collection), before, "nothing changed");

    table.get_mut(&a).unwrap().insert("stage".into(), text("won"));
    collection.apply([(&a, table.get(&a))]);
    assert!(revision(&collection) > before);
}

#[test]
fn a_record_that_comes_and_goes_in_one_batch_was_never_there() {
    let table = deals();
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(ViewSpec::default(), &table).unwrap();
    let revision = collection.view(view).unwrap().revision();
    let (x, new) = (EntityId::from("x"), fields([("stage", text("won"))]));
    collection.apply([(&x, Some(&new)), (&x, None)]);
    assert!(!collection.contains(&x));
    assert_eq!(collection.view(view).unwrap().revision(), revision);
    collection.apply([(&x, None), (&x, Some(&new))]);
    assert_eq!(collection.view(view).unwrap().root().len(), 4);
}

#[test]
fn every_option_has_its_group_and_empty_groups_are_not_divided() {
    let mut table = deals();
    let mut collection = collection(&table, Environment::default());
    let groups = vec![Group::new("stage"), Group::new("done")];
    let view = collection.open(ViewSpec { groups, ..ViewSpec::default() }, &table).unwrap();
    let shape = |collection: &Collection| -> Vec<(usize, usize)> {
        let root = collection.view(view).unwrap().root();
        root.groups().map(|stage| (stage.len(), stage.groups().len())).collect()
    };
    assert_eq!(shape(&collection), [(2, 2), (0, 0), (0, 0), (1, 2), (0, 0)]);
    let b = EntityId::from("b");
    table.remove(&b);
    collection.apply([(&b, None)]);
    assert_eq!(shape(&collection), [(2, 2), (0, 0), (0, 0), (0, 0), (0, 0)]);
}

#[test]
fn a_record_in_two_groups_counts_once_in_the_whole() {
    let tagged = fields([
        ("tags", EntityValue::List(vec![text("hot"), text("big")])),
        ("amount", EntityValue::Float(10.0)),
    ]);
    let table = Table::from([("a".into(), tagged)]);
    let mut collection = collection(&table, Environment::default());
    let spec = ViewSpec {
        groups: vec![Group::new("tags")],
        totals: vec![Total::of(Aggregate::Sum, "amount")],
        ..ViewSpec::default()
    };
    let view = collection.open(spec, &table).unwrap();
    let root = collection.view(view).unwrap().root();
    assert_eq!((root.len(), root.total(0)), (1, Some(10.0)));
    let filled: Vec<_> = root.groups().filter(|group| !group.is_empty()).collect();
    assert_eq!(filled.len(), 2);
    assert!(filled.iter().all(|group| group.total(0) == Some(10.0)));
}

#[test]
fn a_total_is_exact_after_a_large_value_came_and_went() {
    let amount = |amount: f64| fields([("amount", EntityValue::Float(amount))]);
    let table = Table::from([("a".into(), amount(0.1)), ("b".into(), amount(0.2))]);
    let mut collection = collection(&table, Environment::default());
    let totals = vec![Total::of(Aggregate::Sum, "amount"), Total::of(Aggregate::Max, "amount")];
    let view = collection.open(ViewSpec { totals, ..ViewSpec::default() }, &table).unwrap();
    let huge = EntityId::from("huge");
    collection.apply([(&huge, Some(&amount(1e300)))]);
    assert_eq!(collection.view(view).unwrap().root().total(1), Some(1e300));
    collection.apply([(&huge, None)]);
    let root = collection.view(view).unwrap().root();
    assert_eq!((root.total(0), root.total(1)), (Some(0.1 + 0.2), Some(0.2)));
    assert_eq!(root.total(2), None);
}

#[test]
fn only_views_that_ask_for_today_change_at_midnight() {
    let day = 86_400_000;
    let due = |day| fields([("due", EntityValue::Int(day))]);
    let table = Table::from([("a".into(), due(10)), ("b".into(), due(11))]);
    let at = |now_ms| Environment { now_ms, ..Environment::default() };
    let mut collection = collection(&table, at(10 * day));
    let due_today = ViewSpec {
        filter: Some(field("due").equals(Formula::Today)),
        ..ViewSpec::default()
    };
    let today = collection.open(due_today, &table).unwrap();
    let all = collection.open(ViewSpec::default(), &table).unwrap();
    let seen = |collection: &Collection| {
        let (today, all) = (collection.view(today).unwrap(), collection.view(all).unwrap());
        (today.root().record(0).unwrap().as_str().to_owned(), today.revision(), all.revision())
    };
    let before = seen(&collection);
    assert_eq!(before.0, "a");
    collection.set_environment(at(11 * day - 1));
    assert_eq!(seen(&collection), before);
    collection.set_environment(at(11 * day));
    let after = seen(&collection);
    assert_eq!(after.0, "b");
    assert!(after.1 > before.1);
    assert_eq!(after.2, before.2);
}

#[test]
fn a_view_that_does_not_fit_is_refused() {
    let table = deals();
    let mut collection = collection(&table, Environment::default());
    let mut refuse = |spec: ViewSpec| collection.open(spec, &table).unwrap_err();
    let none = ViewSpec::default;

    let sort = vec![Sort::ascending("nope")];
    assert_eq!(refuse(ViewSpec { sort, ..none() }), ViewError::UnknownField("nope".into()));
    let filter = Some(field("nope").empty());
    let unknown = FormulaError::UnknownField("nope".into());
    assert_eq!(refuse(ViewSpec { filter, ..none() }), ViewError::Filter(unknown));
    let filter = Some(field("amount"));
    assert!(matches!(
        refuse(ViewSpec { filter, ..none() }),
        ViewError::Filter(FormulaError::NotACondition(_))
    ));

    let ranges = |size, start| GroupBy::Range { start, size };
    for group in [
        Group::by("title", GroupBy::Month),
        Group::by("due", GroupBy::Initial),
        Group::by("amount", ranges(0.0, 0.0)),
        Group::by("amount", ranges(-1.0, 0.0)),
        Group::by("amount", ranges(1.0, f64::NAN)),
        Group::by("due", ranges(1.0, 0.0)),
    ] {
        let id = group.field.clone();
        assert_eq!(refuse(ViewSpec { groups: vec![group], ..none() }), ViewError::Group(id));
    }
    for total in [
        Total::of(Aggregate::Sum, "due"),
        Total::of(Aggregate::Average, "title"),
        Total::of(Aggregate::Max, "stage"),
        Total { field: None, aggregate: Aggregate::Sum },
        // Records are counted, whatever is in them. `Filled` counts values.
        Total::of(Aggregate::Count, "amount"),
    ] {
        let refused = ViewError::Total(total.field.clone(), total.aggregate);
        assert_eq!(refuse(ViewSpec { totals: vec![total], ..none() }), refused);
    }
    // What was refused leaves nothing behind.
    assert!(collection.open(ViewSpec::default(), &table).is_ok());
}

#[test]
fn a_closed_view_does_not_come_back_under_its_id() {
    let table = deals();
    let mut collection = collection(&table, Environment::default());
    let first = collection.open(ViewSpec::default(), &table).unwrap();
    collection.close(first);
    collection.close(first);
    let second = collection.open(ViewSpec::default(), &table).unwrap();
    assert_ne!(first, second);
    assert!(collection.view(first).is_none());
}

#[test]
fn a_comparison_is_the_same_from_both_sides_where_it_makes_sense() {
    let table = deals();
    let mut collection = collection(&table, Environment::default());
    let equals = |a: Formula, b: Formula| ViewSpec {
        filter: Some(Formula::Compare(Comparison::Equal, Box::new(a), Box::new(b))),
        ..ViewSpec::default()
    };
    let one = collection.open(equals(field("stage"), "lead".into()), &table).unwrap();
    let other = collection.open(equals("lead".into(), field("stage")), &table).unwrap();
    let ids = |view| -> Vec<EntityId> {
        collection.view(view).unwrap().root().records().cloned().collect()
    };
    assert_eq!(ids(one), ["a".into(), "c".into()]);
    assert_eq!(ids(one), ids(other));
}

/// Lists are sorted by numbers that stand for the values once there are more than a few records.
#[test]
fn many_records_are_shown_as_few_are() {
    for seed in 0..60 {
        let mut random = Random::new(seed);
        let mut table: Table =
            (0..300).map(|at| (EntityId(format!("r{at}")), random.record())).collect();
        let mut collection = collection(&table, random.environment());
        let views: Vec<ViewId> =
            (0..3).map(|_| collection.open(random.view(), &table).unwrap()).collect();
        for step in 0..2 {
            for view in &views {
                let spec = || format!("seed {seed}, step {step}: {:?}", collection.view(*view).unwrap().spec());
                check(&collection, &table, *view, &spec);
            }
            // Enough to be sorted before they are put between the others.
            for at in 0..150 {
                table.insert(EntityId(format!("r{}", at * 3)), random.record());
            }
            collection.apply(table.iter().map(|(id, fields)| (id, Some(fields))));
        }
    }
}

#[test]
fn a_schema_can_have_many_fields_and_no_order_by_hand() {
    let mut wide: Vec<Field> =
        (0..70).map(|at| Field::new(format!("extra {at}"), FieldType::Text)).collect();
    wide.extend(schema().fields().iter().map(|field| match field.kind {
        FieldType::Rank => Field::new(&field.id, FieldType::Text),
        _ => field.clone(),
    }));
    let wide = Schema::new("deals", wide).unwrap();
    for seed in 0..60 {
        let mut random = Random::new(seed);
        let mut table: Table = (0..20).map(|_| (random.id(), random.record())).collect();
        let mut collection = collection_of(wide.clone(), &table, random.environment());
        let view = collection.open(random.view(), &table).unwrap();
        for step in 0..10 {
            let (id, record) = (random.id(), random.record());
            collection.apply([(&id, Some(&record))]);
            table.insert(id, record);
            let spec = || format!("seed {seed}, step {step}: {:?}", collection.view(view).unwrap().spec());
            check(&collection, &table, view, &spec);
            assert!(collection.view(view).is_some_and(|view| !view.is_ordered_by_hand()));
        }
    }
}

#[test]
fn every_number_is_in_the_range_it_is_shown_in() {
    let numbers = (-300..300).map(|at| f64::from(at) / 100.0);
    let far = [1e308, -1e308, f64::MAX, -f64::MAX, 5e-324, 1e16 + 2.0, 1e15 + 0.3, 9_007_199_254_740_993.0];
    let table: Table = numbers
        .chain(far)
        .enumerate()
        .map(|(at, number)| {
            (EntityId(format!("r{at:03}")), fields([("amount", EntityValue::Float(number))]))
        })
        .collect();
    let mut collection = collection(&table, Environment::default());
    let amount = |id: &EntityId| match table[id]["amount"] {
        EntityValue::Float(number) => number,
        _ => f64::NAN,
    };
    for (start, size) in [
        (0.0, 0.01), (1.0, 0.2), (0.0, 0.1), (0.0, 1.0 / 3.0), (-5.0, 0.7), (0.3, 0.05), (1e15, 0.5), (0.0, 1e-10),
        (1e308, 1.0), (0.0, 1e308), (1e16, 1e-3), (0.0, f64::MAX), (1e300, 1e290), (0.0, 5e-324),
    ] {
        let groups = vec![Group::by("amount", GroupBy::Range { start, size })];
        let view = collection.open(ViewSpec { groups, ..ViewSpec::default() }, &table).unwrap();
        let root = collection.view(view).unwrap().root();
        let mut seen = 0;
        let mut last = f64::NEG_INFINITY;
        for group in root.groups() {
            let EntityValue::Float(first) = group.value() else {
                panic!("{:?}", group.value());
            };
            assert!(first.is_finite() && first > last, "{start} {size}: {last} {first}");
            assert_eq!(root.group(&group.value()).map(|found| found.len()), Some(group.len()));
            for id in group.records() {
                let number = amount(id);
                assert!(last < number && first <= number, "{start} {size}: {number} in {first}");
                // Dropping it where it is changes nothing.
                let moved = [Moved { record: id.clone(), from: vec![group.value()] }];
                let changes = collection.place(view, &moved, place_at(&[group.value()], Some(id)));
                assert_eq!(changes, Ok(Vec::new()), "{start} {size}: {number} in {first}");
                seen += 1;
            }
            last = group.records().map(amount).fold(first, f64::max);
        }
        assert_eq!(seen, table.len());
        collection.close(view);
    }
    // Every cent has its own range, although 35 * 0.01 is a little above 0.35 and 0.59 / 0.01 a little below 59.
    let cents = vec![Group::by("amount", GroupBy::Range { start: 0.0, size: 0.01 })];
    let view = collection.open(ViewSpec { groups: cents, ..ViewSpec::default() }, &table).unwrap();
    let root = collection.view(view).unwrap().root();
    for cent in 1..300 {
        let start = f64::from(cent) / 100.0;
        let group = root.group(&EntityValue::Float(start)).unwrap();
        assert_eq!(group.records().map(amount).collect::<Vec<_>>(), [start]);
    }
}

#[test]
fn an_average_is_never_larger_than_all_values() {
    let amount = |amount: f64| fields([("amount", EntityValue::Float(amount))]);
    let totals = vec![Total::of(Aggregate::Average, "amount")];
    for (values, average) in [
        (vec![f64::MAX; 2], f64::MAX),
        (vec![-f64::MAX; 3], -f64::MAX),
        (vec![f64::MAX; 7], f64::MAX),
        (vec![f64::MAX, f64::MAX, 0.0, 0.0], f64::MAX / 2.0),
        (vec![1.0, 2.0], 1.5),
    ] {
        let table: Table =
            values.iter().enumerate().map(|(at, value)| (EntityId(at.to_string()), amount(*value))).collect();
        let mut collection = collection(&table, Environment::default());
        let view = collection.open(ViewSpec { totals: totals.clone(), ..ViewSpec::default() }, &table).unwrap();
        assert_eq!(collection.view(view).unwrap().root().total(0), Some(average), "{values:?}");
    }
}
