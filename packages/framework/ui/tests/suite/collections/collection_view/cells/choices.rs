//! Picking options and records.

use super::*;

const EDITOR: &str = "deals-cell-1-1-editor";
const SEARCH: &str = "deals-cell-1-1-editor-input";

fn sheet(field: &str) -> Sheet {
    Sheet::show("table", seeing(&["title", field, "amount"]))
}

/// What the menu offers.
fn found(sheet: &Sheet) -> Vec<String> {
    let ids = (0..).map(|at| format!("{EDITOR}-list-{at}")).take_while(|id| sheet.has(id));
    ids.map(|id| sheet.says(&id)).collect()
}

/// The option that Enter picks.
fn highlighted(sheet: &Sheet) -> usize {
    let tag = sheet.tag_of(SEARCH);
    let (_, rest) = tag.split_once(&format!("aria-activedescendant=\"{EDITOR}-list-")).expect(&tag);
    let (at, _) = rest.split_once('"').expect(&tag);
    at.parse().expect(&tag)
}

fn is_picked(sheet: &Sheet, at: usize) -> bool {
    sheet.tag_of(&format!("{EDITOR}-list-{at}")).contains("aria-selected=\"true\"")
}

#[test]
fn a_menu_offers_all_options_and_begins_with_the_one_there_is() {
    let mut sheet = sheet("stage");
    sheet.set("b", "stage", text("won"));
    sheet.open(1, 1, None);
    assert_eq!(found(&sheet), ["Lead", "Won"]);
    assert_eq!((highlighted(&sheet), is_picked(&sheet, 0), is_picked(&sheet, 1)), (1, false, true));
    let tag = sheet.tag_of(SEARCH);
    for part in ["role=\"combobox\"", "aria-expanded=\"true\"", "aria-label=\"Find stage\""] {
        assert!(tag.contains(part), "{part} is not in {tag}");
    }
    let row = sheet.surface.store().try_row::<TextInput>(sheet.node(SEARCH)).unwrap().placeholder().to_owned();
    assert_eq!(row, "Find stage");
    assert!(tag.contains(&format!("aria-controls=\"{EDITOR}-list\"")), "{tag}");
    assert!(sheet.tag_of(&format!("{EDITOR}-list")).contains("role=\"listbox\""));

    // Without a value, it begins at the top.
    sheet.key(SEARCH, "Escape");
    sheet.set("b", "stage", EntityValue::Null);
    sheet.open(1, 1, None);
    assert_eq!((highlighted(&sheet), is_picked(&sheet, 0)), (0, false));
}

/// The keyboard on the screen would cover what there is to pick.
#[test]
fn a_finger_picks_without_a_keyboard() {
    let mut sheet = touched(deals(), seeing(&["title", "stage", "amount"]));
    sheet.tap(1, 1);
    assert_eq!(found(&sheet), ["Lead", "Won"]);
    assert!(!sheet.takes_focus(SEARCH));
    sheet.click(&format!("{EDITOR}-list-1"), 1, EventFlags::EMPTY);
    assert_eq!((sheet.value("b", "stage"), sheet.is_editing()), (text("won"), false));

    // Who looks for something taps the field.
    sheet.tap(1, 1);
    sheet.focus(SEARCH);
    sheet.type_in(SEARCH, "le");
    assert_eq!(found(&sheet), ["Lead"]);
    sheet.key(SEARCH, "Enter");
    assert_eq!((sheet.value("b", "stage"), sheet.is_editing()), (text("lead"), false));

    // A text has nothing to pick from.
    sheet.tap(1, 0);
    assert!(sheet.takes_focus("deals-cell-1-0-editor-input"));
}

/// A tablet can have a keyboard as well, and a mouse is never far from one.
#[test]
fn keys_and_a_mouse_go_on_in_the_search() {
    let mut tablet = touched(deals(), seeing(&["title", "stage", "amount"]));
    for command in [Command::Edit, Command::Type("w")] {
        tablet.act(|table| {
            table.select(CellAt { record: 1, field: 1 });
            assert_eq!(table.run(command), Outcome::Done);
        });
        assert!(tablet.takes_focus(SEARCH));
        tablet.key(SEARCH, "Escape");
    }
    let mut desktop = sheet("stage");
    desktop.tap(1, 1);
    assert!(desktop.takes_focus(SEARCH));
}

#[test]
fn a_letter_opens_the_menu_and_looks_for_it() {
    let mut sheet = sheet("stage");
    sheet.open(1, 1, Some("w"));
    assert_eq!(sheet.input(SEARCH), ("w".to_owned(), 1, 1));
    assert_eq!((found(&sheet), highlighted(&sheet)), (vec!["Won".to_owned()], 0));
    sheet.type_in(SEARCH, "");
    assert_eq!(found(&sheet), ["Lead", "Won"]);
    sheet.type_in(SEARCH, "wx");
    assert!(found(&sheet).is_empty());
    assert_eq!(sheet.says(&format!("{EDITOR}-list-empty")), "Nothing found");
    assert!(!sheet.tag_of(SEARCH).contains("aria-activedescendant=\"d"));
    let tag = sheet.tag_of(SEARCH);
    assert!(tag.contains("aria-expanded=\"false\"") && !tag.contains("aria-controls=\"d"), "{tag}");

    // There is nothing to pick, and the menu waits for another word.
    sheet.key(SEARCH, "ArrowDown");
    sheet.key(SEARCH, "Enter");
    assert!(sheet.is_editing());
    assert_eq!(sheet.value("b", "stage"), text("lead"));
    sheet.type_in(SEARCH, "won");
    assert!(!sheet.has(&format!("{EDITOR}-list-empty")));
    assert_eq!(found(&sheet), ["Won"]);
}

#[test]
fn keys_go_through_the_menu_and_pick() {
    let mut sheet = sheet("stage");
    sheet.open(1, 1, None);
    let asked = sheet.asks();
    let mut seen = vec![highlighted(&sheet)];
    for key in ["ArrowDown", "ArrowDown", "ArrowUp", "ArrowUp", "ArrowUp"] {
        sheet.key(SEARCH, key);
        seen.push(highlighted(&sheet));
    }
    // After the last one comes the first one.
    assert_eq!(seen, [0, 1, 0, 1, 0, 1]);
    assert_eq!(sheet.cursor(), (1, 1));
    assert_eq!(sheet.asks(), asked);
    sheet.key(SEARCH, "Enter");
    assert_eq!((sheet.value("b", "stage"), sheet.is_editing(), sheet.has(EDITOR)), (text("won"), false, false));
    assert_eq!(sheet.cursor(), (1, 1), "people see what they picked");
    assert_ne!(sheet.asks(), asked);

    // Picking what is there takes it away.
    sheet.open(1, 1, None);
    sheet.key(SEARCH, "Enter");
    assert_eq!(sheet.value("b", "stage"), EntityValue::Null);
}

#[test]
fn a_press_picks_and_leaves_the_focus_in_the_field() {
    let mut sheet = sheet("stage");
    sheet.open(1, 1, None);
    let option = format!("{EDITOR}-list-1");
    sheet.pointer(&option, InteractionEvent::PointerMove, 5.0, 5.0, EventFlags::EMPTY);
    assert_eq!(highlighted(&sheet), 1);
    let node = sheet.node(&option);
    let store = sheet.surface.store();
    assert!(store.try_row::<Interaction>(node).unwrap().keep_focus_on_press());
    sheet.click(&option, 1, EventFlags::EMPTY);
    assert_eq!((sheet.value("b", "stage"), sheet.is_editing(), sheet.cursor()), (text("won"), false, (1, 1)));
}

#[test]
fn a_keyboard_on_the_screen_picks_as_enter_does() {
    let mut sheet = sheet("stage");
    sheet.open(1, 1, Some("won"));
    let node = sheet.node(SEARCH);
    sheet.send(|batch, at| batch.push_submit(SurfaceId::ROOT, node, at, "won"));
    assert_eq!((sheet.value("b", "stage"), sheet.is_editing()), (text("won"), false));
}

#[test]
fn a_menu_for_several_stays_open() {
    let mut sheet = sheet("tags");
    sheet.open(1, 1, None);
    assert_eq!(found(&sheet), ["hot", "big"]);
    assert_eq!((is_picked(&sheet, 0), is_picked(&sheet, 1)), (true, false));
    assert!(sheet.tag_of(&format!("{EDITOR}-list")).contains("aria-multiselectable=\"true\""));
    sheet.key(SEARCH, "ArrowDown");
    sheet.key(SEARCH, "Enter");
    assert_eq!(sheet.value("b", "tags"), many(&["hot", "big"]));
    assert!(sheet.is_editing() && is_picked(&sheet, 0) && is_picked(&sheet, 1));
    assert_eq!(highlighted(&sheet), 1);
    assert!(sheet.says(EDITOR).starts_with("hotbig"), "the cell shows them at once");

    // The key that deletes a letter takes them away again, the last one first, once there is no letter.
    sheet.type_in(SEARCH, "b");
    sheet.key(SEARCH, "Backspace");
    assert_eq!(sheet.value("b", "tags"), many(&["hot", "big"]));
    sheet.type_in(SEARCH, "");
    sheet.key(SEARCH, "Backspace");
    assert_eq!(sheet.value("b", "tags"), many(&["hot"]));
    sheet.key(SEARCH, "Backspace");
    sheet.key(SEARCH, "Backspace");
    assert_eq!(sheet.value("b", "tags"), many(&[]));
    assert!(sheet.is_editing());

    let asked = sheet.asks();
    sheet.key(SEARCH, "Escape");
    assert_eq!((sheet.is_editing(), sheet.cursor()), (false, (1, 1)));
    assert_ne!(sheet.asks(), asked);
}

#[test]
fn a_single_value_is_not_taken_away_with_backspace() {
    let mut sheet = sheet("stage");
    sheet.open(1, 1, None);
    sheet.key(SEARCH, "Backspace");
    assert_eq!((sheet.value("b", "stage"), sheet.is_editing()), (text("lead"), true));
}

#[test]
fn tab_and_escape_close_without_picking() {
    for (key, to) in [("Tab", (1, 2)), ("Shift+Tab", (1, 0)), ("Escape", (1, 1)), ("GoBack", (1, 1))] {
        let mut sheet = sheet("stage");
        sheet.open(1, 1, Some("won"));
        let asked = sheet.asks();
        sheet.key(SEARCH, key);
        assert_eq!((sheet.value("b", "stage"), sheet.is_editing(), sheet.cursor()), (text("lead"), false, to), "{key}");
        assert_ne!(sheet.asks(), asked, "{key}");
    }
}

#[test]
fn a_press_elsewhere_closes_the_menu_and_keeps_the_focus_there() {
    let mut sheet = sheet("stage");
    sheet.open(1, 1, None);
    let asked = sheet.asks();
    let menu = sheet.node(&format!("{EDITOR}-menu"));
    sheet.send(|batch, at| batch.push_custom(SurfaceId::ROOT, menu, at, "close", &[]));
    assert_eq!((sheet.is_editing(), sheet.has(EDITOR)), (false, false));
    assert_eq!(sheet.asks(), asked);
}

#[test]
fn records_are_found_by_name() {
    let mut sheet = sheet("owner");
    sheet.open(1, 1, Some("b"));
    assert_eq!(found(&sheet), ["Ann Bell", "Bob Carr"]);
    sheet.type_in(SEARCH, "bob");
    assert_eq!(found(&sheet), ["Bob Carr"]);
    sheet.key(SEARCH, "Enter");
    assert_eq!(sheet.value("b", "owner"), EntityValue::Ref("bob".into()));
    assert_eq!(sheet.says("deals-cell-1-1"), "Bob Carr");
}

/// Ten thousand people `p0` to `p9999` that are called `Person 0` and so on.
struct Crowd(Rc<Cell<usize>>);

impl Names for Crowd {
    fn name(&self, _: &str, id: &EntityId) -> Option<String> {
        Some(format!("Person {}", &id.as_str()[1..]))
    }

    fn find(&self, _: &str, _: &str) -> Option<EntityId> {
        None
    }

    fn search(&self, _: &str, text: &str, limit: usize) -> Vec<(EntityId, String)> {
        self.0.set(self.0.get().max(limit));
        let people = (0..10_000).map(|at| (format!("p{at}").as_str().into(), format!("Person {at}")));
        people.filter(|(_, name)| name.contains(text)).take(limit).collect()
    }
}

#[test]
fn a_long_list_draws_only_what_is_seen_and_begins_at_the_value() {
    let mut sheet = sheet("owner");
    let asked_for = Rc::new(Cell::new(0));
    let (rules, crowd) = (sheet.rules, Rc::new(Crowd(Rc::clone(&asked_for))));
    sheet.act(|_| rules.set(Rules { names: crowd, ..Rules::default() }));
    sheet.set("b", "owner", EntityValue::Ref("p60".into()));
    sheet.open(1, 1, None);
    sheet.frame();
    assert_eq!(asked_for.get(), 100, "no more than people read through");
    let drawn = |sheet: &Sheet| (0..200).filter(|at| sheet.has(&format!("{EDITOR}-list-{at}"))).collect::<Vec<_>>();
    assert!(drawn(&sheet).contains(&60) && drawn(&sheet).len() < 40, "{:?}", drawn(&sheet));
    assert_eq!((highlighted(&sheet), is_picked(&sheet, 60)), (60, true));

    // Another search begins at the top again.
    sheet.type_in(SEARCH, "99");
    sheet.frame();
    assert_eq!(highlighted(&sheet), 0);
    assert!(drawn(&sheet).contains(&0) && drawn(&sheet).len() < 40, "{:?}", drawn(&sheet));
    assert_eq!(sheet.says(&format!("{EDITOR}-list-0")), "Person 99");

    // The one before the first one is the last one, and the menu goes there.
    sheet.key(SEARCH, "ArrowUp");
    sheet.frame();
    assert_eq!(highlighted(&sheet), 99);
    assert!(drawn(&sheet).contains(&99), "{:?}", drawn(&sheet));
}

/// The window can be too low for all of them, as with a keyboard on the screen.
#[test]
fn a_menu_without_room_scrolls() {
    let mut sheet = sheet("stage");
    sheet.open(1, 1, None);
    let list = format!("{EDITOR}-list");
    let height = |sheet: &Sheet| {
        let store = sheet.surface.store();
        store.try_row::<nativeview_tables::tables::Layout>(sheet.node(&list)).expect("a list").height()
    };
    assert_eq!(height(&sheet), nativeview_store::Length::points(64.0));
    sheet.resize(&format!("{list}-room"), 224.0, 40.0);
    assert_eq!(height(&sheet), nativeview_store::Length::points(40.0));
    sheet.resize(&format!("{list}-room"), 224.0, 64.0);
    assert_eq!(height(&sheet), nativeview_store::Length::points(64.0));
}

/// Somebody can delete people while others look for them.
#[test]
fn what_enter_picks_is_always_there() {
    let mut sheet = sheet("owner");
    sheet.open(1, 1, None);
    sheet.key(SEARCH, "ArrowDown");
    assert_eq!((found(&sheet).len(), highlighted(&sheet)), (2, 1));
    struct Alone;
    impl Names for Alone {
        fn name(&self, _: &str, _: &EntityId) -> Option<String> { Some("Ann Bell".to_owned()) }
        fn find(&self, _: &str, _: &str) -> Option<EntityId> { None }
        fn search(&self, _: &str, _: &str, _: usize) -> Vec<(EntityId, String)> {
            vec![("ann".into(), "Ann Bell".to_owned())]
        }
    }
    let rules = sheet.rules;
    sheet.act(|_| rules.set(Rules { names: Rc::new(Alone), ..Rules::default() }));
    assert_eq!((found(&sheet).len(), highlighted(&sheet)), (1, 0));
}
