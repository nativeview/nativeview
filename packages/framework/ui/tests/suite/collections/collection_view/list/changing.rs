//! How people change records, and what comes in between.

use super::*;

#[test]
fn a_box_is_checked_without_opening_the_record() {
    let mut phone = Phone::new(seeing(&["done", "title", "amount"]));
    let html = phone.html();
    assert_eq!(html.matches("role=\"checkbox\"").count(), 5);
    phone.tap("deals-line-1-check");
    assert_eq!(phone.act(|table| table.value(&"b".into(), "done")), EntityValue::Bool(true));
    assert_eq!((phone.opened(), phone.selected()), (String::new(), Vec::new()));
}

#[test]
fn the_keyboard_checks_boxes_too() {
    let mut phone = Phone::new(ViewSpec { fields: ["title", "done", "amount"].map(str::to_owned).to_vec(), ..deep() });
    // One that nobody ever checked has no value.
    let done = |phone: &mut Phone, id: &str| {
        phone.act(|table| table.value(&id.into(), "done")) == EntityValue::Bool(true)
    };
    assert_eq!(phone.labels()[1], "A, Done Not checked, Amount 10");
    phone.keys("ArrowDown ArrowDown Space");
    assert_eq!((done(&mut phone, "a"), phone.opened()), (true, String::new()));
    assert_eq!(phone.labels()[1], "A, Done Checked, Amount 10");
    phone.keys("Enter");
    assert_eq!(phone.opened(), "a");
    // All that are selected become what the first one becomes, and one undo takes it back.
    phone.keys("Shift+ArrowDown Shift+ArrowDown Space");
    assert_eq!(["a", "b", "e"].map(|id| done(&mut phone, id)), [false, false, false]);
    phone.keys("Space");
    assert_eq!(["a", "b", "e"].map(|id| done(&mut phone, id)), [true, true, true]);
    phone.keys("Meta+z");
    assert_eq!(["a", "b", "e"].map(|id| done(&mut phone, id)), [false, false, false]);
    // On a heading it still closes the group, and where nobody may check it, it opens the record.
    phone.keys("Home Space");
    assert_eq!(phone.lines(), "Lead Won C D");
    rules(&mut phone, |rules| *rules = Rules::read_only());
    phone.keys("ArrowDown ArrowDown Space");
    assert_eq!((phone.opened().as_str(), done(&mut phone, "c")), ("c", false));
}

#[test]
fn everything_can_be_selected_from_anywhere() {
    let mut phone = Phone::new(deep());
    phone.keys("ArrowDown");
    assert_eq!(phone.cursor(), "deals-line-0");
    phone.keys("Meta+a");
    assert_eq!(phone.selected().len(), 5);
    let html = phone.html();
    let footer = &html[html.find(&marker("deals-footer")).unwrap()..];
    assert!(footer.contains(">5<") && footer.contains("selected") && !footer.contains("cells"), "{footer}");
    phone.keys("Delete");
    assert_eq!(phone.act(|table| table.view().read(|view| view.root().len())), Some(0));
    phone.keys("Meta+z");
    assert_eq!(phone.lines(), "Lead A B E Won C D");

    // Where no record is shown, people stay on the heading.
    for stage in ["lead", "won"] {
        phone.act(|table| table.set_open(&[text(stage)], false));
    }
    phone.keys("End");
    assert_eq!(phone.cursor(), "deals-line-1");
    phone.keys("Meta+a");
    assert_eq!((phone.cursor().as_str(), phone.selected()), ("deals-line-1", vec![]));
}

#[test]
fn a_new_record_gets_its_name_in_the_list() {
    let mut phone = Phone::new(deep());
    phone.tap("deals-add-4");
    assert_eq!(phone.lines(), "Lead A B E Won C D Untitled");
    assert!(phone.has("deals-title-editor-input"));
    phone.type_text("Fjord");
    phone.key("deals-title-editor-input", "Enter");
    assert_eq!((phone.lines().as_str(), phone.selected()), ("Lead A B E Won C D Fjord", vec![7]));
    assert!(!phone.has("deals-title-editor"));
    assert_eq!(phone.opened(), "");

    // The editor of a closed group opens it.
    phone.tap("deals-line-0");
    phone.tap("deals-add-0");
    assert_eq!(phone.lines(), "Lead A B E Untitled Won C D Fjord");
    phone.key("deals-title-editor-input", "Escape");
    assert_eq!(phone.lines(), "Lead A B E Untitled Won C D Fjord");

    // With the keyboard, next to where people are.
    phone.keys("End Meta+Enter");
    assert!(phone.has("deals-title-editor-input"));
    phone.type_text("Glade");
    // A click elsewhere keeps what was typed.
    phone.tap("deals-line-1");
    assert_eq!((phone.lines().as_str(), phone.opened().as_str()), ("Lead A B E Untitled Won C D Fjord Glade", "a"));

    // Without groups, there is a line below the others.
    phone.act(|table| table.spec().with_mut(|spec| spec.groups.clear()));
    phone.keys("End");
    assert_eq!(phone.cursor(), "deals-add");
    phone.keys("Enter");
    assert!(phone.has("deals-title-editor-input"));
    phone.key("deals-title-editor-input", "Escape");
    phone.tap("deals-add");
    assert!(phone.has("deals-title-editor-input"));
    phone.key("deals-title-editor-input", "Escape");
    rules(&mut phone, |rules| rules.add = false);
    assert!(!phone.has("deals-add"));
    phone.keys("Meta+Enter");
    assert!(!phone.has("deals-title-editor-input"));
}

/// The server gives it another id meanwhile. The field stays the same, with the cursor in it and the keyboard below.
#[test]
fn a_new_record_keeps_its_field_when_the_server_names_it() {
    const FIELD: &str = "deals-title-editor-input";
    let mut phone = Phone::new(deep());
    phone.tap("deals-add-0");
    phone.type_text("Oslo");
    let field = phone.node(FIELD);
    phone.confirm("n");
    assert_eq!(phone.act(|table| table.editing()).map(|edit| edit.record), Some("n".into()));
    assert_eq!(phone.node(FIELD), field);
    phone.key(FIELD, "Enter");
    assert_eq!(phone.act(|table| table.value(&"n".into(), "title")), text("Oslo"));
    // From now on, it is known by that id.
    phone.tap("deals-line-4");
    assert_eq!(phone.opened(), "n");
}

/// The first one in an empty list with groups, too.
#[test]
fn an_empty_list_gets_a_record_with_a_name() {
    let mut phone = Phone::new(ViewSpec { groups: vec![Group::new("owner")], ..seeing(&["done", "title"]) });
    phone.act(|table| table.collection().delete(["a", "b", "c", "d", "e"].map(Into::into)).unwrap());
    phone.tap("deals-add");
    assert_eq!(phone.act(|table| table.problem()), None);
    assert!(phone.has("deals-title-editor-input"));
}

#[test]
fn a_new_record_is_named_even_if_its_first_field_is_another() {
    let mut phone = Phone::new(seeing(&["done", "amount", "title"]));
    phone.tap("deals-add");
    // A number names nothing here, but it is what the view shows first.
    assert_eq!(phone.act(|table| table.editing().map(|edit| edit.field)).as_deref(), Some("amount"));
    phone.key("deals-title-editor-input", "Escape");
    // A field that the list cannot edit in its place is not left open.
    phone.act(|table| {
        table.select(CellAt { record: 0, field: 2 });
        table.edit(None);
    });
    assert_eq!(phone.act(|table| table.editing()), None);
}

#[test]
fn a_swipe_shows_delete() {
    let mut phone = Phone::new(seeing(&["title", "amount"]));
    // The row stays under the finger.
    phone.hold(1, TOUCH, -40.0);
    assert!((phone.pulled(1) + 40.0).abs() < 12.0, "{}", phone.pulled(1));
    phone.touch("deals-line-1-front", InteractionEvent::PointerUp, TOUCH, 160.0);
    phone.settle();
    assert_eq!(phone.pulled(1), 0.0, "not far enough");
    phone.pull(1, TOUCH, -90.0);
    assert!(phone.pulled(1) < -70.0, "{}", phone.pulled(1));
    // The press that ends a swipe is none. The next one closes the row.
    phone.tap("deals-line-1");
    assert_eq!(phone.opened(), "");
    phone.settle();
    phone.tap("deals-line-1");
    phone.settle();
    assert_eq!((phone.pulled(1), phone.opened().as_str()), (0.0, ""));
    phone.tap("deals-line-1");
    assert_eq!(phone.opened(), "b");

    phone.pull(2, TOUCH, -90.0);
    phone.tap("deals-delete-2");
    assert_eq!(phone.lines(), "A B D E");
    // What was selected still is.
    assert_eq!((phone.selected(), phone.opened().as_str()), (vec![1], ""));
    phone.keys("Meta+z");
    assert_eq!(phone.lines(), "A B C D E");
    assert_eq!(phone.pulled(2), 0.0);
}

#[test]
fn only_one_line_is_pulled_aside() {
    let mut phone = Phone::new(seeing(&["title", "amount"]));
    phone.pull(1, TOUCH, -90.0);
    phone.pull(3, TOUCH, -90.0);
    assert_eq!(phone.pulled(1), 0.0);
    assert!(phone.pulled(3) < -70.0);
    // Its boxes and buttons and those of all others are covered until it is back.
    let style = |phone: &Phone, line: usize| phone.surface.store().children(phone.node(&format!("deals-line-{line}-front"))).len();
    let covered = [0, 1, 3].map(|line| style(&phone, line));
    // A tap elsewhere closes it and does nothing else.
    phone.tap("deals-line-0");
    phone.settle();
    assert_eq!((phone.pulled(3), phone.opened().as_str(), phone.selected()), (0.0, "", vec![]));
    assert_eq!([0, 1, 3].map(|line| style(&phone, line) + 1), covered);
    // A mouse selects text or drags elsewhere, and has other ways to delete.
    phone.pull(3, MOUSE, -90.0);
    assert_eq!(phone.pulled(3), 0.0);
    // Nothing is on the other side.
    phone.pull(3, TOUCH, 90.0);
    assert_eq!(phone.pulled(3), 0.0);
    rules(&mut phone, |rules| rules.delete = false);
    assert!(!phone.has("deals-delete-3"));
    phone.pull(3, TOUCH, -90.0);
    assert_eq!(phone.pulled(3), 0.0);
}

/// Nothing in any line can be pressed while a record is aside. That ends when the record goes.
#[test]
fn a_record_that_goes_while_it_is_aside_leaves_the_others_free() {
    let mut phone = Phone::new(seeing(&["done", "title", "amount"]));
    let parts = |phone: &Phone| phone.surface.store().children(phone.node("deals-line-0-front")).len();
    let free = parts(&phone);
    phone.pull(2, TOUCH, -90.0);
    assert_eq!(parts(&phone), free + 1);
    phone.tap("deals-delete-2");
    assert_eq!((phone.lines().as_str(), parts(&phone)), ("A B D E", free));
    phone.tap("deals-line-0");
    assert_eq!(phone.opened(), "a", "there is nothing to close first");
    // Others can delete it too.
    phone.pull(1, TOUCH, -90.0);
    phone.store.delete_raw("deals", "b");
    phone.frame();
    assert_eq!((phone.lines().as_str(), parts(&phone)), ("A D E", free));
}

#[test]
fn a_press_anywhere_closes_what_is_aside_and_does_nothing_else() {
    let mut phone = Phone::new(ViewSpec { groups: vec![Group::new("tags")], ..seeing(&["title", "amount"]) });
    phone.act(|table| table.set(&"a".into(), "tags", &EntityValue::List(vec![text("hot"), text("big")])));
    assert_eq!(phone.lines(), "hot A B C D E big A");
    phone.pull(2, TOUCH, -90.0);
    phone.tap("deals-add-0");
    phone.settle();
    assert_eq!((phone.lines().as_str(), phone.pulled(2)), ("hot A B C D E big A", 0.0));
    phone.tap("deals-add-0");
    assert_eq!(phone.lines(), "hot A B C D E Untitled big A");
    phone.key("deals-title-editor-input", "Escape");
    // A record that is in two groups is in two lines, and one of them is aside.
    phone.pull(1, TOUCH, -90.0);
    phone.pull(8, TOUCH, -90.0);
    assert_eq!(phone.pulled(1), 0.0);
    assert!(phone.pulled(8) < -70.0);
}

#[test]
fn scrolling_closes_what_was_pulled_aside() {
    let mut phone = long(200);
    phone.pull(3, TOUCH, -90.0);
    assert!(phone.pulled(3) < -70.0);
    phone.scroll(40.0);
    phone.settle();
    assert_eq!(phone.pulled(3), 0.0);
}

#[test]
fn screen_readers_can_delete_without_a_swipe() {
    let mut phone = Phone::new(seeing(&["title", "amount"]));
    let delete = phone.tag("deals-delete-0");
    assert_eq!((attribute(&delete, "role"), attribute(&delete, "aria-label")), ("button".into(), "Delete A".into()));
    let html = phone.html();
    let place = |id: &str| html.find(&marker(id)).unwrap();
    assert!(place("deals-line-0-front") < place("deals-delete-0"), "after the record itself");
    phone.tap("deals-delete-0");
    assert_eq!(phone.lines(), "B C D E");
}

#[test]
fn a_record_can_go_at_any_time() {
    let mut phone = Phone::new(deep());
    // While a finger is on it.
    phone.touch("deals-line-1", InteractionEvent::PointerDown, TOUCH, 200.0);
    phone.store.delete_raw("deals", "a");
    phone.frame();
    assert_eq!((phone.lines().as_str(), phone.opened().as_str()), ("Lead B E Won C D", ""));
    // While it is pulled aside.
    phone.hold(1, TOUCH, -60.0);
    phone.store.delete_raw("deals", "b");
    phone.settle();
    assert_eq!((phone.lines().as_str(), phone.pulled(1)), ("Lead E Won C D", 0.0));
    // While it is edited.
    phone.act(|table| {
        table.select(CellAt { record: 0, field: 0 });
        table.edit(None);
    });
    phone.type_text("Elm");
    assert!(phone.has("deals-title-editor-input"));
    phone.store.delete_raw("deals", "e");
    phone.frame();
    assert!(!phone.has("deals-title-editor-input"));
    assert_eq!(phone.lines(), "Lead Won C D");
    phone.keys("ArrowDown");
    assert_ne!(phone.cursor(), "");
}

#[test]
fn a_group_can_close_around_an_edit() {
    let mut phone = Phone::new(deep());
    phone.act(|table| {
        table.select(CellAt { record: 1, field: 0 });
        table.edit(None);
    });
    phone.type_text("Birch");
    phone.tap("deals-line-0");
    assert!(!phone.has("deals-title-editor-input"));
    assert_eq!(phone.act(|table| table.editing()), None);
    phone.tap("deals-line-0");
    assert_eq!(phone.lines(), "Lead A Birch E Won C D");
}

#[test]
fn an_edit_ends_when_people_scroll_it_away() {
    let mut phone = long(200);
    phone.act(|table| {
        table.select(CellAt { record: 0, field: 0 });
        table.edit(None);
    });
    phone.type_text("First");
    phone.scroll(4_000.0);
    phone.frame();
    assert_eq!(phone.act(|table| table.editing()), None);
    assert_eq!(phone.act(|table| table.value(&"r00000".into(), "title")), text("First"));
}

/// The scroller has some lines more than people see, and headings stay above them.
#[test]
fn an_edit_behind_a_heading_ends_too() {
    let mut phone = long(200);
    phone.act(|table| table.spec().with_mut(|spec| spec.groups = vec![Group::new("stage")]));
    phone.act(|table| {
        table.select(CellAt { record: 0, field: 0 });
        table.edit(None);
    });
    // Below the headings of two empty groups and of its own, each 62 pixels high: from 186 to 248, the middle is at 217.
    phone.scroll(150.0);
    assert!(phone.act(|table| table.editing()).is_some(), "the heading ends at 212, more than half is still there");
    phone.scroll(160.0);
    assert!(phone.act(|table| table.editing()).is_none(), "the heading ends at 222");
    assert!(phone.has("deals-line-3"), "the scroller still has it");
}

#[test]
fn nothing_glides_if_people_do_not_want_that() {
    let traits = TraitOverrides::new().with::<ReducedMotion>(true);
    let mut phone = Phone::with(seeing(&["title", "amount"]), traits, CollectionLook::default());
    phone.hold(1, TOUCH, -60.0);
    assert!(phone.pulled(1) < -40.0, "a finger still moves it");
    phone.touch("deals-line-1-front", InteractionEvent::PointerUp, TOUCH, 140.0);
    for _ in 0..2 {
        phone.now_us += 16_000;
        phone.sheet.surface.tick(phone.sheet.now_us / 1_000);
        phone.frame();
    }
    assert_eq!(phone.pulled(1), -88.0);
}

/// Larger texts need a larger button, and what the system covers is no place for one.
#[test]
fn the_button_behind_a_record_is_as_wide_as_it_has_to_be() {
    let traits = TraitOverrides::new()
        .with::<ReducedMotion>(true)
        .with::<SafeAreaInsets>(SafeAreaInsets::new(0.0, 44.0, 21.0, 0.0))
        .with::<ContainerSize>(ContainerSize::new(390.0, 700.0));
    let mut phone = Phone::with(seeing(&["title", "amount"]), traits, CollectionLook::default());
    phone.pull(1, TOUCH, -140.0);
    assert_eq!(phone.pulled(1), -132.0);
}
