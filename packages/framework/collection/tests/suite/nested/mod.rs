//! Records below others: what stands where, how it gets there, and what that means for groups, totals and lines.

mod placing;

use nativeview_collection::{
    Aggregate, Collection, Environment, Field, FieldType, Group, Line, Moved, Outline, Place, PlaceError, Schema, Sort,
    Total, ViewError, ViewId, ViewSpec, field,
};
use nativeview_query::{EntityId, EntityValue, FieldMap};

use crate::random::Random;
use crate::{Table, collection, collection_of, fields, reference, text};

/// Records by id, each with the one it refers to, or an empty text.
fn table(records: &[(&str, &str)]) -> Table {
    let record = |above: &str| if above.is_empty() { FieldMap::new() } else { fields([("above", reference(above))]) };
    records.iter().map(|(id, above)| (EntityId::from(*id), record(above))).collect()
}

fn nested() -> ViewSpec {
    ViewSpec { nest: Some("above".to_owned()), sort: vec![Sort::ascending("title")], ..ViewSpec::default() }
}

fn by_stage() -> ViewSpec {
    ViewSpec { groups: vec![Group { hide_empty: true, ..Group::new("stage") }], ..nested() }
}

/// The lines, for example `[lead 2] a -b --c?`: a dash for each record it is under, and `?` if it does not count.
fn lines(collection: &Collection, view: ViewId, outline: &mut Outline) -> String {
    let view = collection.view(view).unwrap();
    outline.update(view);
    let line = |at| match outline.line(view, at).unwrap() {
        Line::Heading { group, .. } => format!("[{} {}]", group.value().as_str().unwrap_or("none"), group.len()),
        Line::Record { id, depth, is_match, .. } => {
            format!("{}{}{}", "-".repeat(depth), id.as_str(), if is_match { "" } else { "?" })
        }
    };
    (0..outline.len()).map(line).collect::<Vec<_>>().join(" ")
}

fn drawn(collection: &Collection, view: ViewId) -> String {
    lines(collection, view, &mut Outline::default())
}

fn put(table: &mut Table, id: &str, field: &str, value: EntityValue) {
    table.entry(id.into()).or_default().insert(field.to_owned(), value);
}

fn change(table: &mut Table, collection: &mut Collection, id: &str, field: &str, value: EntityValue) {
    put(table, id, field, value);
    collection.apply([(&id.into(), table.get(id))]);
}

fn remove(table: &mut Table, collection: &mut Collection, id: &str) {
    let id = EntityId::from(id);
    table.remove(&id);
    collection.apply([(&id, None)]);
}

fn moved<const N: usize>(ids: [&str; N]) -> Vec<Moved> {
    ids.map(|id| Moved { record: id.into(), from: Vec::new() }).into()
}

fn under(id: &EntityId) -> Place<'_> {
    Place { below: Some(id), ..Place::default() }
}

#[test]
fn a_record_stands_below_the_one_it_refers_to() {
    let mut table = table(&[("a", "c"), ("b", ""), ("c", ""), ("d", "a"), ("e", "c")]);
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(nested(), &table).unwrap();
    assert_eq!(drawn(&collection, view), "b c -a --d -e");
    assert_eq!(collection.view(view).unwrap().root().len(), 5);
    // A record goes with everything below it.
    change(&mut table, &mut collection, "a", "above", reference("b"));
    assert_eq!(drawn(&collection, view), "b -a --d c -e");
    change(&mut table, &mut collection, "a", "above", EntityValue::Null);
    assert_eq!(drawn(&collection, view), "a -d b c -e");
    // The order is one among those beside each other.
    for (id, title) in [("e", "1"), ("d", "2"), ("c", "3"), ("b", "4"), ("a", "5")] {
        change(&mut table, &mut collection, id, "title", text(title));
    }
    assert_eq!(drawn(&collection, view), "c -e b a -d");
    let shown = collection.view(view).unwrap();
    assert_eq!((shown.above(&"d".into()), shown.above(&"a".into())), (Some(&"a".into()), None));
    assert_eq!(shown.above(&"never".into()), None);
    assert_eq!(shown.root().position(&"b".into()), Some(2));
}

#[test]
fn a_record_waits_at_the_top_for_the_one_above_it() {
    let mut table = table(&[("a", "z"), ("b", "a"), ("c", "z")]);
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(nested(), &table).unwrap();
    assert_eq!(drawn(&collection, view), "a -b c");
    change(&mut table, &mut collection, "z", "title", text("last"));
    assert_eq!(drawn(&collection, view), "z -a --b -c");
    // And goes there again when that is deleted.
    remove(&mut table, &mut collection, "z");
    assert_eq!(drawn(&collection, view), "a -b c");
    // A new record in the same row is another one.
    change(&mut table, &mut collection, "y", "title", text("new"));
    assert_eq!(drawn(&collection, view), "y a -b c");
    // All at once: the one above goes, another comes, and the one below refers to that.
    table.remove("y");
    table.insert("x".into(), FieldMap::new());
    table.insert("a".into(), fields([("above", reference("x"))]));
    let ids = ["y", "x", "a"].map(EntityId::from);
    collection.apply(ids.iter().map(|id| (id, table.get(id))));
    assert_eq!(drawn(&collection, view), "c x -a --b");
    // Something that came and went before anybody saw it leaves nothing.
    let (w, v) = (EntityId::from("w"), EntityId::from("v"));
    let below_w = fields([("above", reference("w"))]);
    collection.apply([(&w, Some(&FieldMap::new())), (&v, Some(&below_w)), (&w, None)]);
    assert_eq!(drawn(&collection, view), "c v x -a --b");
}

#[test]
fn a_circle_is_cut_at_the_same_place_for_everybody() {
    let drawn_in = |records: &[(&str, &str)]| {
        let table = table(records);
        let mut all = collection(&table, Environment::default());
        let view = all.open(nested(), &table).unwrap();
        let shown = drawn(&all, view);
        // The same if they come one by one, in the other direction.
        let mut slow = collection(&Table::new(), Environment::default());
        let view = slow.open(nested(), &Table::new()).unwrap();
        for (id, record) in table.iter().rev() {
            slow.apply([(id, Some(record))]);
        }
        assert_eq!(drawn(&slow, view), shown);
        shown
    };
    assert_eq!(drawn_in(&[("a", "a"), ("b", "a")]), "a -b");
    assert_eq!(drawn_in(&[("b", "c"), ("c", "b"), ("a", "c")]), "b -c --a");
    assert_eq!(drawn_in(&[("b", "d"), ("c", "b"), ("d", "c"), ("e", "d"), ("a", "e")]), "b -c --d ---e ----a");
    // Two circles, and what hangs on them.
    assert_eq!(drawn_in(&[("a", "b"), ("b", "a"), ("c", "d"), ("d", "c"), ("e", "b")]), "a -b --e c -d");
}

#[test]
fn a_circle_opens_and_closes() {
    let mut table = table(&[("a", ""), ("b", "a"), ("c", "b"), ("d", "c"), ("e", "")]);
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(nested(), &table).unwrap();
    let mut refer = |collection: &mut Collection, id: &str, above: &str| {
        change(&mut table, collection, id, "above", reference(above));
        drawn(collection, view)
    };
    assert_eq!(refer(&mut collection, "a", "d"), "a -b --c ---d e");
    // The one at the cut leaves, and others in the middle.
    assert_eq!(refer(&mut collection, "a", "e"), "e -a --b ---c ----d");
    assert_eq!(refer(&mut collection, "a", "c"), "a -b --c ---d e");
    assert_eq!(refer(&mut collection, "b", "e"), "e -b --c ---a ---d");
    assert_eq!(refer(&mut collection, "b", "d"), "b -c --a --d e");
    assert_eq!(refer(&mut collection, "c", "a"), "a -c --d ---b e");
    // `a` and `c` refer to each other now. A larger circle takes the place of the smaller one.
    assert_eq!(refer(&mut collection, "a", "b"), "a -c --d ---b e");
    // Somebody deletes a record in the middle.
    remove(&mut table, &mut collection, "d");
    assert_eq!(drawn(&collection, view), "b -a --c e");
}

#[test]
fn two_people_can_close_a_circle_together() {
    // One puts `a` below `b`, the other `b` below `a`. Whoever hears of what first, both see the same.
    for order in [["a", "b"], ["b", "a"]] {
        let mut table = table(&[("a", ""), ("b", ""), ("c", "b")]);
        let mut collection = collection(&table, Environment::default());
        let view = collection.open(nested(), &table).unwrap();
        for id in order {
            let other = if id == "a" { "b" } else { "a" };
            change(&mut table, &mut collection, id, "above", reference(other));
        }
        assert_eq!(drawn(&collection, view), "a -b --c");
    }
}

#[test]
fn what_is_above_a_match_is_shown_but_does_not_count() {
    let mut table = table(&[("a", ""), ("b", "a"), ("c", "b"), ("d", "a"), ("e", ""), ("f", "c")]);
    for (at, record) in table.values_mut().enumerate() {
        record.insert("amount".to_owned(), EntityValue::Float(10.0 * (at + 1) as f64));
    }
    let mut collection = collection(&table, Environment::default());
    let spec = ViewSpec {
        filter: Some(field("done")),
        totals: vec![Total::count(), Total::of(Aggregate::Sum, "amount"), Total::of(Aggregate::Max, "amount")],
        ..nested()
    };
    let view = collection.open(spec, &table).unwrap();
    let totals = |collection: &Collection| {
        let root = collection.view(view).unwrap().root();
        assert_eq!(root.total(0), Some(root.len() as f64));
        (root.len(), root.records().len(), root.total(1), root.total(2))
    };
    assert_eq!((drawn(&collection, view).as_str(), totals(&collection)), ("", (0, 0, None, None)));
    let mut check = |collection: &mut Collection, id: &str, done: bool| {
        change(&mut table, collection, id, "done", EntityValue::Bool(done));
        drawn(collection, view)
    };
    assert_eq!(check(&mut collection, "c", true), "a? -b? --c");
    assert_eq!(totals(&collection), (1, 3, Some(30.0), Some(30.0)));
    let shown = collection.view(view).unwrap();
    assert!(shown.is_match(&"c".into()) && !shown.is_match(&"b".into()) && !shown.is_match(&"never".into()));
    // Nothing of what is below a match is shown because of that.
    assert_eq!(check(&mut collection, "a", true), "a -b? --c");
    assert_eq!(totals(&collection), (2, 3, Some(40.0), Some(30.0)));
    assert_eq!(check(&mut collection, "f", true), "a -b? --c ---f");
    assert_eq!(check(&mut collection, "c", false), "a -b? --c? ---f");
    assert_eq!(totals(&collection), (2, 4, Some(70.0), Some(60.0)));
    assert_eq!(check(&mut collection, "f", false), "a");
    assert_eq!(totals(&collection), (1, 1, Some(10.0), Some(10.0)));
    assert_eq!(check(&mut collection, "a", false), "");
}

#[test]
fn a_record_that_does_not_count_goes_with_the_last_match_below_it() {
    let mut table = table(&[("a", ""), ("b", "a"), ("c", "b"), ("d", "")]);
    put(&mut table, "c", "done", EntityValue::Bool(true));
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(ViewSpec { filter: Some(field("done")), ..nested() }, &table).unwrap();
    assert_eq!(drawn(&collection, view), "a? -b? --c");
    change(&mut table, &mut collection, "c", "above", reference("d"));
    assert_eq!(drawn(&collection, view), "d? -c");
    // `b` moves while nobody sees it, and is where it belongs afterwards.
    change(&mut table, &mut collection, "b", "above", reference("d"));
    change(&mut table, &mut collection, "c", "above", reference("b"));
    assert_eq!(drawn(&collection, view), "d? -b? --c");
    // The match and what is above it go at once.
    let ids = ["c", "b"].map(EntityId::from);
    ids.iter().for_each(|id| drop(table.remove(id)));
    collection.apply(ids.iter().map(|id| (id, None)));
    assert_eq!(drawn(&collection, view), "");
}

#[test]
fn what_is_below_a_record_is_in_its_group() {
    let mut table = table(&[("a", ""), ("b", "a"), ("c", ""), ("d", "c")]);
    for (id, stage) in [("a", "lead"), ("b", "won"), ("c", "won")] {
        put(&mut table, id, "stage", text(stage));
    }
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(by_stage(), &table).unwrap();
    assert_eq!(drawn(&collection, view), "[lead 2] a -b [won 2] c -d");
    // The stage of `b` only matters at the top.
    change(&mut table, &mut collection, "b", "stage", text("offer"));
    assert_eq!(drawn(&collection, view), "[lead 2] a -b [won 2] c -d");
    change(&mut table, &mut collection, "b", "above", EntityValue::Null);
    assert_eq!(drawn(&collection, view), "[lead 1] a [offer 1] b [won 2] c -d");
    change(&mut table, &mut collection, "c", "stage", text("lead"));
    assert_eq!(drawn(&collection, view), "[lead 3] a c -d [offer 1] b");

    // A record in two groups has the same below it in both, and counts once in what contains them.
    let spec = ViewSpec { groups: vec![Group { hide_empty: true, ..Group::new("tags") }], ..nested() };
    let view = collection.open(spec, &table).unwrap();
    let tags = EntityValue::List(vec![text("hot"), text("big")]);
    change(&mut table, &mut collection, "c", "tags", tags);
    assert_eq!(drawn(&collection, view), "[hot 2] c -d [big 2] c -d [none 2] a b");
    assert_eq!(collection.view(view).unwrap().root().len(), 4);
    change(&mut table, &mut collection, "a", "above", reference("d"));
    assert_eq!(drawn(&collection, view), "[hot 3] c -d --a [big 3] c -d --a [none 1] b");
}

#[test]
fn only_one_reference_to_the_same_table_says_what_is_above() {
    let schema = Schema::new("tasks", vec![
        Field::new("title", FieldType::Text),
        Field::new("part_of", FieldType::reference("tasks")),
        Field::new("blocked_by", FieldType::references("tasks")),
        Field::new("owner", FieldType::reference("people")),
    ]);
    let mut tasks = collection_of(schema.unwrap(), &Table::new(), Environment::default());
    let mut open = |field: &str| {
        tasks.open(ViewSpec { nest: Some(field.to_owned()), ..ViewSpec::default() }, &Table::new()).map(drop)
    };
    assert_eq!(open("part_of"), Ok(()));
    assert_eq!(open("nope"), Err(ViewError::UnknownField("nope".to_owned())));
    for field in ["title", "blocked_by", "owner"] {
        let refused = open(field).unwrap_err();
        assert_eq!(refused, ViewError::Nest(field.to_owned()));
        assert_eq!(refused.to_string(), format!("`{field}` does not refer to one record of the same table"));
    }
}

#[test]
fn a_view_without_nesting_has_nothing_below_anything() {
    let table = table(&[("a", ""), ("b", "a")]);
    let mut collection = collection(&table, Environment::default());
    let filter = Some(field("above").empty());
    let view = collection.open(ViewSpec { nest: None, filter, ..nested() }, &table).unwrap();
    let shown = collection.view(view).unwrap();
    assert_eq!(shown.above(&"b".into()), None);
    assert!(shown.is_match(&"a".into()) && !shown.is_match(&"b".into()));
    let (a, b) = (EntityId::from("a"), [EntityId::from("b"), "b".into(), "never".into()]);
    assert_eq!(collection.with_below(view, &b), b[..1]);
    let refused = PlaceError::Flat;
    assert_eq!(collection.place(view, &moved(["b"]), under(&a)), Err(refused.clone()));
    assert_eq!(collection.fields_at(view, under(&a), 1).unwrap_err(), refused);
    assert_eq!(collection.indent(view, &moved(["b"])), Err(refused.clone()));
    assert_eq!(collection.outdent(view, &moved(["b"])), Err(refused.clone()));
    assert_eq!(refused.to_string(), "the view shows no records below others");
}

#[test]
fn a_closed_record_hides_what_is_below_it() {
    let mut table = table(&[("a", ""), ("b", "a"), ("c", "b"), ("d", "a"), ("e", ""), ("f", "e")]);
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(nested(), &table).unwrap();
    let mut outline = Outline::default();
    assert_eq!(lines(&collection, view, &mut outline), "a -b --c -d e -f");
    assert!(outline.set_record_open(&"b".into(), false) && !outline.set_record_open(&"b".into(), false));
    assert_eq!(lines(&collection, view, &mut outline), "a -b -d e -f");
    outline.set_record_open(&"a".into(), false);
    assert_eq!(lines(&collection, view, &mut outline), "a e -f");
    let find = |collection: &Collection, outline: &Outline, id: &str| {
        outline.find(collection.view(view).unwrap(), &id.into(), 0)
    };
    let found = ["a", "b", "c", "d", "e", "f"].map(|id| find(&collection, &outline, id));
    assert_eq!(found, [Some(0), None, None, None, Some(1), Some(2)]);
    // What is closed stays closed: also what is below something that is opened again, and what moves.
    outline.set_record_open(&"a".into(), true);
    assert_eq!(lines(&collection, view, &mut outline), "a -b -d e -f");
    change(&mut table, &mut collection, "b", "above", reference("f"));
    assert_eq!(lines(&collection, view, &mut outline), "a -d e -f --b");
    // One without anything below it is as if it was open.
    outline.set_record_open(&"d".into(), false);
    assert_eq!(lines(&collection, view, &mut outline), "a -d e -f --b");
    change(&mut table, &mut collection, "e", "above", reference("d"));
    assert_eq!(lines(&collection, view, &mut outline), "a -d");
    assert!(!outline.is_record_open(&"d".into()));
    outline.open_all();
    assert_eq!(lines(&collection, view, &mut outline), "a -d --e ---f ----b -----c");
}

/// Compares every line with a walk over the groups that leaves out what is below closed records.
fn check_lines(collection: &Collection, view: ViewId, outline: &Outline, closed: &[EntityId], context: &str) {
    let view = collection.view(view).unwrap();
    let (mut at, mut stands) = (0, 0);
    let mut groups = vec![view.root()];
    while let Some(group) = groups.pop() {
        if group.is_innermost() {
            let all: Vec<&EntityId> = group.records().collect();
            for (place, id) in all.iter().copied().enumerate() {
                let way: Vec<&EntityId> = std::iter::successors(view.above(id), |id| view.above(id)).collect();
                assert_eq!((group.record(place), group.position(id)), (Some(id), Some(place)), "{context}");
                if way.iter().any(|above| closed.contains(above)) {
                    continue;
                }
                let line = outline.line(view, at);
                let Some(Line::Record { id: found, at: stood, depth, children, is_open, is_match }) = line else {
                    panic!("no record at {at}: {context}");
                };
                let below = all.iter().filter(|other| view.above(other) == Some(id)).count();
                assert_eq!((found, stood, depth, children), (id, stands, way.len(), below), "{context}");
                assert_eq!((is_open, is_match), (!closed.contains(id), view.is_match(id)), "{context}");
                assert!(is_match || below > 0, "nobody asked for {id:?}: {context}");
                assert_eq!((outline.record(view, stands), outline.line_of(stands)), (Some(id), Some(at)), "{context}");
                assert_eq!(outline.find(view, id, stands), Some(stands), "{context}");
                (at, stands) = (at + 1, stands + 1);
            }
        } else {
            groups.extend(group.groups().rev());
        }
        if let Some(Line::Heading { group, .. }) = outline.line(view, at) {
            assert_eq!(groups.last().map(|group| group.value()), Some(group.value()), "{context}");
            at += 1;
        }
    }
    assert_eq!((outline.len(), outline.records()), (at, stands), "{context}");
    for at in 0..outline.len() {
        let is_above = |other: &usize| match (outline.line(view, *other).unwrap(), outline.line(view, at).unwrap()) {
            (Line::Heading { depth: other, .. }, Line::Heading { depth, .. }) => other < depth,
            (Line::Heading { .. }, Line::Record { depth, .. }) => depth == 0,
            (Line::Record { id: other, .. }, Line::Record { id, .. }) => view.above(id) == Some(other),
            (Line::Record { .. }, Line::Heading { .. }) => false,
        };
        assert_eq!(outline.above(view, at), (0..at).rev().find(is_above), "line {at}: {context}");
    }
    assert_eq!(outline.above(view, outline.len()), None);
}

#[test]
fn every_line_is_what_stands_there() {
    let mut hidden = 0;
    for seed in 0..500 {
        let mut random = Random::new(seed);
        let mut table: Table = (0..random.below(40)).map(|_| (random.id(), random.record())).collect();
        let mut collection = collection(&table, random.environment());
        let spec = ViewSpec { nest: Some("above".to_owned()), ..random.view() };
        let view = collection.open(spec.clone(), &table).unwrap();
        let mut outline = Outline::default();
        let mut closed: Vec<EntityId> = Vec::new();
        for step in 0..8 {
            outline.update(collection.view(view).unwrap());
            let context = format!("seed {seed}, step {step}: {spec:?} {closed:?}");
            check_lines(&collection, view, &outline, &closed, &context);
            hidden += usize::from(!closed.is_empty() && !outline.is_empty());
            let id = random.id();
            let open = closed.contains(&id);
            assert!(outline.set_record_open(&id, open));
            if open { closed.retain(|other| *other != id) } else { closed.push(id) }
            let (id, record) = (random.id(), random.record());
            collection.apply([(&id, Some(&record))]);
            table.insert(id, record);
        }
    }
    assert!(hidden > 1_000, "{hidden}");
}

#[test]
fn a_very_deep_view_is_as_quick_as_others() {
    // Each record is below the one before it, as if the field said what comes after what.
    let count = 30_000;
    let id = |at: usize| EntityId(format!("r{at:06}"));
    let above = |at: usize| if at == 0 { FieldMap::new() } else { fields([("above", EntityValue::Ref(id(at - 1)))]) };
    let mut table: Table = (0..count).map(|at| (id(at), above(at))).collect();
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(nested(), &table).unwrap();
    let last = |collection: &Collection| collection.view(view).unwrap().root().position(&id(count - 1));
    assert_eq!(last(&collection), Some(count - 1));
    // Half of it moves, the last one changes, a circle closes and opens.
    let middle = count / 2;
    let edits = [
        (middle, EntityValue::Null),
        (middle, EntityValue::Ref(id(0))),
        (0, EntityValue::Ref(id(count - 1))),
        (0, EntityValue::Null),
    ];
    for (at, value) in edits {
        table.get_mut(&id(at)).unwrap().insert("above".to_owned(), value);
        collection.apply([(&id(at), table.get(&id(at)))]);
        assert_eq!(collection.view(view).unwrap().root().len(), count);
    }
    table.get_mut(&id(count - 1)).unwrap().insert("title".to_owned(), text("last"));
    collection.apply([(&id(count - 1), table.get(&id(count - 1)))]);
    assert_eq!(collection.with_below(view, &[id(0)]).len(), count);
    let mut outline = Outline::default();
    outline.set_record_open(&id(middle), false);
    outline.update(collection.view(view).unwrap());
    assert_eq!(outline.len(), middle + 1);
}
