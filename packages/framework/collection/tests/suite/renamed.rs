//! What mentions a record follows it when it gets another id.

use nativeview_collection::{Collection, Environment, Formula, Group, Outline, ViewId, ViewSpec, field};
use nativeview_query::{EntityId, EntityValue};

use crate::{Table, collection, fields, reference, text};

/// The server knows `new` as `ann`.
fn named(id: &EntityId) -> Option<EntityId> {
    (id.as_str() == "new").then(|| "ann".into())
}

fn deals(owners: &[(&str, &str)]) -> Table {
    owners.iter().map(|(id, owner)| ((*id).into(), fields([("owner", reference(owner))]))).collect()
}

fn shown(collection: &Collection, view: ViewId) -> (Vec<&str>, u64) {
    let view = collection.view(view).unwrap();
    (view.root().records().map(EntityId::as_str).collect(), view.revision())
}

#[test]
fn every_part_of_a_formula_is_renamed() {
    let new = || Formula::from(EntityId::from("new"));
    let ann = || Formula::from(EntityId::from("ann"));
    let list = |id: &str| Formula::from(EntityValue::List(vec![reference("bob"), reference(id)]));
    let with = |of: &dyn Fn() -> Formula, id: &str| {
        vec![
            of(),
            field("owner").equals(of()),
            of().differs(field("owner")),
            !field("owner").equals(of()),
            field("owner").one_of([Formula::Me, of()]),
            of().one_of([field("owner")]),
            field("title").equals("x").and(field("owner").equals(of())),
            field("owner").equals(of()).or(field("title").equals("x")),
            field("watchers").contains(of()).and(Formula::Id.equals(of())),
            of().empty(),
            of().day(),
            of() + 1,
            Formula::from(1) - of(),
            list(id),
        ]
    };
    for (mut old, expected) in with(&new, "new").into_iter().zip(with(&ann, "ann")) {
        assert!(old.rename(&named), "{old:?}");
        assert_eq!(old, expected);
        assert!(!old.rename(&named), "it is renamed already: {old:?}");
    }
    // A text is a text, also if a record is called that.
    for mut other in [
        field("new"),
        Formula::from("new"),
        Formula::Id,
        Formula::Me,
        Formula::Now,
        Formula::Today,
        Formula::All(Vec::new()),
        field("owner").equals(EntityId::from("bob")),
    ] {
        let before = other.clone();
        assert!(!other.rename(&named));
        assert_eq!(other, before);
    }
}

#[test]
fn a_view_goes_on_with_the_new_id() {
    let records = deals(&[("a", "new"), ("b", "bob"), ("c", "new")]);
    let mut collection = collection(&records, Environment::default());
    let of = |filter: Formula| ViewSpec { filter: Some(filter), ..ViewSpec::default() };
    let new = collection.open(of(field("owner").equals(EntityId::from("new"))), &records).unwrap();
    let bob = collection.open(of(field("owner").equals(EntityId::from("bob"))), &records).unwrap();
    let all = collection.open(ViewSpec::default(), &records).unwrap();
    let before = [new, bob, all].map(|view| shown(&collection, view).1);

    // First the name, then the records.
    collection.rename(named);
    let renamed = deals(&[("a", "ann"), ("c", "ann")]);
    collection.apply(renamed.iter().map(|(id, fields)| (id, Some(fields))));
    assert_eq!(shown(&collection, new).0, ["a", "c"]);
    assert!(shown(&collection, new).1 > before[0]);
    assert_eq!((shown(&collection, bob).0, shown(&collection, all).0), (vec!["b"], vec!["a", "b", "c"]));
    assert_eq!(collection.view(new).unwrap().spec(), &of(field("owner").equals(EntityId::from("ann"))));

    // Nobody mentions `new` any more, so nothing happens.
    let before = [new, bob, all].map(|view| shown(&collection, view).1);
    collection.rename(named);
    assert_eq!([new, bob, all].map(|view| shown(&collection, view).1), before);
}

#[test]
fn a_closed_group_stays_closed() {
    let table = deals(&[("a", "new"), ("b", "bob"), ("c", "new")]);
    let mut collection = collection(&table, Environment::default());
    let groups = vec![Group::new("owner"), Group::new("title")];
    let view = collection.open(ViewSpec { groups, ..ViewSpec::default() }, &table).unwrap();
    let mut outline = Outline::default();
    let nobody = EntityValue::Null;
    assert!(outline.set_open(&[reference("new")], false));
    assert!(!outline.set_open(&[reference("new")], false), "it was closed before");
    assert!(outline.set_open(&[reference("bob"), nobody.clone()], false));
    assert!(outline.set_open(&[text("new")], false));

    outline.rename(named);
    let renamed = deals(&[("a", "ann"), ("c", "ann")]);
    collection.apply(renamed.iter().map(|(id, fields)| (id, Some(fields))));
    outline.update(collection.view(view).unwrap());
    let is_open = |path: &[EntityValue]| outline.is_open(path);
    assert!(!is_open(&[reference("ann")]) && is_open(&[reference("new")]));
    assert!(!is_open(&[reference("bob"), nobody]) && !is_open(&[text("new")]), "the others are as they were");
    // `ann`, `bob` and the closed group in it.
    assert_eq!((outline.len(), outline.records()), (3, 0));
    assert!(outline.set_open(&[reference("ann")], true));
    assert!(!outline.set_open(&[reference("ann")], true), "it is open already");
}
