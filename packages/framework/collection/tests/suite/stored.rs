//! Views as records.

use std::collections::BTreeMap;

use nativeview_codec::{ByteReader, ByteWriter};
use nativeview_collection::{Formula, Group, Layout, Order, Sort, View, ViewSpec, field};
use nativeview_query::{EntityRecord, EntityValue, FieldMap, FieldOp, FieldPatch};

use crate::random::Random;
use crate::text;

fn view(spec: ViewSpec) -> View {
    View {
        id: "v".into(),
        collection: "deals".into(),
        name: "Pipeline".into(),
        spec,
    }
}

fn layout() -> Layout {
    Layout {
        kind: "board".into(),
        roles: BTreeMap::from([("cover".to_owned(), "photo".to_owned())]),
        options: FieldMap::from([("wide".to_owned(), EntityValue::Bool(true))]),
    }
}

#[test]
fn a_view_comes_back_as_it_was() {
    for seed in 0..500 {
        let mut random = Random::new(seed);
        let spec = ViewSpec {
            fields: vec!["title".into(), "amount".into()],
            layout: layout(),
            ..random.view()
        };
        let view = view(spec);
        let mut bytes = ByteWriter::new();
        EntityValue::Map(view.to_fields()).encode(&mut bytes).unwrap();
        let bytes = bytes.into_bytes();
        let EntityValue::Map(fields) = EntityValue::decode(&mut ByteReader::new(&bytes), 0).unwrap()
        else {
            panic!("a map stays a map");
        };
        assert_eq!(View::from_fields(&view.id, &fields), Some(view));
    }
}

#[test]
fn a_formula_reads_as_one() {
    let filter = field("amount").above(2_500).and(field("owner").equals(Formula::Me));
    let call = |items: Vec<EntityValue>| EntityValue::List(items);
    let amount = call(vec![text("field"), text("amount")]);
    let owner = call(vec![text("field"), text("owner")]);
    let expected = call(vec![
        text("and"),
        call(vec![text(">"), amount, EntityValue::Int(2_500)]),
        call(vec![text("="), owner, call(vec![text("me")])]),
    ]);
    assert_eq!(filter.to_value(), expected);
}

#[test]
fn what_is_no_formula_is_refused() {
    let call = |items: Vec<EntityValue>| EntityValue::List(items);
    let mut deep = field("done").to_value();
    for _ in 0..40 {
        deep = call(vec![text("not"), deep]);
    }
    for value in [
        call(vec![]),
        call(vec![EntityValue::Int(1)]),
        call(vec![text("drop"), text("table")]),
        call(vec![text("field")]),
        call(vec![text("field"), EntityValue::Int(1)]),
        call(vec![text("="), text("a")]),
        call(vec![text("="), text("a"), text("b"), text("c")]),
        call(vec![text("me"), text("a")]),
        call(vec![text("in")]),
        EntityValue::Bytes(vec![1]),
        EntityValue::Map(FieldMap::new()),
        deep,
    ] {
        assert_eq!(Formula::from_value(&value), None, "{value:?}");
    }
}

#[test]
fn a_view_with_settings_nobody_knows_is_not_shown_as_another_one() {
    let known = view(ViewSpec::default()).to_fields();
    for (setting, value) in [
        ("filter", EntityValue::List(vec![text("near"), text("me")])),
        ("sort", text("title")),
        ("sort", EntityValue::List(vec![text("title")])),
        ("groups", EntityValue::List(vec![EntityValue::Map(FieldMap::new())])),
        ("nest", EntityValue::List(Vec::new())),
        ("fields", EntityValue::List(vec![EntityValue::Int(1)])),
        ("layout", text("board")),
        ("name", EntityValue::Null),
    ] {
        let mut fields = known.clone();
        fields.insert(setting.to_owned(), value.clone());
        assert_eq!(View::from_fields(&"v".into(), &fields), None, "{setting}: {value:?}");
    }
    // What is missing is left at its default.
    let least = FieldMap::from([
        ("collection".to_owned(), text("deals")),
        ("name".to_owned(), text("Pipeline")),
    ]);
    assert_eq!(View::from_fields(&"v".into(), &least), Some(view(ViewSpec::default())));
}

#[test]
fn what_one_person_changes_lies_over_what_everybody_sees() {
    let shared = view(ViewSpec {
        groups: vec![Group::new("stage")],
        sort: vec![Sort::ascending("title")],
        ..ViewSpec::default()
    });
    let mut wanted = shared.clone();
    wanted.spec.sort = vec![Sort::descending("amount")];
    let mine = FieldPatch::from([(
        "sort".to_owned(),
        FieldOp::Set(wanted.spec.to_fields().remove("sort").unwrap()),
    )]);
    assert_eq!(shared.with_changes(&mine), Some(wanted));
    assert_eq!(shared.with_changes(&FieldPatch::new()), Some(shared.clone()));

    // Somebody else changes the groups for everybody. The own sort stays.
    let mut later = shared.clone();
    later.spec.groups[0].order = Order::Descending;
    let seen = later.with_changes(&mine).unwrap().spec;
    assert_eq!(seen.sort, [Sort::descending("amount")]);
    assert_eq!(seen.groups[0].order, Order::Descending);

    let broken = FieldPatch::from([("sort".to_owned(), FieldOp::Set(text("?")))]);
    assert_eq!(shared.with_changes(&broken), None);
}
