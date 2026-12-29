//! What is in the lines.

use super::*;

#[test]
fn a_record_is_a_title_a_number_and_a_quiet_line() {
    let phone = Phone::new(seeing(&["title", "owner", "amount", "stage", "closes", "tags"]));
    // The number stands at the end of the first line. Of the others, three have room, and the last of them is at the end.
    assert_eq!(phone.texts(0), ["A", "10", "AB", "Ann Bell", "Lead", "Dec 31, 2026"]);
    assert_eq!(phone.labels()[1], "B, Amount 20, Owner Ann Bell, Stage Lead, Closes Dec 31, 2026");
}

#[test]
fn empty_fields_leave_no_gap() {
    let mut phone = Phone::new(seeing(&["title", "owner", "amount", "stage"]));
    set(&mut phone, "a", "owner", EntityValue::Null);
    assert_eq!(phone.texts(0), ["A", "10", "Lead"]);
    set(&mut phone, "a", "stage", EntityValue::Null);
    set(&mut phone, "a", "amount", EntityValue::Null);
    assert_eq!((phone.texts(0), phone.labels()[0].as_str()), (vec!["A".to_owned()], "A"));
    set(&mut phone, "a", "title", text(""));
    assert_eq!((phone.texts(0), phone.labels()[0].as_str()), (vec!["Untitled".to_owned()], "Untitled"));
    // It comes back with its value.
    set(&mut phone, "a", "stage", text("won"));
    assert_eq!(phone.texts(0), ["Untitled", "Won"]);
}

#[test]
fn a_view_of_any_fields_makes_a_list() {
    for (fields, first) in [
        (&["title"][..], &["A"][..]),
        (&["amount"], &["10"]),
        (&["amount", "title"], &["10", "A"]),
        (&["stage", "owner"], &["Lead", "AB", "Ann Bell"]),
        (&["amount", "amount"], &["10"]),
        // A box alone says what it is for.
        (&["done"], &["Done"]),
        (&["done", "title", "amount"], &["A", "10"]),
        // No field is left: then all are shown.
        (&["gone"], &["A", "10", "Lead", "AB", "Ann Bell", "Dec 31, 2026"]),
    ] {
        let phone = Phone::new(seeing(fields));
        assert_eq!(phone.texts(0), first, "{fields:?}");
        assert_eq!(phone.labels().len(), 5, "{fields:?}");
    }
}

#[test]
fn fields_that_a_group_has_in_common_stand_in_its_heading_only() {
    let mut phone = Phone::new(ViewSpec { fields: vec![], ..by_stage() });
    assert_eq!(phone.texts(1), ["A", "10", "AB", "Ann Bell", "Dec 31, 2026", "hot"]);
    // A record can have more tags than the one of the group.
    phone.act(|table| table.spec().with_mut(|spec| spec.groups = vec![Group::new("tags")]));
    assert_eq!(phone.texts(1), ["A", "10", "Lead", "AB", "Ann Bell", "Dec 31, 2026"]);
}

#[test]
fn headings_count_add_up_and_close() {
    let mut phone = Phone::new(deep());
    assert_eq!(phone.lines(), "Lead A B E Won C D");
    assert_eq!(phone.texts(0), ["Lead", "3", "80"]);
    assert_eq!(phone.labels()[0], "Lead, 3 records, Amount 80");
    assert_eq!(attribute(&phone.tag("deals-line-0"), "aria-expanded"), "true");
    phone.tap("deals-line-0");
    assert_eq!(phone.lines(), "Lead Won C D");
    assert_eq!(attribute(&phone.tag("deals-line-0"), "aria-expanded"), "false");
    assert_eq!(phone.texts(0), ["Lead", "3", "80"]);
    // Only a value changes, and the total with it.
    set(&mut phone, "c", "amount", EntityValue::Float(5.0));
    assert_eq!(phone.texts(1), ["Won", "2", "45"]);
    phone.tap("deals-line-0");
    assert_eq!(phone.lines(), "Lead A B E Won C D");
    assert_eq!(phone.opened(), "");
}

#[test]
fn a_heading_says_all_totals_where_there_is_room() {
    let total = |field: &str, aggregate| Total { field: Some(field.to_owned()), aggregate };
    let totals = vec![total("amount", Aggregate::Sum), total("closes", Aggregate::Max), total("owner", Aggregate::Distinct)];
    let mut phone = Phone::new(ViewSpec { totals, ..by_stage() });
    assert_eq!(phone.texts(0), ["Lead", "3", "80"]);
    phone.resize("deals-list", 900.0, 700.0);
    assert_eq!(phone.texts(0), ["Lead", "3", "Closes Max Dec 31, 2026", "Owner Different 1", "80"]);
    // Without the number at the end, the first one says what it is.
    phone.resize("deals-list", 390.0, 700.0);
    phone.act(|table| table.spec().with_mut(|spec| spec.fields = vec!["title".to_owned(), "closes".to_owned()]));
    assert_eq!(phone.texts(0), ["Lead", "3", "Amount 80"]);
}

#[test]
fn groups_in_groups_are_moved_in() {
    let mut phone = Phone::new(ViewSpec { groups: vec![Group::new("stage"), Group::new("tags")], ..deep() });
    set(&mut phone, "b", "tags", EntityValue::List(vec![text("big")]));
    // The options nobody has are groups too, to drop something into them.
    assert_eq!(phone.lines(), "Lead hot A E big B Won hot C D big");
    let level = |phone: &Phone, line: usize| attribute(&phone.tag(&format!("deals-line-{line}")), "aria-level");
    assert_eq!([0, 1, 2, 6].map(|line| level(&phone, line)), ["1", "2", "3", "1"]);
    phone.tap("deals-line-1");
    assert_eq!(phone.lines(), "Lead hot big B Won hot C D big");
}

#[test]
fn an_empty_list_says_so() {
    let mut phone = Phone::new(seeing(&["title", "amount"]));
    phone.keys("Meta+a Delete");
    assert!(phone.has("deals-empty"));
    assert!(phone.html().contains("No records yet"));
    // The list is still there to undo that.
    phone.keys("Meta+z");
    assert_eq!(phone.lines(), "A B C D E");
    assert!(!phone.has("deals-empty"));
    phone.keys("Meta+a Delete");
    phone.tap("deals-add");
    assert!(phone.has("deals-title-editor-input"));
    assert!(!phone.has("deals-empty"));

    let mut sheet = Sheet::new(ViewSpec { filter: Some(field("amount").above(1000.0)), ..seeing(&["title"]) }, |table| {
        let empty = |()| Text("Nothing here").into_any_view();
        table.spec().with_mut(|spec| spec.layout.kind = "list".to_owned());
        CollectionView::builder().table(table).test_id("deals").empty(empty).build().into_any_view()
    });
    sheet.frame();
    assert!(sheet.html().contains("Nothing here"));
}

#[test]
fn records_below_others_are_moved_in() {
    let under = |id: &str| ("above", EntityValue::Ref(id.into()));
    let schema = Schema::new("deals", vec![
        Field::new("title", FieldType::Text),
        Field::new("above", FieldType::reference("deals")),
    ]);
    let spec = ViewSpec { nest: Some("above".to_owned()), ..seeing(&["title"]) };
    let mut phone = Phone::of(schema.unwrap(), spec, TraitOverrides::new(), CollectionLook::default());
    let names = [("a", None), ("b", Some("a")), ("c", Some("b")), ("d", Some("a")), ("e", None)];
    let rows = names.map(|(id, above)| {
        let fields: Vec<_> = [("title", text(&id.to_uppercase()))].into_iter().chain(above.map(under)).collect();
        row(id, &fields)
    });
    phone.get(rows, 2, true);
    let states = |phone: &Phone| {
        let state = |at| {
            let tag = phone.tag(&format!("deals-line-{at}"));
            format!("{}{}", attribute(&tag, "aria-level"), match attribute(&tag, "aria-expanded").as_str() {
                "true" => "-",
                "false" => "+",
                _ => "",
            })
        };
        (0..phone.labels().len()).map(state).collect::<Vec<_>>().join(" ")
    };
    assert_eq!((phone.lines().as_str(), states(&phone).as_str()), ("A B C D E", "1- 2- 3 2 1"));
    phone.tap("deals-toggle-1");
    assert_eq!((phone.lines().as_str(), states(&phone).as_str()), ("A B D E", "1- 2+ 2 1"));
    assert_eq!((phone.opened(), phone.selected()), (String::new(), Vec::new()));
    // The keys do the same.
    phone.keys("ArrowDown ArrowDown ArrowDown ArrowLeft");
    assert_eq!(phone.selected(), [0]);
    phone.keys("ArrowLeft");
    assert_eq!((phone.lines().as_str(), phone.selected()), ("A E", vec![0]));
    phone.keys("ArrowRight ArrowRight ArrowRight");
    assert_eq!((phone.lines().as_str(), phone.selected()), ("A B C D E", vec![1]));
    phone.keys("ArrowRight ArrowRight");
    assert_eq!(phone.selected(), [2]);
}

#[test]
fn a_table_that_becomes_a_list_keeps_what_was_typed() {
    let mut phone = Phone::new(seeing(&["title", "amount"]));
    let kind = |phone: &mut Phone, kind: &str| phone.act(|table| table.spec().with_mut(|spec| spec.layout.kind = kind.to_owned()));
    kind(&mut phone, "table");
    phone.act(|table| {
        table.select(CellAt { record: 1, field: 1 });
        table.edit(None);
    });
    phone.type_text("25");
    kind(&mut phone, "list");
    // The list has no place to edit an amount.
    assert_eq!(phone.act(|table| table.editing()), None);
    assert_eq!((phone.texts(1), phone.selected()), (vec!["B".to_owned(), "25".to_owned()], vec![1]));
}
