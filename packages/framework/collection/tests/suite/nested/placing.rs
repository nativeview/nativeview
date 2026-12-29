//! Putting records below others and out again.

use std::collections::{BTreeMap, BTreeSet};

use nativeview_collection::{
    Changes, Collection, Environment, Group, Moved, Place, PlaceError, ViewId, ViewSpec, field, ranks_between,
};
use nativeview_query::{EntityId, EntityValue, FieldMap, FieldOp, FieldPatch, apply_field_patch};

use super::{by_stage, drawn, moved, nested, put, table, under};
use crate::oracle::Oracle;
use crate::random::Random;
use crate::{Table, collection, fields, reference, text};

/// In the order people set, which is that of the ids at first.
fn by_hand(records: &[(&str, &str)]) -> (Table, Collection, ViewId) {
    let mut table = table(records);
    let ranks = ranks_between(None, None, table.len()).unwrap();
    for (record, rank) in table.values_mut().zip(&ranks) {
        record.insert("place".to_owned(), text(rank));
    }
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(ViewSpec { sort: Vec::new(), ..nested() }, &table).unwrap();
    (table, collection, view)
}

fn write(table: &mut Table, collection: &mut Collection, changes: &Changes) {
    for (id, patch) in changes {
        apply_field_patch(table.get_mut(id).unwrap(), patch);
    }
    collection.apply(changes.iter().map(|(id, _)| (id, table.get(id))));
}

#[test]
fn a_record_is_put_below_another_one() {
    let (mut moves, mut circles, mut to_top) = (0, 0, 0);
    for seed in 0..2_000 {
        let mut random = Random::new(seed);
        let mut table: Table = (0..random.below(25) + 3).map(|_| (random.id(), random.record())).collect();
        let mut collection = collection(&table, random.environment());
        let mut spec = ViewSpec { nest: Some("above".to_owned()), ..random.view() };
        spec.groups.truncate(1);
        // Whether something can be put into those is another test.
        spec.groups.retain(|group| ["stage", "tags", "owner"].contains(&&*group.field));
        if random.one_in(2) {
            spec.filter = None;
        }
        if random.one_in(2) {
            spec.sort.clear();
        }
        let view = collection.open(spec.clone(), &table).unwrap();
        for _ in 0..5 {
            let ids: Vec<EntityId> = table.keys().cloned().collect();
            let shown = collection.view(view).unwrap();
            let paths: Vec<Vec<EntityValue>> = match spec.groups.is_empty() {
                true => vec![Vec::new()],
                false => shown.root().groups().map(|group| vec![group.value()]).collect(),
            };
            let Some(group) = (!paths.is_empty()).then(|| random.pick(&paths).clone()) else {
                break;
            };
            let from = if random.one_in(3) { random.pick(&paths).clone() } else { group.clone() };
            let count = random.below(3) + 1;
            let records: Vec<EntityId> = (0..count).map(|_| random.pick(&ids).clone()).collect();
            let below = (!random.one_in(3)).then(|| random.pick(&ids).clone());
            let beside = |collection: &Collection| -> Vec<EntityId> {
                let shown = collection.view(view).unwrap();
                let all: Vec<EntityId> = match &below {
                    // The same in every group that shows it.
                    Some(_) => {
                        let groups = shown.root().groups().chain([shown.root()]);
                        groups.flat_map(|group| group.records().cloned().collect::<Vec<_>>()).collect()
                    }
                    None => shown.group(&group).map(|group| group.records().cloned().collect()).unwrap_or_default(),
                };
                let mut own: Vec<EntityId> = Vec::new();
                for id in all.into_iter().filter(|id| shown.above(id) == below.as_ref()) {
                    if !own.contains(&id) {
                        own.push(id);
                    }
                }
                own
            };
            let old = beside(&collection);
            let before = (!old.is_empty() && !random.one_in(4)).then(|| random.pick(&old).clone());
            let to = Place { group: &group, below: below.as_ref(), before: before.as_ref() };
            let moved: Vec<Moved> =
                records.iter().map(|id| Moved { record: id.clone(), from: from.clone() }).collect();
            let context = format!("seed {seed}: {records:?} to {to:?} in {spec:?}");

            let way = |collection: &Collection, id: &EntityId| {
                let shown = collection.view(view).unwrap();
                std::iter::successors(shown.above(id), |id| shown.above(id)).cloned().collect::<Vec<EntityId>>()
            };
            let mut tops: Vec<EntityId> = Vec::new();
            for id in &records {
                if !tops.contains(id) && !way(&collection, id).iter().any(|above| records.contains(above)) {
                    tops.push(id.clone());
                }
            }
            let is_circle = below.as_ref().is_some_and(|below| {
                tops.contains(below) || way(&collection, below).iter().any(|above| tops.contains(above))
            });
            let changes = match collection.place(view, &moved, to) {
                Err(PlaceError::Circle(id)) => {
                    assert!(is_circle && tops.contains(&id), "{context}");
                    circles += 1;
                    continue;
                }
                changes => changes.unwrap(),
            };
            assert!(!is_circle, "{context}");
            moves += 1;
            to_top += usize::from(below.is_none());
            let kept = |id: &EntityId| !tops.contains(id);
            let old_above: Vec<_> = ids.iter().map(|id| collection.view(view).unwrap().above(id).cloned()).collect();
            write(&mut table, &mut collection, &changes);
            let environment = collection.environment().clone();
            let schema = collection.schema().clone();
            let oracle = Oracle { schema: &schema, environment: &environment, table: &table };
            let shown = collection.view(view).unwrap();
            oracle.view(&spec).check(shown, shown.root(), &|| context.clone());
            // A circle that opens can move others, so only without one everything else stays where it was.
            let is_in_circle = |id: &EntityId| {
                oracle.above("above", id).is_none()
                    && matches!(table[id].get("above"), Some(EntityValue::Ref(above)) if table.contains_key(above))
            };
            let has_circle = ids.iter().any(is_in_circle);
            for (id, old) in ids.iter().zip(&old_above) {
                if tops.contains(id) {
                    assert_eq!(shown.above(id), below.as_ref(), "{id:?} {context}\n{changes:?}");
                } else if !has_circle && kept(id) && old.is_some() {
                    assert_eq!(shown.above(id), old.as_ref(), "{id:?} {context}");
                }
            }
            if shown.is_ordered_by_hand() && spec.sort.len() < 2 && spec.filter.is_none() && !has_circle {
                let new = beside(&collection);
                let place = |id: &EntityId| new.iter().position(|other| other == id).unwrap();
                let first = place(&tops[0]);
                assert_eq!(new[first..first + tops.len()], tops, "{context}\n{changes:?}");
                let next = before.as_ref().and_then(|before| {
                    let from = old.iter().position(|id| id == before)?;
                    old[from..].iter().find(|id| !tops.contains(id))
                });
                assert_eq!(new.get(first + tops.len()), next, "{context}\n{changes:?}");
            }
            // The same again changes nothing.
            let again: Vec<Moved> = tops.iter().map(|id| Moved { record: id.clone(), from: group.clone() }).collect();
            if spec.filter.is_none() && before.as_ref().is_none_or(|before| !tops.contains(before)) {
                assert_eq!(collection.place(view, &again, to).unwrap(), Vec::new(), "{context}");
            }
        }
    }
    assert!(moves > 5_000 && circles > 300 && to_top > 1_000, "{moves} {circles} {to_top}");
}

#[test]
fn what_is_below_a_moved_record_goes_with_it() {
    let (mut table, mut collection, view) = by_hand(&[("a", ""), ("b", "a"), ("c", "b"), ("d", ""), ("e", "d")]);
    assert_eq!(drawn(&collection, view), "a -b --c d -e");
    // `c` is selected too, but it does not leave `b`.
    let changes = collection.place(view, &moved(["b", "c"]), under(&"d".into())).unwrap();
    assert_eq!(changes.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["b"]);
    write(&mut table, &mut collection, &changes);
    assert_eq!(drawn(&collection, view), "a d -e -b --c");
    // In front of another one.
    let (d, e) = (EntityId::from("d"), EntityId::from("e"));
    let to = Place { below: Some(&d), before: Some(&e), ..Place::default() };
    let changes = collection.place(view, &moved(["a"]), to).unwrap();
    write(&mut table, &mut collection, &changes);
    assert_eq!(drawn(&collection, view), "d -a -e -b --c");
    for (record, to) in [("d", "d"), ("d", "c"), ("b", "c")] {
        let refused = collection.place(view, &moved([record]), under(&to.into())).unwrap_err();
        assert_eq!(refused, PlaceError::Circle(record.into()));
        assert_eq!(refused.to_string(), format!("`{record}` would stand below itself"));
    }
    let nobody = EntityId::from("never");
    assert_eq!(collection.place(view, &moved(["a"]), under(&nobody)), Err(PlaceError::NoRecord(nobody.clone())));
    assert_eq!(collection.fields_at(view, under(&nobody), 1), Err(PlaceError::NoRecord(nobody)));
}

#[test]
fn a_new_record_is_made_below_another_one() {
    let mut table = table(&[("a", ""), ("b", "a")]);
    for (id, stage) in [("a", "lead"), ("b", "won")] {
        put(&mut table, id, "stage", text(stage));
    }
    let mut collection = collection(&table, Environment::default());
    let spec = ViewSpec { filter: Some(field("done")), ..by_stage() };
    let view = collection.open(spec, &table).unwrap();
    // It needs what the filter asks for. Its stage does not say where it is, so it has none.
    let (new, others) = collection.fields_at(view, under(&"b".into()), 2).unwrap();
    let expected = fields([("done", EntityValue::Bool(true)), ("above", reference("b"))]);
    assert_eq!((new, others), (vec![expected.clone(), expected.clone()], Vec::new()));
    collection.apply([(&"c".into(), Some(&expected))]);
    assert_eq!(drawn(&collection, view), "[lead 1] a? -b? --c");
    // At the top of a group it refers to nothing.
    let (new, _) = collection.fields_at(view, Place { group: &[text("won")], ..Place::default() }, 1).unwrap();
    assert_eq!(new, [fields([("done", EntityValue::Bool(true)), ("stage", text("won"))])]);

    // The filter can ask for another place. The one people chose counts.
    let below_a = ViewSpec { filter: Some(field("above").equals(EntityValue::Ref("a".into()))), ..nested() };
    let view = collection.open(below_a, &table).unwrap();
    let above = |new: Vec<FieldMap>| new[0].get("above").cloned();
    assert_eq!(above(collection.fields_at(view, under(&"b".into()), 1).unwrap().0), Some(reference("b")));
    assert_eq!(above(collection.fields_at(view, Place::default(), 1).unwrap().0), Some(reference("a")));
}

#[test]
fn new_records_below_another_one_keep_their_order() {
    let (mut table, mut collection, view) = by_hand(&[("a", ""), ("b", "a"), ("c", "a"), ("d", "")]);
    let (a, c) = (EntityId::from("a"), EntityId::from("c"));
    let to = Place { below: Some(&a), before: Some(&c), ..Place::default() };
    let (new, others) = collection.fields_at(view, to, 2).unwrap();
    assert_eq!(others, []);
    let new: Table = ["y", "z"].map(EntityId::from).into_iter().zip(new).collect();
    collection.apply(new.iter().map(|(id, record)| (id, Some(record))));
    table.extend(new);
    assert_eq!(drawn(&collection, view), "a -b -y -z -c d");
}

#[test]
fn the_top_of_a_group_is_no_place_below_its_record() {
    // Grouped by the same field: `b` and `c` refer to somebody who is not there, and `a` to nobody.
    let table = table(&[("a", ""), ("b", "z"), ("c", "z"), ("d", "a")]);
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(ViewSpec { groups: vec![Group::new("above")], ..nested() }, &table).unwrap();
    let to = |id: &str| [reference(id)];
    let place = |record: &str, to: &[EntityValue]| {
        collection.place(view, &moved([record]), Place { group: to, ..Place::default() })
    };
    let set = |id: &str, value| (EntityId::from(id), FieldPatch::from([("above".to_owned(), FieldOp::Set(value))]));
    assert_eq!(place("a", &to("z")).unwrap(), [set("a", reference("z"))]);
    assert_eq!(place("d", &to("z")).unwrap(), [set("d", reference("z"))]);
    assert_eq!(place("b", &[EntityValue::Null]).unwrap(), [set("b", EntityValue::Null)]);
    assert_eq!(place("b", &to("a")), Err(PlaceError::NoGroup));
}

#[test]
fn a_record_goes_a_level_down_or_up() {
    let (mut table, mut collection, view) =
        by_hand(&[("a", ""), ("b", ""), ("c", ""), ("d", "c"), ("e", ""), ("f", "")]);
    let mut shift = |table: &mut Table, ids: &[&str], down: bool| {
        let moved: Vec<Moved> = ids.iter().flat_map(|id| moved([id])).collect();
        let changes = if down { collection.indent(view, &moved) } else { collection.outdent(view, &moved) };
        write(table, &mut collection, &changes.unwrap());
        drawn(&collection, view)
    };
    assert_eq!(shift(&mut table, &["a"], true), "a b c -d e f", "nothing is in front of it");
    assert_eq!(shift(&mut table, &["b", "c", "d"], true), "a -b -c --d e f");
    assert_eq!(shift(&mut table, &["e"], true), "a -b -c --d -e f");
    assert_eq!(shift(&mut table, &["c"], true), "a -b --c ---d -e f");
    assert_eq!(shift(&mut table, &["d", "e", "f"], true), "a -b --c ---d --e -f", "each below the one in front of it");
    // `d` goes right behind `c`, `e` behind `b`, `f` behind `a`.
    assert_eq!(shift(&mut table, &["d", "e", "f"], false), "a -b --c --d -e f");
    assert_eq!(shift(&mut table, &["b", "c"], false), "a -e b -c -d f", "`c` goes along, `e` stays");
    assert_eq!(shift(&mut table, &["a", "f"], false), "a -e b -c -d f", "they are at the top");
    assert_eq!(shift(&mut table, &[], true), "a -e b -c -d f");
}

/// Who is below whom, in order. Nobody is above those at the top.
type Tree = BTreeMap<Option<String>, Vec<String>>;

/// Reads what [`drawn`] writes.
fn tree(drawn: &str) -> Tree {
    let (mut tree, mut way) = (Tree::new(), Vec::new());
    for line in drawn.split(' ').filter(|line| !line.is_empty()) {
        let id = line.trim_start_matches('-');
        way.truncate(line.len() - id.len());
        tree.entry(way.last().cloned()).or_default().push(id.to_owned());
        way.push(id.to_owned());
    }
    tree
}

fn lines_of(tree: &Tree) -> String {
    fn below(tree: &Tree, above: Option<&String>, depth: usize, lines: &mut Vec<String>) {
        for id in tree.get(&above.cloned()).into_iter().flatten() {
            lines.push(format!("{}{id}", "-".repeat(depth)));
            below(tree, Some(id), depth + 1, lines);
        }
    }
    let mut lines = Vec::new();
    below(tree, None, 0, &mut lines);
    lines.join(" ")
}

/// Moves records one after the other, as people would with a pencil.
fn shifted(tree: &Tree, moved: &[String], down: bool) -> Tree {
    let mut new = tree.clone();
    let above = |id: &String| tree.iter().find(|(_, ids)| ids.contains(id)).and_then(|(above, _)| above.clone());
    let goes_along = |id: &String| {
        std::iter::successors(above(id), |id| above(id)).any(|above| moved.contains(&above))
    };
    let own: Vec<&String> = moved.iter().filter(|id| !goes_along(id)).collect();
    for (above_these, ids) in tree {
        let going: Vec<String> = ids.iter().filter(|id| own.contains(id)).cloned().collect();
        if going.is_empty() {
            continue;
        }
        if down {
            let mut front = None;
            for id in ids {
                if !going.contains(id) {
                    front = Some(id.clone());
                } else if front.is_some() {
                    new.get_mut(above_these).unwrap().retain(|other| other != id);
                    new.entry(front.clone()).or_default().push(id.clone());
                }
            }
        } else if let Some(old) = above_these {
            new.get_mut(above_these).unwrap().retain(|id| !going.contains(id));
            let beside = new.get_mut(&above(old)).unwrap();
            let at = beside.iter().position(|id| id == old).unwrap() + 1;
            beside.splice(at..at, going);
        }
    }
    new
}

#[test]
fn each_goes_below_the_one_in_front_of_it() {
    let (mut table, mut collection, view) = by_hand(&[("a", ""), ("b", ""), ("c", ""), ("d", ""), ("e", "")]);
    let changes = collection.indent(view, &moved(["b", "d", "e"])).unwrap();
    write(&mut table, &mut collection, &changes);
    assert_eq!(drawn(&collection, view), "a -b c -d -e");
}

#[test]
fn many_records_go_a_level_down_or_up_at_once() {
    let mut shifts = [0, 0];
    for seed in 0..3_000 {
        let mut random = Random::new(seed);
        let count = random.below(12) + 2;
        let ids: Vec<String> = (0..count).map(|at| format!("r{at:02}")).collect();
        let records: Vec<(&str, &str)> = (0..count).map(|at| {
            let above = if at == 0 || random.one_in(3) { "" } else { &ids[random.below(at)] };
            (&*ids[at], above)
        }).collect();
        let (mut table, mut collection, view) = by_hand(&records);
        // Nobody ever put some of them, or all, anywhere.
        let chances = random.below(3);
        for id in &ids {
            if chances == 0 || (chances == 1 && random.one_in(2)) {
                table.get_mut(id.as_str()).unwrap().remove("place");
                collection.apply([(&id.as_str().into(), table.get(id.as_str()))]);
            }
        }
        for _ in 0..4 {
            let before = drawn(&collection, view);
            let shown = before.split(' ').map(|line| line.trim_start_matches('-').to_owned());
            let chosen: Vec<String> = shown.filter(|_| random.one_in(2)).collect();
            let down = random.one_in(2);
            let mut records: Vec<Moved> = chosen.iter().flat_map(|id| moved([id])).collect();
            // The order in which people chose them means nothing.
            for at in (1..records.len()).rev() {
                records.swap(at, random.below(at + 1));
            }
            let changes = if down { collection.indent(view, &records) } else { collection.outdent(view, &records) };
            let changes = changes.unwrap();
            let context = format!("seed {seed}: {chosen:?} {} in {before}\n{changes:?}", if down { "down" } else { "up" });
            let written: BTreeSet<&EntityId> = changes.iter().map(|(id, _)| id).collect();
            assert_eq!(written.len(), changes.len(), "one patch for each: {context}");
            write(&mut table, &mut collection, &changes);
            let after = drawn(&collection, view);
            assert_eq!(after, lines_of(&shifted(&tree(&before), &chosen, down)), "{context}");
            shifts[usize::from(down)] += usize::from(after != before);
        }
    }
    assert!(shifts.iter().all(|count| *count > 2_000), "{shifts:?}");
}

#[test]
fn records_of_two_groups_cannot_go_below_each_other() {
    let mut table = table(&[("a", ""), ("b", "")]);
    for (id, place) in [("a", "f"), ("b", "k")] {
        put(&mut table, id, "tags", EntityValue::List(vec![text("hot"), text("big")]));
        put(&mut table, id, "place", text(place));
    }
    let mut collection = collection(&table, Environment::default());
    let groups = vec![Group { hide_empty: true, ..Group::new("tags") }];
    let view = collection.open(ViewSpec { groups, sort: Vec::new(), ..nested() }, &table).unwrap();
    assert_eq!(drawn(&collection, view), "[hot 2] a b [big 2] a b");
    // `b` of the first group goes below `a`, and with it out of the second one.
    let from = |id: &str, tag: &str| Moved { record: id.into(), from: vec![text(tag)] };
    let changes = collection.indent(view, &[from("b", "hot"), from("b", "big")]).unwrap();
    write(&mut table, &mut collection, &changes);
    assert_eq!(drawn(&collection, view), "[hot 2] a -b [big 2] a -b");
}

/// People can choose a record in one group and another one in the next, and both are in both.
#[test]
fn records_of_several_groups_go_in_and_out_together() {
    let tags = |tags: &[&str]| EntityValue::List(tags.iter().map(|tag| text(tag)).collect());
    let from = |id: &str, tag: &str| Moved { record: id.into(), from: vec![text(tag)] };
    let open = |records: &[(&str, &str, &[&str], &str)]| {
        let mut table = table(&records.iter().map(|(id, above, ..)| (*id, *above)).collect::<Vec<_>>());
        for (id, _, own, place) in records {
            put(&mut table, id, "tags", tags(own));
            put(&mut table, id, "place", text(place));
        }
        let mut collection = collection(&table, Environment::default());
        let groups = vec![Group { hide_empty: true, ..Group::new("tags") }];
        let view = collection.open(ViewSpec { groups, sort: Vec::new(), ..nested() }, &table).unwrap();
        (table, collection, view)
    };
    let ranks = ranks_between(None, None, 4).unwrap();

    // `a` moves too, so it is not what `b` goes below.
    let both: &[&str] = &["hot", "big"];
    let (mut table, mut collection, view) =
        open(&[("x", "", &["big"], &ranks[0]), ("a", "", both, &ranks[1]), ("b", "", both, &ranks[2])]);
    assert_eq!(drawn(&collection, view), "[hot 2] a b [big 3] x a b");
    let changes = collection.indent(view, &[from("b", "hot"), from("a", "big")]).unwrap();
    write(&mut table, &mut collection, &changes);
    assert_eq!(drawn(&collection, view), "[hot 1] b [big 3] x -a b");

    // What is below the same record goes to the group it was chosen in.
    let (mut table, mut collection, view) =
        open(&[("a", "", both, &ranks[0]), ("b", "a", &[], &ranks[1]), ("e", "a", &[], &ranks[2])]);
    assert_eq!(drawn(&collection, view), "[hot 3] a -b -e [big 3] a -b -e");
    let changes = collection.outdent(view, &[from("e", "big"), from("b", "hot")]).unwrap();
    write(&mut table, &mut collection, &changes);
    assert_eq!(drawn(&collection, view), "[hot 2] a b [big 2] a e");
}

#[test]
fn a_record_that_comes_to_the_top_is_in_the_group_it_was_shown_in() {
    let mut table = table(&[("a", ""), ("b", "a"), ("c", "b"), ("d", "")]);
    for (id, stage) in [("a", "lead"), ("b", "won"), ("d", "won")] {
        put(&mut table, id, "stage", text(stage));
    }
    let mut collection = collection(&table, Environment::default());
    let view = collection.open(by_stage(), &table).unwrap();
    let from = |id: &str| [Moved { record: id.into(), from: vec![text("lead")] }];
    let changes = collection.outdent(view, &from("c")).unwrap();
    write(&mut table, &mut collection, &changes);
    assert_eq!(drawn(&collection, view), "[lead 3] a -b -c [won 1] d");
    assert_eq!(table["c"].get("stage"), None, "it is not at the top yet");
    let both = ["b", "c"].map(|id| from(id)[0].clone());
    let changes = collection.outdent(view, &both).unwrap();
    write(&mut table, &mut collection, &changes);
    assert_eq!(drawn(&collection, view), "[lead 3] a b c [won 1] d");
    // Records of two groups each go below one of their own.
    let both = [from("b")[0].clone(), Moved { record: "d".into(), from: vec![text("won")] }];
    let changes = collection.indent(view, &both).unwrap();
    write(&mut table, &mut collection, &changes);
    assert_eq!(drawn(&collection, view), "[lead 3] a -b c [won 1] d", "`d` is the first of its group");
}

#[test]
fn everything_below_a_record_is_known() {
    let records = [("a", ""), ("b", "a"), ("c", "b"), ("d", "a"), ("e", ""), ("x", "y"), ("y", "x"), ("z", "y")];
    let mut table = table(&records);
    put(&mut table, "e", "done", EntityValue::Bool(true));
    let mut collection = collection(&table, Environment::default());
    // Also what the filter leaves out.
    let view = collection.open(ViewSpec { filter: Some(field("done")), ..nested() }, &table).unwrap();
    let with_below = |ids: &[&str]| -> Vec<String> {
        let ids: Vec<EntityId> = ids.iter().map(|id| (*id).into()).collect();
        let mut all: Vec<String> = collection.with_below(view, &ids).into_iter().map(|id| id.0).collect();
        assert_eq!(all.first().map(String::as_str), ids.first().map(EntityId::as_str));
        all.sort();
        all
    };
    assert_eq!(with_below(&["a"]), ["a", "b", "c", "d"]);
    assert_eq!(with_below(&["b", "a", "b"]), ["a", "b", "c", "d"]);
    assert_eq!(with_below(&["e"]), ["e"]);
    assert_eq!(with_below(&["x"]), ["x", "y", "z"]);
    assert_eq!(with_below(&["y"]), ["y", "z"]);
    assert_eq!(with_below(&[]), Vec::<String>::new());
}
