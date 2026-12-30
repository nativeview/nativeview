//! The keyboard on a board.

use super::*;

#[test]
fn the_keys_go_on_from_a_heading_that_people_tap() {
    let mut board = board();
    board.tap("deals-card-2");
    board.settle();
    board.tap("deals-line-4");
    board.settle();
    assert_eq!(board.here(), "line-4");
    board.press("ArrowDown");
    assert_eq!((board.here().as_str(), board.selected()), ("line-5", vec![5]));
    assert_eq!(board.stages(), "lead: A B E | won: C D", "a tap on a heading hides nothing");
}

#[test]
fn people_go_through_a_stage_and_from_stage_to_stage() {
    let mut board = board();
    let mut goes = |keys: &str, to: &str| {
        board.press(keys);
        assert_eq!(board.here(), to, "{keys}");
    };
    goes("ArrowDown", "line-1");
    goes("ArrowUp", "line-0");
    goes("ArrowUp", "line-0");
    goes("ArrowRight", "line-4");
    goes("ArrowDown ArrowDown", "line-6");
    goes("ArrowDown", "new-4");
    goes("ArrowDown", "new-4");
    goes("ArrowLeft", "line-3");
    goes("Meta+ArrowDown", "new-0");
    goes("Meta+ArrowUp", "line-0");
    goes("End", "line-4");
    goes("ArrowRight", "line-4");
    goes("Home", "line-0");
    goes("ArrowLeft", "line-0");
}

/// `E` is the third card of its stage, and the next one has only two and the line that adds one.
#[test]
fn a_short_stage_on_the_way_does_not_change_the_place() {
    let mut spec = stages();
    spec.groups = vec![Group::new("owner")];
    let mut board = drawn(1_000.0, deals(), spec, "en-US", CollectionLook::default());
    let rows = [("a", 5), ("b", 1), ("c", 4)].into_iter().flat_map(|(owner, count)| {
        (0..count).map(move |at| {
            let id = format!("{owner}{at}");
            row(&id, &[("title", text(&id)), ("owner", EntityValue::Ref(owner.into()))])
        })
    });
    board.get(rows, 2, true);
    board.settle();
    // Lines: a 0 to 5, b 6 and 7, c 8 to 12.
    board.press("ArrowDown ArrowDown ArrowDown ArrowDown");
    assert_eq!(board.here(), "line-4");
    board.press("ArrowRight");
    assert_eq!(board.here(), "new-6");
    board.press("ArrowRight");
    assert_eq!(board.here(), "line-12");
    board.press("ArrowLeft ArrowLeft");
    assert_eq!(board.here(), "line-4");
    // Whoever goes up or down on the way means that place.
    board.press("ArrowRight ArrowUp ArrowRight");
    assert_eq!(board.here(), "line-9");
}

#[test]
fn shift_selects_cards_of_one_stage() {
    let mut board = board();
    board.press("ArrowDown Shift+ArrowDown");
    assert_eq!(board.selected(), [1, 2]);
    board.press("Shift+ArrowDown Shift+ArrowDown Shift+PageDown");
    assert_eq!(board.selected(), [1, 2, 3], "it ends where the stage does");
    board.press("Shift+Meta+ArrowUp");
    assert_eq!(board.selected(), [1]);
    board.press("Shift+Meta+ArrowDown Shift+ArrowRight");
    assert_eq!(board.selected(), [1, 2, 3]);
    board.press("ArrowRight");
    assert_eq!(board.here(), "new-4");
}

#[test]
fn cards_go_to_the_stage_beside_theirs() {
    let mut board = board();
    board.press("ArrowDown Shift+ArrowDown Alt+Shift+ArrowRight");
    assert_eq!(board.stages(), "lead: E | won: A B C D");
    assert_eq!(board.selected(), [3, 4], "they are still selected");
    board.press("Alt+Shift+ArrowRight");
    assert_eq!(board.stages(), "lead: E | won: A B C D", "there is no stage after it");
    board.press("Meta+z");
    assert_eq!(board.stages(), "lead: A B E | won: C D");
    // Nobody set an order, so that no card can go up or down.
    board.press("Alt+Shift+ArrowUp Alt+Shift+ArrowDown");
    assert_eq!(board.stages(), "lead: A B E | won: C D");
    // A heading is no card.
    board.press("Meta+ArrowUp Alt+Shift+ArrowRight");
    assert_eq!(board.stages(), "lead: A B E | won: C D");
}

#[test]
fn cards_go_up_and_down_where_people_set_the_order() {
    let mut board = by_hand();
    board.press("ArrowDown Alt+Shift+ArrowDown");
    assert_eq!((board.stages().as_str(), board.here().as_str()), ("lead: B A E | won: C D", "line-2"));
    board.press("Alt+Shift+ArrowDown Alt+Shift+ArrowDown");
    assert_eq!(board.stages(), "lead: B E A | won: C D", "it stays in its stage");
    board.press("Alt+Shift+ArrowUp");
    assert_eq!(board.stages(), "lead: B A E | won: C D");
}

#[test]
fn enter_hides_a_stage_and_shows_it_again() {
    let mut board = board();
    board.press("ArrowDown ArrowUp Enter");
    assert_eq!(board.stages(), "(lead) | won: C D");
    assert_eq!(board.here(), "line-1", "people go on with the next stage");
    assert!(board.has("deals-tray"));
    // It waits after the others.
    board.press("ArrowRight");
    assert_eq!(board.here(), "line-0");
    assert_eq!(attribute(&board.tag("deals-line-0"), "aria-expanded"), "false");
    board.press("Enter");
    assert_eq!((board.stages().as_str(), board.here().as_str()), ("lead: A B E | won: C D", "line-0"));
    assert!(!board.has("deals-tray"));
    // The last one can go, too.
    board.press("Enter Enter");
    assert_eq!(board.stages(), "(lead) | (won)");
    assert_eq!(board.here(), "line-1");
    board.press("ArrowUp Space");
    assert_eq!(board.stages(), "lead: A B E | (won)");
}

#[test]
fn a_tap_shows_a_hidden_stage() {
    let mut board = board();
    board.press("ArrowDown ArrowUp Enter");
    board.tap("deals-line-0");
    board.settle();
    assert_eq!(board.stages(), "lead: A B E | won: C D");
}

#[test]
fn keys_open_delete_and_add_cards() {
    let mut board = board();
    board.press("ArrowDown ArrowDown Enter");
    assert_eq!(board.opened(), "b");
    board.press("Delete");
    assert_eq!(board.stages(), "lead: A E | won: C D");
    board.press("Meta+z End ArrowDown Meta+Enter");
    board.type_text("Quick");
    board.key("deals-title-editor-input", "Enter");
    board.settle();
    assert_eq!(board.stages(), "lead: A B E | won: C D Quick");
    assert_ne!(board.asks(), FocusRequestToken::None, "the board has the keys again");
    // The line that adds one is in its stage.
    board.press("Home Meta+ArrowDown Meta+Enter");
    board.type_text("Last");
    board.key("deals-title-editor-input", "Enter");
    board.settle();
    assert_eq!(board.stages(), "lead: A B E Last | won: C D Quick");
}

#[test]
fn a_tap_selects_a_card_and_opens_it() {
    let mut board = board();
    board.tap("deals-line-5");
    assert_eq!((board.selected(), board.opened()), (vec![5], "c".to_owned()));
    board.click("deals-line-6", 1, EventFlags::MOD_SHIFT);
    assert_eq!((board.selected(), board.opened()), (vec![5, 6], String::new()));
}

#[test]
fn from_right_to_left_the_next_stage_is_on_the_left() {
    let mut board = drawn(1_000.0, deals(), stages(), "ar", CollectionLook::default());
    let [lead, won] = ["deals-lane-0", "deals-lane-4"].map(|id| board.rect(id));
    assert!(won.x + won.width <= lead.x, "{lead:?} {won:?}");
    board.press("ArrowDown ArrowLeft");
    assert_eq!(board.here(), "line-5");
    board.press("Alt+Shift+ArrowRight");
    assert_eq!(board.stages(), "lead: A B C E | won: D");
}

/// Stages with groups in them: `Lead > Ann`.
#[test]
fn a_stage_can_have_groups_in_it() {
    let mut spec = stages();
    spec.groups.push(Group { hide_empty: true, ..Group::new("tags") });
    let mut board = drawn(1_000.0, deals(), spec, "en-US", CollectionLook::default());
    set_tag(&mut board, "b", "big");
    // Lines: lead 0, hot 1, A 2, E 3, big 4, B 5, won 6, hot 7, C 8, D 9.
    assert!(!board.has("deals-new-0"), "the groups have buttons for that");
    assert!(board.has("deals-add-1") && !board.has("deals-add-0"));
    board.press("ArrowDown ArrowDown ArrowDown");
    assert_eq!(board.here(), "line-3");
    board.press("Alt+Shift+ArrowRight");
    let tags = board.act(|table| table.value(&"e".into(), "tags"));
    assert_eq!(tags, EntityValue::List(vec![text("hot")]), "it stays in its inner group");
    assert_eq!(board.act(|table| table.value(&"e".into(), "stage")), text("won"));
    // An inner group closes in its place.
    board.press("Home Meta+ArrowUp ArrowDown Enter");
    assert_eq!(attribute(&board.tag("deals-line-1"), "aria-expanded"), "false");
    assert!(board.has("deals-lane-0") && !board.has("deals-tray"));
}

fn set_tag(board: &mut Phone, record: &str, tag: &str) {
    board.act(|table| table.set(&record.into(), "tags", &EntityValue::List(vec![text(tag)])));
    board.settle();
}

/// Screen readers follow the line that the keys go from, but only while there is one.
#[test]
fn a_card_that_is_scrolled_away_is_not_named() {
    let mut board = board();
    let rows = (0..200).map(|at| row(&format!("r{at:04}"), &[("title", text(&format!("R{at}"))), ("stage", text("lead"))]));
    board.get(rows, 2, true);
    board.settle();
    board.press("ArrowDown ArrowDown");
    assert_eq!(board.here(), "line-2");
    scroll(&mut board, "deals-grid-0", 0.0, 6_000.0);
    assert!(!board.has("deals-line-2"));
    assert_eq!(board.here(), "");
    scroll(&mut board, "deals-grid-0", 0.0, 0.0);
    assert_eq!(board.here(), "line-2");
    // The heading does not scroll.
    board.press("Meta+ArrowUp");
    scroll(&mut board, "deals-grid-0", 0.0, 6_000.0);
    assert_eq!(board.here(), "line-0");
}
