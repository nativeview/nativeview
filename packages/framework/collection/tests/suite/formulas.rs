//! What filters let in, one table row per rule.

use nativeview_collection::{Environment, Formula, FormulaError, ViewError, ViewSpec, field};
use nativeview_i18n::TimeZoneId;
use nativeview_query::{EntityId, EntityValue, FieldMap};

use crate::{Table, collection, fields, reference, text};

const DAY: i64 = 86_400_000;

fn environment() -> Environment {
    Environment {
        now_ms: 20_000 * DAY + 5,
        me: Some("ann".into()),
        ..Environment::default()
    }
}

fn shows_in(environment: Environment, filter: Formula, record: FieldMap) -> Result<bool, ViewError> {
    let table = Table::from([("record".into(), record)]);
    let mut collection = collection(&table, environment);
    let spec = ViewSpec { filter: Some(filter), ..ViewSpec::default() };
    let view = collection.open(spec, &table)?;
    Ok(collection.view(view).unwrap().root().len() == 1)
}

fn shows(filter: Formula, record: FieldMap) -> bool {
    shows_in(environment(), filter, record).unwrap()
}

fn list<const N: usize>(items: [EntityValue; N]) -> EntityValue {
    EntityValue::List(items.into())
}

#[test]
fn filters_let_in_what_they_say() {
    let int = EntityValue::Int;
    let float = EntityValue::Float;
    let null = || Formula::Value(EntityValue::Null);
    let id = |id: &str| Formula::from(EntityId::from(id));
    let cases: Vec<(Formula, &str, EntityValue, bool)> = vec![
        // Texts, without regard to case and accents.
        (field("title").equals("strasse"), "title", text("STRAẞE"), true),
        (field("title").equals("muller"), "title", text("Müller"), false),
        (field("title").equals("mueller"), "title", text("Müller"), true),
        (field("title").contains("ÉCO"), "title", text("Haute école"), true),
        (field("title").contains(""), "title", text("x"), false),
        (field("title").starts_with("b"), "title", text("abc"), false),
        (field("title").ends_with("C"), "title", text("abc"), true),
        (field("title").differs("a"), "title", EntityValue::Null, true),
        (field("title").equals(null()), "title", text(""), true),
        (field("title").differs(null()), "title", text(" "), true),
        // A text of accents alone is found by those, and not everywhere.
        (field("title").contains("\u{301}"), "title", text("abc"), false),
        (field("title").starts_with("\u{301}"), "title", text("abc"), false),
        (field("title").contains("\u{301}"), "title", text("\u{301}"), true),
        (field("title").equals("\u{302}"), "title", text("\u{301}"), false),
        // Numbers.
        (field("amount").above(2), "amount", float(2.0), false),
        (field("amount").at_least(2), "amount", float(2.0), true),
        (field("amount").below(0), "amount", EntityValue::Null, false),
        (field("amount").at_least(0), "amount", EntityValue::Null, false),
        (field("amount").differs(0), "amount", EntityValue::Null, true),
        (field("amount").equals(0), "amount", float(-0.0), true),
        (field("amount").empty(), "amount", float(f64::NAN), true),
        (field("amount").empty(), "amount", text("12"), true),
        (field("seats").equals(3), "seats", int(3), true),
        ((field("seats") * 2 - 1).equals(5), "seats", int(3), true),
        ((field("seats") / 0).empty(), "seats", int(3), true),
        ((field("seats") + field("amount")).empty(), "seats", int(3), true),
        // Half a seat is none, but some programs write whole numbers with a point.
        (field("seats").equals(3), "seats", float(3.0), true),
        (field("seats").empty(), "seats", float(1.5), true),
        (field("seats").empty(), "seats", float(1e300), true),
        (field("seats").empty(), "seats", float(9_223_372_036_854_775_808.0), true),
        (field("seats").empty(), "seats", float(-9_223_372_036_854_775_808.0), false),
        // Options come in the order of the schema.
        (field("stage").equals("won"), "stage", text("won"), true),
        (field("stage").equals("Won"), "stage", text("won"), false),
        (field("stage").below("won"), "stage", text("lead"), true),
        (field("stage").at_least("won"), "stage", text("lost"), true),
        (field("stage").above("lead"), "stage", EntityValue::Null, false),
        (field("stage").one_of(["lead", "won"]), "stage", text("won"), true),
        (field("stage").one_of(["lead", "won"]), "stage", text("lost"), false),
        (Formula::OneOf(Box::new(field("stage")), vec![]), "stage", text("lead"), false),
        (Formula::OneOf(Box::new(field("stage")), vec![null()]), "stage", EntityValue::Null, true),
        // Several values.
        (field("tags").contains("hot"), "tags", list([text("big"), text("hot")]), true),
        (field("tags").contains("hot"), "tags", text("hot"), true),
        ((!field("tags").contains("hot")), "tags", list([]), true),
        (field("tags").one_of(["new", "hot"]), "tags", list([text("big"), text("hot")]), true),
        (field("tags").empty(), "tags", list([]), true),
        (field("watchers").contains(Formula::Me), "watchers", list([reference("ann")]), true),
        (field("watchers").contains(id("bob")), "watchers", list([reference("ann")]), false),
        // Records.
        (field("owner").equals(Formula::Me), "owner", reference("ann"), true),
        (Formula::Me.equals(field("owner")), "owner", reference("ann"), true),
        (field("owner").differs(id("bob")), "owner", EntityValue::Null, true),
        (field("owner").equals(id("ann")), "owner", text("ann"), false),
        (field("owner").equals(id("")), "owner", EntityValue::Null, true),
        (field("owner").equals(id("")), "owner", reference("ann"), false),
        (id("").empty(), "owner", reference("ann"), true),
        (field("watchers").one_of([field("owner")]), "watchers", list([reference("ann")]), false),
        (field("watchers").one_of([field("owner")]), "watchers", list([]), true),
        // Checkboxes. A missing value is not checked.
        (field("done"), "done", EntityValue::Bool(true), true),
        (!field("done"), "done", EntityValue::Null, true),
        (field("done").equals(false), "done", EntityValue::Null, true),
        (field("done").empty(), "done", EntityValue::Bool(false), true),
        (field("done").equals(null()), "done", EntityValue::Null, true),
        (null().differs(field("done")), "done", EntityValue::Bool(true), true),
        (field("done").equals(field("done")), "done", EntityValue::Bool(true), true),
        (field("done").one_of([true]), "done", EntityValue::Bool(true), true),
        (field("done").one_of([true, false]), "done", EntityValue::Null, true),
        (field("done").one_of([Formula::from(true), null()]), "done", EntityValue::Null, true),
        (field("done").one_of([field("title").empty()]), "done", EntityValue::Bool(true), true),
        (field("done").one_of([!field("title").empty()]), "done", EntityValue::Bool(true), false),
        // Dates and times.
        (field("due").equals(Formula::Today), "due", int(20_000), true),
        (field("due").at_most(Formula::Today + 7), "due", int(20_008), false),
        ((field("due") - Formula::Today).equals(3), "due", int(20_003), true),
        (field("due").above(19_999), "due", int(20_000), true),
        (field("made").above(Formula::Now), "made", int(20_000 * DAY + 6), true),
        (field("made").day().equals(Formula::Today), "made", int(20_001 * DAY - 1), true),
        (field("due").empty(), "due", int(100_000_001), true),
        // Conditions.
        (Formula::All(vec![]), "title", text("x"), true),
        (Formula::Any(vec![]), "title", text("x"), false),
        (field("done").differs(field("title").empty()), "title", text("x"), false),
    ];
    for (filter, id, value, expected) in cases {
        let said = format!("{:?} for {value:?}", filter.to_value());
        assert_eq!(shows(filter, fields([(id, value)])), expected, "{said}");
    }
}

#[test]
fn two_fields_of_a_record_can_be_compared() {
    let watched = |watchers, owner| fields([("watchers", watchers), ("owner", owner)]);
    let both = || list([reference("bob"), reference("ann")]);
    let filter = || field("watchers").contains(field("owner"));
    assert!(shows(filter(), watched(both(), reference("ann"))));
    assert!(!shows(filter(), watched(both(), reference("eve"))));
    assert!(!shows(filter(), watched(both(), EntityValue::Null)));
    let same = || field("owner").equals(field("watchers"));
    assert!(shows(same(), watched(list([reference("ann")]), reference("ann"))));
    assert!(!shows(same(), watched(both(), reference("ann"))));
    assert!(shows(same(), watched(list([]), EntityValue::Null)));
}

#[test]
fn nobody_signed_in_is_not_the_same_as_nobody_assigned() {
    let nobody = || Environment { me: None, ..environment() };
    let unassigned = || fields([("owner", EntityValue::Null)]);
    let mine = || field("owner").equals(Formula::Me);
    assert!(!shows_in(nobody(), mine(), unassigned()).unwrap());
    assert!(shows_in(nobody(), field("owner").differs(Formula::Me), unassigned()).unwrap());
    assert!(!shows_in(nobody(), field("watchers").contains(Formula::Me), unassigned()).unwrap());
    assert!(!shows_in(nobody(), field("owner").one_of([Formula::Me]), unassigned()).unwrap());
    // An id that is empty is nobody too.
    let empty = Environment { me: Some("".into()), ..environment() };
    assert!(!shows_in(empty, mine(), unassigned()).unwrap());
}

#[test]
fn the_day_of_a_time_depends_on_the_place() {
    let late = 20_000 * DAY + 23 * 3_600_000;
    let filter = || field("made").day().equals(20_001);
    let made = || fields([("made", EntityValue::Int(late))]);
    let berlin = Environment {
        time_zone: TimeZoneId::parse("Europe/Berlin").unwrap(),
        ..environment()
    };
    assert!(!shows(filter(), made()));
    assert!(shows_in(berlin, filter(), made()).unwrap());
}

#[test]
fn what_does_not_go_together_is_refused_before_any_record_is_read() {
    let mismatched = [
        field("title").above("a"),
        field("title").equals(1),
        field("title").contains(1),
        field("amount").equals("1"),
        field("amount").contains(1),
        field("due").equals(field("made")),
        field("stage").equals(field("owner")),
        field("tags").contains(field("watchers")),
        field("owner").equals(field("account")),
        field("watchers").contains(field("account")),
        field("stage").contains(field("tags")),
        field("done").one_of([1]),
        // Also without anything to compare with.
        Formula::OneOf(Box::new(field("title") + 1), vec![]),
        field("due").equals(Formula::Now),
        field("due").equals(field("seats")),
        field("stage").contains("won"),
        field("tags").equals("hot"),
        field("tags").above("hot"),
        field("stage").equals(EntityId::from("won")),
        field("owner").equals("ann"),
        field("owner").above(EntityId::from("ann")),
        field("owner").above(Formula::Me),
        field("owner").contains(Formula::Me),
        field("watchers").equals(Formula::Me),
        field("watchers").differs(Formula::Me),
        Formula::Me.equals(field("watchers")),
        Formula::Id.equals("record"),
        Formula::Id.above(EntityId::from("record")),
        Formula::Id.contains(EntityId::from("record")),
        field("above").equals(Formula::Id),
        // A box can be empty, whether it is cannot.
        field("done").empty().empty(),
        field("done").empty().equals(EntityValue::Null),
        field("done").equals(EntityValue::Null).equals(EntityValue::Null),
        field("done").one_of([EntityValue::Null]).empty(),
        (field("due") * 2).empty(),
        (field("due") + field("due")).empty(),
        (field("made") + 1).empty(),
        (field("title") + 1).empty(),
        field("title").day().empty(),
        field("due").day().empty(),
        field("title").equals("x").empty(),
        field("title").equals(Formula::Value(EntityValue::List(vec![]))),
        field("title").equals(Formula::Value(EntityValue::Bytes(vec![]))),
    ];
    for filter in mismatched {
        let said = format!("{:?}", filter.to_value());
        // It does not depend on who is looking, or a view could open today and not tomorrow.
        for me in [Some("ann".into()), None] {
            let refused = shows_in(Environment { me, ..environment() }, filter.clone(), FieldMap::new());
            assert!(matches!(refused, Err(ViewError::Filter(FormulaError::Mismatch(_)))), "{said}: {refused:?}");
        }
    }
    let mut deep = field("done");
    for _ in 0..30 {
        deep = !deep;
    }
    let refused = shows_in(environment(), deep, FieldMap::new());
    assert_eq!(refused, Err(ViewError::Filter(FormulaError::TooDeep)));
}

#[test]
fn a_condition_can_be_about_the_record_itself() {
    let record = || Formula::from(EntityId::from("record"));
    let other = || Formula::from(EntityId::from("other"));
    let shows = |filter: Formula| shows(filter, FieldMap::new());
    assert!(shows(Formula::Id.equals(record())) && shows(record().equals(Formula::Id)));
    assert!(!shows(Formula::Id.equals(other())) && !shows(other().equals(Formula::Id)));
    assert!(!shows(Formula::Id.differs(record())) && shows(Formula::Id.differs(other())));
    assert!(shows(Formula::Id.one_of([other(), record()])) && !shows(Formula::Id.one_of([other()])));
    assert!(shows(Formula::Id.equals(Formula::Id)) && !shows(Formula::Id.differs(Formula::Id)));
    assert!(!shows(Formula::Id.empty()) && !shows(Formula::Id.equals(EntityValue::Null)));

    // People find themselves among all people. Who is not signed in finds nobody.
    for (me, is_me) in [(Some("record"), true), (Some("other"), false), (None, false)] {
        let environment = || Environment { me: me.map(EntityId::from), ..environment() };
        let shows = |filter| shows_in(environment(), filter, FieldMap::new()).unwrap();
        assert_eq!(shows(Formula::Id.equals(Formula::Me)), is_me, "{me:?}");
        assert_eq!(shows(Formula::Id.differs(Formula::Me)), !is_me, "{me:?}");
    }
}

#[test]
fn a_choice_among_nothing_is_still_checked() {
    let open = |value: Formula| {
        shows_in(environment(), Formula::OneOf(Box::new(value), vec![]), FieldMap::new())
    };
    let unknown = FormulaError::UnknownField("nope".into());
    assert_eq!(open(field("nope")), Err(ViewError::Filter(unknown)));
    assert_eq!(open(field("done")), Ok(false));
}

#[test]
fn a_choice_inside_a_choice_costs_what_it_is_long() {
    // Working out the value anew for every option would take 4^22 steps.
    let mut nested = field("done");
    for _ in 0..22 {
        nested = nested.one_of([true, false, true, false]);
    }
    assert!(shows(nested, FieldMap::new()));
}
