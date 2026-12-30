//! Records are moved, as when people drag them to another place.

use std::collections::BTreeMap;

use super::*;

/// The records with these titles, each from the group it stands in.
fn picked(sheet: &Sheet, titles: &[&str]) -> Vec<Moved> {
    sheet.act(|table| untrack(|| {
        let mut picked = Vec::new();
        for at in 0..table.lines() {
            let found = table.line(at, |shown, line| match line {
                Line::Record { id, .. } => Some(Moved { record: id.clone(), from: shown.outline.path(shown.view, at) }),
                Line::Heading { .. } => None,
            });
            picked.extend(found.flatten());
        }
        let title = |moved: &Moved| table.value(&moved.record, "title").as_str().unwrap_or_default().to_owned();
        picked.retain(|moved| titles.contains(&title(moved).as_str()));
        picked
    }))
}

fn drop_in(sheet: &Sheet, moved: &[Moved], group: &[EntityValue], before: Option<&str>) -> bool {
    let before = before.map(EntityId::from);
    let to = place_at(group, before.as_ref());
    let can = sheet.act(|table| table.can_place(moved, to));
    let done = sheet.act(|table| table.place(moved, to));
    assert_eq!(can, done, "what people drag shows whether it can be dropped");
    done
}

#[test]
fn a_record_goes_to_another_group_and_stays_selected() {
    let sheet = Sheet::new(by_stage());
    sheet.click(1, 1);
    let moved = sheet.act(UseTable::selected_records);
    assert_eq!(moved, picked(&sheet, &["B"]));
    assert!(drop_in(&sheet, &moved, &[text("won")], None));
    assert_eq!(sheet.lines(), "lead (2) | A 10 | E 50 | won (3) | B 20 | C 30 | D 40");
    assert_eq!((sheet.selected().as_str(), sheet.problem()), ("B.amount", None));
    sheet.undo();
    assert_eq!(sheet.lines(), "lead (3) | A 10 | B 20 | E 50 | won (2) | C 30 | D 40");
    assert_eq!(sheet.selected(), "B.amount");
}

#[test]
fn several_records_go_in_one_step() {
    let sheet = Sheet::new(by_stage());
    sheet.drag((1, 0), (3, 0));
    let moved = sheet.act(UseTable::selected_records);
    assert_eq!(moved, picked(&sheet, &["B", "E", "C"]));
    assert!(drop_in(&sheet, &moved, &[text("lead")], None));
    assert_eq!(sheet.lines(), "lead (4) | A 10 | B 20 | C 30 | E 50 | won (1) | D 40");
    sheet.undo();
    assert_eq!(sheet.lines(), "lead (3) | A 10 | B 20 | E 50 | won (2) | C 30 | D 40");
}

#[test]
fn a_record_without_a_value_gets_one_and_loses_it() {
    let sheet = Sheet::new(by_stage());
    let moved = picked(&sheet, &["A"]);
    assert!(drop_in(&sheet, &moved, &[EntityValue::Null], None));
    assert_eq!(sheet.lines(), "lead (2) | B 20 | E 50 | won (2) | C 30 | D 40 | none (1) | A 10");
    let moved = picked(&sheet, &["A"]);
    assert!(drop_in(&sheet, &moved, &[text("won")], None));
    assert_eq!(sheet.lines(), "lead (2) | B 20 | E 50 | won (3) | A 10 | C 30 | D 40");
}

#[test]
fn a_record_that_is_dropped_where_it_was_changes_nothing() {
    let sheet = Sheet::new(by_stage());
    let before = sheet.lines();
    sheet.click(0, 0);
    assert!(drop_in(&sheet, &picked(&sheet, &["A"]), &[text("lead")], None));
    assert_eq!((sheet.lines(), sheet.problem()), (before, None));
    // There is nothing to take back.
    assert_eq!(sheet.surface.run(|| sheet.table.collection().undo()), Ok(false));
}

#[test]
fn a_record_leaves_only_the_group_it_was_taken_from() {
    let sheet = Sheet::new(ViewSpec { groups: vec![Group::new("tags")], ..seeing(&["title"]) });
    let tags = |tags: &[&str]| EntityValue::List(tags.iter().map(|tag| text(tag)).collect());
    sheet.act(|table| {
        table.set(&"a".into(), "tags", &tags(&["hot"]));
        table.set(&"b".into(), "tags", &tags(&["hot", "big"]));
    });
    assert_eq!(sheet.lines(), "hot (2) | A | B | big (1) | B | none (3) | C | D | E");
    let from_hot = picked(&sheet, &["B"]).into_iter().filter(|moved| moved.from == [text("hot")]).collect::<Vec<_>>();
    assert!(drop_in(&sheet, &from_hot, &[text("big")], None));
    assert_eq!(sheet.lines(), "hot (1) | A | big (1) | B | none (3) | C | D | E", "it was big already");
    let from_hot = picked(&sheet, &["A"]);
    assert!(drop_in(&sheet, &from_hot, &[text("big")], None));
    assert_eq!(sheet.lines(), "hot (0) | big (2) | A | B | none (3) | C | D | E");
}

/// Those without a tag are a group, too. Whoever goes there loses all of them.
#[test]
fn a_record_that_goes_to_those_without_a_tag_has_none() {
    let sheet = Sheet::new(ViewSpec { groups: vec![Group::new("tags")], ..seeing(&["title"]) });
    let tags = EntityValue::List(vec![text("hot"), text("big")]);
    sheet.act(|table| table.set(&"b".into(), "tags", &tags));
    let from_hot = picked(&sheet, &["B"]).into_iter().take(1).collect::<Vec<_>>();
    assert!(drop_in(&sheet, &from_hot, &[EntityValue::Null], None));
    assert_eq!(sheet.lines(), "hot (0) | big (0) | none (5) | A | B | C | D | E");
}

#[test]
fn what_people_cannot_change_does_not_move() {
    let sheet = Sheet::new(by_stage());
    let before = sheet.lines();
    let fields = BTreeMap::from([("stage".to_owned(), EditOn::NEVER)]);
    sheet.act(|_| sheet.rules.set(Rules { fields, ..Rules::default() }));
    assert!(!drop_in(&sheet, &picked(&sheet, &["A", "B"]), &[text("won")], None));
    assert_eq!((sheet.lines(), sheet.problem()), (before.clone(), Some(Problem::Refused(2))));
    // Somebody deleted it while it was in the air.
    sheet.act(|_| sheet.rules.set(Rules::default()));
    let gone = Moved { record: "gone".into(), from: vec![text("lead")] };
    assert!(!drop_in(&sheet, &[gone], &[text("won")], None));
    assert_eq!(sheet.problem(), Some(Problem::Failed(PlaceError::NoRecord("gone".into()).into())));
    assert!(!drop_in(&sheet, &picked(&sheet, &["A"]), &[text("lost")], None), "there is no such stage");
    assert_eq!(sheet.lines(), before);
}

#[test]
fn what_people_type_is_kept_when_they_move_something() {
    let sheet = Sheet::new(by_stage());
    sheet.click(0, 0);
    sheet.press("Enter");
    sheet.enter("Alder");
    assert!(drop_in(&sheet, &picked(&sheet, &["A"]), &[text("won")], None));
    assert_eq!(sheet.lines(), "lead (2) | B 20 | E 50 | won (3) | Alder 10 | C 30 | D 40");
    assert_eq!(sheet.editor(), None);
}

#[test]
fn a_record_that_goes_below_a_closed_one_opens_it() {
    let nested = ViewSpec { nest: Some("above".to_owned()), ..seeing(&["title"]) };
    let sheet = Sheet::nested(nested, &[("b", "a")]);
    sheet.act(|table| table.set_record_open(&"a".into(), false));
    assert_eq!(sheet.lines(), "A | C | D | E");
    let (a, b) = (EntityId::from("a"), EntityId::from("b"));
    let to = Place { below: Some(&a), before: Some(&b), ..Place::default() };
    let moved = picked(&sheet, &["D"]);
    assert!(sheet.act(|table| table.place(&moved, to)));
    assert_eq!(sheet.lines(), "A | B | D | C | E");
    // Nothing stands below itself.
    let d = EntityId::from("d");
    let moved = picked(&sheet, &["A"]);
    assert!(!sheet.act(|table| table.place(&moved, Place { below: Some(&d), ..Place::default() })));
    assert_eq!(sheet.problem(), Some(Problem::Failed(PlaceError::Circle(a).into())));
}

#[test]
fn several_records_go_to_an_outer_group_and_keep_their_inner_ones() {
    let groups = vec![Group::new("stage"), Group { hide_empty: true, ..Group::new("done") }];
    let sheet = Sheet::new(ViewSpec { groups, ..seeing(&["title"]) });
    sheet.act(|table| table.set(&"b".into(), "done", &EntityValue::Bool(true)));
    let moved = picked(&sheet, &["A", "B"]);
    assert!(drop_in(&sheet, &moved, &[text("won")], None));
    let stage = |table: UseTable, id: &str, field| table.value(&id.into(), field);
    sheet.act(|table| untrack(|| {
        assert_eq!((stage(table, "a", "stage"), stage(table, "b", "stage")), (text("won"), text("won")));
        assert_ne!(stage(table, "a", "done"), stage(table, "b", "done"));
    }));
    sheet.undo();
    assert_eq!(picked(&sheet, &["A", "B"]), moved);
}

#[test]
fn the_selected_records_go_up_and_down_where_people_set_the_order() {
    let sheet = Sheet::by_hand(by_stage());
    assert_eq!(sheet.lines(), "lead (3) | A 10 | B 20 | E 50 | won (2) | C 30 | D 40");
    sheet.click(2, 1);
    assert_eq!(sheet.press("Alt+Shift+ArrowUp"), Outcome::Done);
    assert_eq!(sheet.lines(), "lead (3) | A 10 | E 50 | B 20 | won (2) | C 30 | D 40");
    assert_eq!(sheet.selected(), "E.amount");
    assert_eq!(sheet.press("Alt+Shift+ArrowUp"), Outcome::Done);
    assert_eq!(sheet.press("Alt+Shift+ArrowUp"), Outcome::Done);
    assert_eq!(sheet.lines(), "lead (3) | E 50 | A 10 | B 20 | won (2) | C 30 | D 40", "it stays in its group");
    sheet.undo();
    assert_eq!(sheet.lines(), "lead (3) | A 10 | E 50 | B 20 | won (2) | C 30 | D 40", "each step is taken back alone");
    sheet.drag((0, 0), (1, 0));
    assert_eq!(sheet.press("Alt+Shift+ArrowDown"), Outcome::Done);
    assert_eq!(sheet.lines(), "lead (3) | B 20 | A 10 | E 50 | won (2) | C 30 | D 40");
    assert_eq!(sheet.selected(), "A.title [A E] [title]");
}

#[test]
fn a_sorted_view_has_no_places_to_go_up_and_down() {
    let sheet = Sheet::by_hand(sorted("title"));
    sheet.click(1, 0);
    assert_eq!(sheet.press("Alt+Shift+ArrowUp"), Outcome::Ignored);
    // One without an order of its own neither.
    let sheet = Sheet::plain();
    sheet.click(1, 0);
    assert_eq!(sheet.press("Alt+Shift+ArrowUp"), Outcome::Ignored);
    let empty = Sheet::by_hand(ViewSpec { filter: Some(field("title").equals("nothing")), ..by_stage() });
    assert_eq!(empty.press("Alt+Shift+ArrowDown"), Outcome::Ignored);
}

#[test]
fn a_menu_knows_whether_records_can_go_up_or_down() {
    let can = |sheet: &Sheet, titles: &[&str]| {
        let moved = picked(sheet, titles);
        [true, false].map(|up| sheet.act(|table| table.can_step(&moved, up)))
    };
    let sheet = Sheet::by_hand(by_stage());
    for (titles, expected) in [
        (&["A"][..], [false, true]),
        (&["B"], [true, true]),
        (&["E"], [true, false]),
        (&["A", "B"], [false, true]),
        (&["B", "E"], [true, false]),
        (&["A", "B", "E"], [false, false]),
        // One can go up in its own group.
        (&["A", "D"], [true, true]),
        (&[], [false, false]),
    ] {
        assert_eq!(can(&sheet, titles), expected, "{titles:?}");
    }
    // The first one below another cannot go in front of that.
    let nested = ViewSpec { nest: Some("above".to_owned()), ..seeing(&["title"]) };
    let sheet = Sheet::of(nested, &[("c", "a"), ("d", "a")], vec![Field::new("place", FieldType::Rank)]);
    assert_eq!((can(&sheet, &["C"]), can(&sheet, &["D"])), ([false, true], [true, false]));
    sheet.act(|_| sheet.rules.with_mut(|rules| rules.fields = BTreeMap::from([("place".to_owned(), EditOn::NEVER)])));
    assert_eq!(can(&sheet, &["C"]), [false, false], "nobody may change the order");
    assert_eq!(can(&Sheet::new(by_stage()), &["B"]), [false, false], "there is no order to change");
}
