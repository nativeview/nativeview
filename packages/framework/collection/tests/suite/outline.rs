//! The lines of a view are its groups and records, from top to bottom.

use nativeview_collection::{Collection, Environment, Group, GroupRef, Line, Outline, ViewId, ViewSpec};
use nativeview_query::{EntityId, EntityValue};

use crate::random::Random;
use crate::{Table, collection, fields, text};

/// A line written down: how deep a heading is and what its group is called, or a record.
#[derive(Debug, Clone, PartialEq)]
enum Written {
    Heading(usize, Vec<EntityValue>, bool),
    Record(Vec<EntityValue>, EntityId),
}

/// Goes through everything, group by group.
fn write_down(group: GroupRef<'_>, path: &[EntityValue], closed: &[Vec<EntityValue>], out: &mut Vec<Written>) {
    if group.is_innermost() {
        out.extend(group.records().map(|id| Written::Record(path.to_vec(), id.clone())));
        return;
    }
    for inner in group.groups() {
        let path: Vec<EntityValue> = path.iter().cloned().chain([inner.value()]).collect();
        let is_open = !closed.contains(&path);
        out.push(Written::Heading(path.len() - 1, path.clone(), is_open));
        if is_open {
            write_down(inner, &path, closed, out);
        }
    }
}

fn check(collection: &Collection, view: ViewId, outline: &Outline, closed: &[Vec<EntityValue>], context: &str) {
    let view = collection.view(view).unwrap();
    let mut expected = Vec::new();
    write_down(view.root(), &[], closed, &mut expected);
    assert_eq!(outline.len(), expected.len(), "{context}");
    assert_eq!(outline.is_empty(), expected.is_empty());
    let mut records = 0;
    for (at, expected) in expected.iter().enumerate() {
        match (outline.line(view, at).unwrap(), expected) {
            (Line::Heading { group, depth, is_open }, Written::Heading(deep, path, open)) => {
                assert_eq!((depth, is_open), (*deep, *open), "{context}");
                assert_eq!(Some(&group.value()), path.last());
                assert_eq!(outline.path(view, at), *path);
                assert_eq!(outline.is_open(path), *open);
            }
            (Line::Record { id, at: place, .. }, Written::Record(path, record)) => {
                assert_eq!((id, place), (record, records), "{context}");
                assert_eq!(outline.record(view, records), Some(record));
                assert_eq!(outline.line_of(records), Some(at));
                assert_eq!(outline.path(view, at), *path);
                assert_eq!(outline.find(view, record, records), Some(records), "{context}");
                records += 1;
            }
            (line, expected) => panic!("{line:?} {expected:?} {context}"),
        }
    }
    assert_eq!(outline.records(), records);
    let headings = expected.iter().enumerate().filter_map(|(at, line)| match line {
        Written::Heading(depth, ..) => Some((at, *depth)),
        Written::Record(..) => None,
    });
    assert!(outline.headings().eq(headings), "{context}");
    let outermost = |line: &Written| matches!(line, Written::Heading(0, ..));
    let starts = (0..expected.len()).filter(|at| outermost(&expected[*at])).chain([expected.len()]).collect::<Vec<_>>();
    assert!(outline.lanes().eq(starts.windows(2).map(|lane| lane[0]..lane[1])), "{context}");
    let keys: std::collections::BTreeSet<_> = (0..outline.len()).map(|at| outline.key(view, at)).collect();
    assert_eq!(keys.len(), outline.len(), "{context}");
    assert!(outline.key(view, outline.len()).is_empty());
    assert!(outline.line(view, expected.len()).is_none());
    assert_eq!(outline.record(view, records), None);
    assert_eq!(outline.line_of(records), None);
    assert_eq!(outline.path(view, expected.len()), []);
}

#[test]
fn every_line_is_what_stands_there() {
    let mut nested = 0;
    for seed in 0..400 {
        let mut random = Random::new(seed);
        let mut table: Table = (0..random.below(30)).map(|_| (random.id(), random.record())).collect();
        let mut collection = collection(&table, random.environment());
        let spec = ViewSpec { nest: None, ..random.view() };
        nested += usize::from(spec.groups.len() > 1);
        let view = collection.open(spec.clone(), &table).unwrap();
        let mut outline = Outline::default();
        let mut closed: Vec<Vec<EntityValue>> = Vec::new();
        for step in 0..8 {
            outline.update(collection.view(view).unwrap());
            check(&collection, view, &outline, &closed, &format!("seed {seed}, step {step}: {spec:?} {closed:?}"));
            // Opens or closes one of the groups there are.
            let headings: Vec<Vec<EntityValue>> = (0..outline.len())
                .filter(|at| matches!(outline.line(collection.view(view).unwrap(), *at), Some(Line::Heading { .. })))
                .map(|at| outline.path(collection.view(view).unwrap(), at))
                .collect();
            if !headings.is_empty() && random.one_in(2) {
                let path = random.pick(&headings).clone();
                let open = closed.contains(&path);
                assert!(outline.set_open(&path, open));
                assert!(!outline.set_open(&path, open), "that is nothing new");
                if open { closed.retain(|other| *other != path) } else { closed.push(path) }
            }
            // What is closed stays closed while records come and go.
            let (id, record) = (random.id(), random.record());
            collection.apply([(&id, Some(&record))]);
            table.insert(id, record);
        }
        outline.open_all();
        outline.update(collection.view(view).unwrap());
        check(&collection, view, &outline, &[], &format!("seed {seed}"));
    }
    assert!(nested > 100, "{nested}");
}

#[test]
fn a_record_in_several_groups_is_found_close_to_where_it_was() {
    let tagged = |tags: &[&str]| fields([("tags", EntityValue::List(tags.iter().map(|tag| text(tag)).collect()))]);
    let table = Table::from([("a".into(), tagged(&["hot", "old"])), ("b".into(), tagged(&["big"]))]);
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(ViewSpec { groups: vec![Group::new("tags")], ..ViewSpec::default() }, &table).unwrap();
    let mut outline = Outline::default();
    outline.update(collection.view(view).unwrap());
    let find = |outline: &Outline, before| outline.find(collection.view(view).unwrap(), &"a".into(), before);
    assert_eq!((find(&outline, 0), find(&outline, 2)), (Some(0), Some(2)));
    // In a closed group it cannot be seen.
    outline.set_open(&[text("old")], false);
    outline.update(collection.view(view).unwrap());
    assert_eq!(find(&outline, 2), Some(0));
    outline.set_open(&[text("hot")], false);
    outline.update(collection.view(view).unwrap());
    assert_eq!(find(&outline, 2), None);
    assert_eq!(outline.find(collection.view(view).unwrap(), &"never".into(), 0), None);
}

#[test]
fn a_line_has_the_same_key_wherever_it_is() {
    let stage = |stage: &str| fields([("stage", text(stage))]);
    let mut table = Table::from([("b".into(), stage("lead")), ("c".into(), stage("won"))]);
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(ViewSpec { groups: vec![Group::new("stage")], ..ViewSpec::default() }, &table).unwrap();
    let mut outline = Outline::default();
    let keys = |collection: &Collection, outline: &mut Outline| -> Vec<Vec<u8>> {
        outline.update(collection.view(view).unwrap());
        (0..outline.len()).map(|at| outline.key(collection.view(view).unwrap(), at)).collect()
    };
    let before = keys(&collection, &mut outline);
    let new = stage("lead");
    collection.apply([(&"a".into(), Some(&new))]);
    table.insert("a".into(), new);
    let mut after = keys(&collection, &mut outline);
    after.remove(1);
    assert_eq!(after, before);
    // A heading that is closed is still the same.
    outline.set_open(&[text("lead")], false);
    let closed = keys(&collection, &mut outline);
    assert!(closed.iter().all(|key| before.contains(key)) && closed.len() < before.len());
    // In another group it is another line.
    let moved = stage("won");
    collection.apply([(&"b".into(), Some(&moved))]);
    let moved = keys(&collection, &mut outline);
    assert!(moved.iter().all(|key| *key != before[1]));
}

#[test]
fn groups_of_other_values_are_other_groups() {
    let mut outline = Outline::default();
    let int = EntityValue::Int;
    let float = EntityValue::Float;
    let paths = [
        vec![text("1")], vec![int(1)], vec![float(1.0)], vec![EntityValue::Bool(true)], vec![EntityValue::Null],
        vec![EntityValue::Ref("1".into())], vec![text("")], vec![text("a"), text("b")], vec![text("ab")],
        vec![text("a")], vec![text("a"), text("")], vec![],
    ];
    for (at, path) in paths.iter().enumerate() {
        assert!(outline.is_open(path));
        outline.set_open(path, false);
        for (other, path) in paths.iter().enumerate() {
            assert_eq!(outline.is_open(path), other > at, "{path:?}");
        }
    }
}
