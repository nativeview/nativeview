//! Records trade places with the ones next to them, and go to an outer group without leaving their inner ones.

use nativeview_collection::{Changes, Collection, Environment, Group, Moved, Place, PlaceError, Sort, ViewId, ViewSpec};
use nativeview_query::{EntityId, EntityValue, apply_field_patch};

use crate::random::Random;
use crate::{Table, collection, fields, place_at, text};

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

fn moved(records: &[EntityId], from: &[EntityValue]) -> Vec<Moved> {
    records.iter().map(|id| Moved { record: id.clone(), from: from.to_vec() }).collect()
}

/// Deals with an id, a stage and an owner's tag, in the order of their ids.
fn deals(deals: &[(&str, &str, &str)]) -> Table {
    let deal = |stage: &str, tag: &str| {
        fields([("stage", text(stage)), ("tags", EntityValue::List(vec![text(tag)]))])
    };
    deals.iter().map(|(id, stage, tag)| (EntityId::from(*id), deal(stage, tag))).collect()
}

fn by(fields: &[&str]) -> ViewSpec {
    ViewSpec { groups: fields.iter().map(|field| Group::new(*field)).collect(), ..ViewSpec::default() }
}

/// What a list looks like after its records from `first` to `last` have traded places with the one next to them.
fn traded(mut list: Vec<EntityId>, first: usize, last: usize, up: bool) -> Vec<EntityId> {
    if up && first > 0 {
        list[first - 1..=last].rotate_left(1);
    } else if !up && last + 1 < list.len() {
        list[first..=last + 1].rotate_right(1);
    }
    list
}

#[test]
fn records_trade_places_with_the_one_next_to_them() {
    let (mut steps, mut stays) = (0, 0);
    for seed in 0..600 {
        let mut random = Random::new(seed);
        // Some have a place in the order that people set, and some have none yet.
        let mut table: Table = (0..random.below(12) + 1).map(|_| (random.id(), random.record())).collect();
        let mut collection = collection(&table, Environment::default());
        let spec = if random.one_in(2) { by(&["stage"]) } else { by(&[]) };
        let view = collection.open(spec, &table).unwrap();
        for _ in 0..6 {
            let paths: Vec<Vec<EntityValue>> = match collection.view(view).unwrap().spec().groups.len() {
                0 => vec![Vec::new()],
                _ => collection.view(view).unwrap().root().groups().map(|group| vec![group.value()]).collect(),
            };
            let path = random.pick(&paths).clone();
            let before = shown(&collection, view, &path);
            if before.is_empty() {
                continue;
            }
            let first = random.below(before.len());
            let last = first + random.below(before.len() - first);
            let up = random.one_in(2);
            // The caller can name them in any order.
            let mut records = before[first..=last].to_vec();
            if random.one_in(2) {
                records.reverse();
            }
            let others = |collection: &Collection| -> Vec<Vec<EntityId>> {
                paths.iter().filter(|other| **other != path).map(|other| shown(collection, view, other)).collect()
            };
            let untouched = others(&collection);
            let changes = collection.step(view, &moved(&records, &path), up).unwrap();
            let expected = traded(before.clone(), first, last, up);
            if expected == before { stays += 1 } else { steps += 1 }
            assert_eq!(changes.is_empty(), expected == before, "seed {seed}: {changes:?}");
            write(&mut table, &mut collection, &changes);
            assert_eq!(shown(&collection, view, &path), expected, "seed {seed}: {first} to {last}, up: {up}");
            assert_eq!(others(&collection), untouched, "seed {seed}");
        }
    }
    assert!(steps > 500 && stays > 200, "{steps} {stays}");
}

#[test]
fn records_with_a_gap_between_them_come_together() {
    let mut table = deals(&[("a", "lead", "hot"), ("b", "lead", "hot"), ("c", "lead", "hot"), ("d", "lead", "hot")]);
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(by(&[]), &table).unwrap();
    let records = ["d".into(), "b".into()];
    let changes = collection.step(view, &moved(&records, &[]), true).unwrap();
    write(&mut table, &mut collection, &changes);
    assert_eq!(shown(&collection, view, &[]), ["b", "d", "a", "c"].map(EntityId::from));
    let changes = collection.step(view, &moved(&records, &[]), false).unwrap();
    write(&mut table, &mut collection, &changes);
    assert_eq!(shown(&collection, view, &[]), ["a", "b", "d", "c"].map(EntityId::from));
}

#[test]
fn records_below_another_one_step_among_themselves() {
    let mut table = deals(&[("a", "lead", "hot"), ("b", "lead", "hot"), ("c", "lead", "hot"), ("d", "lead", "hot")]);
    for below in ["b", "c"] {
        table.get_mut(below).unwrap().insert("above".to_owned(), crate::reference("a"));
    }
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(ViewSpec { nest: Some("above".to_owned()), ..by(&[]) }, &table).unwrap();
    let mut step = |record: &str, up| {
        let changes = collection.step(view, &moved(&[record.into()], &[]), up).unwrap();
        write(&mut table, &mut collection, &changes);
        shown(&collection, view, &[]).iter().map(|id| id.as_str().to_owned()).collect::<String>()
    };
    assert_eq!(step("c", true), "acbd");
    assert_eq!(step("c", true), "acbd", "it does not leave the one it is below");
    assert_eq!(step("b", false), "acbd");
    assert_eq!(step("a", false), "dacb", "what is below a record goes with it");
    assert_eq!(step("d", true), "dacb");
}

#[test]
fn only_an_order_that_people_set_has_steps() {
    let table = deals(&[("a", "lead", "hot"), ("b", "lead", "hot")]);
    let mut collection = collection(&table, Environment::default());
    let sorted = collection.open(ViewSpec { sort: vec![Sort::ascending("title")], ..by(&[]) }, &table).unwrap();
    assert_eq!(collection.step(sorted, &moved(&["b".into()], &[]), true), Ok(Vec::new()));
    let by_hand = collection.open(by(&[]), &table).unwrap();
    assert_eq!(collection.step(by_hand, &[], true), Ok(Vec::new()));
    let gone = collection.step(by_hand, &moved(&["z".into()], &[]), true);
    assert_eq!(gone, Err(PlaceError::NoRecord("z".into())));
    collection.close(by_hand);
    assert_eq!(collection.step(by_hand, &moved(&["b".into()], &[]), true), Err(PlaceError::NoView));
}

#[test]
fn a_record_that_goes_to_an_outer_group_stays_in_its_inner_one() {
    let mut table = deals(&[
        ("a", "lead", "hot"),
        ("b", "lead", "big"),
        ("c", "lead", "hot"),
        ("d", "won", "big"),
        ("e", "won", "old"),
    ]);
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(by(&["stage", "tags"]), &table).unwrap();
    let all = [("a", "hot"), ("b", "big"), ("c", "hot")];
    let all: Vec<Moved> =
        all.iter().map(|(id, tag)| Moved { record: (*id).into(), from: vec![text("lead"), text(tag)] }).collect();
    let changes = collection.place(view, &all, place_at(&[text("won")], None)).unwrap();
    write(&mut table, &mut collection, &changes);
    let tagged = |tag: &str| shown(&collection, view, &[text("won"), text(tag)]);
    assert_eq!(tagged("hot"), ["a", "c"].map(EntityId::from));
    assert_eq!(tagged("big"), ["d", "b"].map(EntityId::from));
    assert_eq!(tagged("old"), ["e"].map(EntityId::from));
    assert_eq!(shown(&collection, view, &[text("lead")]), Vec::<EntityId>::new());
    // Without any group, nothing moves.
    let still = [Moved { record: "d".into(), from: vec![text("won"), text("big")] }];
    let nowhere = Place::default();
    assert!(collection.place(view, &still, nowhere).unwrap().iter().all(|(_, patch)| {
        patch.keys().all(|field| field == "place")
    }));
    // Nobody knows the inner group of a record that comes from nowhere.
    let lost = [Moved { record: "d".into(), from: Vec::new() }];
    assert_eq!(collection.place(view, &lost, place_at(&[text("lead")], None)), Err(PlaceError::NoGroup));
}

#[test]
fn records_from_several_groups_stay_together_below_another_one() {
    let mut table = deals(&[("a", "lead", "hot"), ("b", "won", "hot"), ("c", "lead", "hot"), ("d", "won", "hot")]);
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(ViewSpec { nest: Some("above".to_owned()), ..by(&["stage"]) }, &table).unwrap();
    let from = |id: &str, stage: &str| Moved { record: id.into(), from: vec![text(stage)] };
    let above = EntityId::from("d");
    let to = Place { below: Some(&above), ..Place::default() };
    let changes = collection.place(view, &[from("a", "lead"), from("b", "won"), from("c", "lead")], to).unwrap();
    write(&mut table, &mut collection, &changes);
    assert_eq!(shown(&collection, view, &[text("won")]), ["d", "a", "b", "c"].map(EntityId::from));
    assert_eq!(table["a"].get("stage"), Some(&text("lead")), "a group means nothing below a record");
}
