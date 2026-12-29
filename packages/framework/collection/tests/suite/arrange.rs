//! Which columns a view has, how wide they are, and what it is sorted by.

use nativeview_collection::{Field, FieldType, Layout, Order, Schema, Sort, ViewSpec};
use nativeview_query::EntityValue;

fn schema() -> Schema {
    Schema::new("deals", vec![
        Field::new("title", FieldType::Text),
        Field::new("place", FieldType::Rank),
        Field::new("amount", FieldType::Number),
        Field::new("due", FieldType::Date),
    ])
    .unwrap()
}

fn seeing(fields: &[&str]) -> ViewSpec {
    ViewSpec { fields: fields.iter().map(|id| (*id).to_owned()).collect(), ..ViewSpec::default() }
}

#[test]
fn a_view_shows_the_fields_it_names_or_all() {
    let schema = schema();
    let shown = |fields: &[&str]| seeing(fields).shown_fields(&schema).cloned().collect::<Vec<_>>();
    assert_eq!(shown(&[]), ["title", "amount", "due"]);
    assert_eq!(shown(&["due", "title"]), ["due", "title"]);
    // What is gone, what is there twice, and what people do not read.
    assert_eq!(shown(&["due", "gone", "place", "due", "title"]), ["due", "title"]);
    assert_eq!(shown(&["gone"]), ["title", "amount", "due"]);
}

#[test]
fn fields_are_hidden_but_never_all_of_them() {
    let schema = schema();
    let mut view = seeing(&[]);
    assert!(view.hide(&schema, "amount"));
    assert_eq!(view.fields, ["title", "due"]);
    assert!(!view.hide(&schema, "amount") && !view.hide(&schema, "place") && !view.hide(&schema, "gone"));
    assert!(view.hide(&schema, "title"));
    assert!(!view.hide(&schema, "due"));
    assert_eq!(view.fields, ["due"]);
}

#[test]
fn fields_are_shown_and_moved() {
    let schema = schema();
    let mut view = seeing(&["title", "due"]);
    assert!(view.show(&schema, "amount", 1));
    assert_eq!(view.fields, ["title", "amount", "due"]);
    // To the end, to the start, and past the end.
    assert!(view.show(&schema, "title", 2));
    assert_eq!(view.fields, ["amount", "due", "title"]);
    assert!(view.show(&schema, "due", 0));
    assert_eq!(view.fields, ["due", "amount", "title"]);
    assert!(view.show(&schema, "due", usize::MAX));
    assert_eq!(view.fields, ["amount", "title", "due"]);
    // Nothing new.
    assert!(!view.show(&schema, "due", 2) && !view.show(&schema, "gone", 0) && !view.show(&schema, "place", 0));
    assert_eq!(view.fields, ["amount", "title", "due"]);
}

#[test]
fn a_click_on_a_column_sorts_turns_and_stops() {
    let mut view = seeing(&[]);
    view.sort_next("title", false);
    assert_eq!(view.sort, [Sort::ascending("title")]);
    view.sort_next("title", false);
    assert_eq!(view.sort, [Sort::descending("title")]);
    view.sort_next("title", false);
    assert_eq!(view.sort, []);

    // Another one takes its place, or counts less.
    view.sort_next("title", false);
    view.sort_next("due", false);
    assert_eq!(view.sort, [Sort::ascending("due")]);
    view.sort_next("title", true);
    view.sort_next("due", true);
    assert_eq!(view.sort, [Sort::descending("due"), Sort::ascending("title")]);
    assert_eq!((view.order_of("title"), view.order_of("amount")), (Some((1, Order::Ascending)), None));
    view.sort_next("due", true);
    assert_eq!(view.sort, [Sort::ascending("title")]);

    view.sort_by("due", Some(Order::Descending), true);
    view.sort_by("title", None, true);
    assert_eq!(view.sort, [Sort::descending("due")]);
    view.sort_by("amount", None, true);
    assert_eq!(view.sort, [Sort::descending("due")]);
    view.sort_by("amount", None, false);
    assert_eq!(view.sort, []);
}

#[test]
fn widths_are_settings_of_the_layout() {
    let mut layout = Layout::default();
    assert_eq!(layout.width("title"), None);
    assert!(layout.set_width("title", Some(180.4)) && !layout.set_width("title", Some(179.9)));
    assert_eq!((layout.width("title"), layout.width("due")), (Some(180.0), None));
    assert!(layout.set_width("title", Some(-3.0)));
    assert_eq!(layout.width("title"), Some(1.0));
    assert!(layout.set_width("title", None) && !layout.set_width("title", None));
    assert!(!layout.set_width("title", Some(f32::NAN)));
    assert!(layout.options.is_empty());
    // What another program wrote there.
    layout.options.insert("width:due".to_owned(), EntityValue::Text("wide".to_owned()));
    assert_eq!(layout.width("due"), None);
}
