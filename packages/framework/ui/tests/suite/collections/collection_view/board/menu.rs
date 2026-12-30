//! The menus of cards and stages.

use super::*;

impl Phone {
    /// The names in the menu, with a mark at those that cannot be chosen now.
    pub(in super::super) fn menu(&self) -> Vec<String> {
        let html = self.html();
        let items = html.match_indices("data-testid=\"deals-menu-item-").filter_map(|(at, _)| {
            let start = html[..at].rfind('<')?;
            let tag = &html[start..at + html[at..].find('>')?];
            let id = attribute(tag, "data-testid");
            let id = id.strip_prefix("deals-menu-item-")?.to_owned();
            let is_part = id.contains("-label") || id.contains("-icon");
            let is_off = tag.contains("aria-disabled=\"true\"");
            (!is_part).then(|| if is_off { format!("{id}!") } else { id })
        });
        items.collect()
    }

    pub(in super::super) fn choose(&mut self, item: &str) {
        self.tap(&format!("deals-menu-item-{item}"));
        self.settle();
    }
}

#[test]
fn a_card_goes_to_a_stage_from_its_menu() {
    let mut board = board();
    board.press("ArrowDown ArrowDown");
    assert!(board.has("deals-options-2"), "the button is on the card that the keys are on");
    board.tap("deals-options-2");
    board.settle();
    assert_eq!(board.menu(), ["open", "to-0", "to-1", "delete"]);
    board.choose("to-1");
    assert_eq!(board.stages(), "lead: A E | won: B C D");
    assert!(board.menu().is_empty(), "it is closed");
    assert_eq!(board.opened(), "", "a button on a card does not open the card");
}

#[test]
fn the_menu_opens_with_the_keyboard_at_its_card() {
    let mut board = board();
    board.press("ArrowDown Alt+ArrowDown");
    assert!(!board.menu().is_empty());
    let place = |id: &str| board.skia().visual_rect_of(board.surface.store(), board.node(id)).expect("a place");
    let [button, menu] = ["deals-options-1", "deals-menu"].map(place);
    assert!((menu.y - button.y - button.height).abs() < 12.0, "{button:?} {menu:?}");
    board.press("Escape");
    assert!(board.menu().is_empty());
    assert_ne!(board.asks(), FocusRequestToken::None);
    board.press("Alt+ArrowDown");
    board.choose("open");
    assert_eq!(board.opened(), "a");
}

#[test]
fn a_card_goes_up_and_down_from_its_menu() {
    let mut board = by_hand();
    board.press("ArrowDown Alt+ArrowDown");
    assert_eq!(board.menu(), ["open", "up!", "down", "to-0", "to-1", "delete"]);
    board.choose("down");
    assert_eq!(board.stages(), "lead: B A E | won: C D");
    board.press("ArrowDown Alt+ArrowDown");
    assert_eq!(board.menu()[1..3], ["up", "down!"]);
    board.press("Escape");
    board.press("Alt+ArrowDown");
    board.choose("delete");
    assert_eq!(board.stages(), "lead: B A | won: C D");
}

#[test]
fn what_is_chosen_in_a_menu_means_all_selected_cards() {
    let mut board = board();
    board.press("ArrowDown Shift+ArrowDown Alt+ArrowDown");
    board.choose("to-1");
    assert_eq!(board.stages(), "lead: E | won: A B C D");
}

#[test]
fn a_menu_only_has_what_people_can_do() {
    let mut board = board();
    let rules = board.rules;
    board.act(|_| rules.with_mut(|rules| {
        rules.fields.insert("stage".to_owned(), EditOn::NEVER);
        rules.delete = false;
        rules.add = false;
    }));
    board.settle();
    board.press("ArrowDown Alt+ArrowDown");
    assert_eq!(board.menu(), ["open"]);
    board.press("Escape");
    assert!(!board.has("deals-add-0") && !board.has("deals-new-0"));
    board.tap("deals-options-0");
    board.settle();
    assert_eq!(board.menu(), ["hide"]);
}

#[test]
fn a_stage_is_hidden_from_its_menu() {
    let mut board = board();
    board.tap("deals-options-4");
    board.settle();
    assert_eq!(board.menu(), ["add", "hide"]);
    board.choose("hide");
    assert_eq!(board.stages(), "lead: A B E | (won)");
    // A card can go to a hidden stage.
    board.press("Home ArrowDown Alt+ArrowDown");
    board.choose("to-1");
    assert_eq!(board.stages(), "lead: B E | (won)");
    board.tap("deals-options-0");
    board.settle();
    board.choose("add");
    board.type_text("New deal");
    board.key("deals-title-editor-input", "Enter");
    board.settle();
    assert_eq!(board.stages(), "lead: B E New deal | (won)");
}

/// Somebody else deletes the card while its menu is open.
#[test]
fn a_menu_goes_with_its_card() {
    let mut board = board();
    board.press("ArrowDown Alt+ArrowDown");
    assert!(!board.menu().is_empty());
    board.act(|table| table.delete_record(&"a".into()));
    board.settle();
    assert!(board.menu().is_empty());
}

#[test]
fn delete_and_move_mean_all_selected_cards() {
    let mut board = by_hand();
    board.press("ArrowDown Shift+ArrowDown Alt+ArrowDown");
    assert_eq!(board.menu()[1..3], ["up!", "down"], "the first of them is at the top");
    board.choose("down");
    assert_eq!(board.stages(), "lead: E A B | won: C D");
    board.press("Alt+ArrowDown");
    assert_eq!(board.menu()[1..3], ["up", "down!"], "the last of them is at the end");
    board.choose("delete");
    assert_eq!(board.stages(), "lead: E | won: C D");
    board.press("Meta+z");
    assert_eq!(board.stages(), "lead: E A B | won: C D", "one step brings both back");
}

/// The menu of a card that is not selected is about that card alone.
#[test]
fn a_menu_of_another_card_leaves_the_selected_ones_alone() {
    let mut board = by_hand();
    board.press("ArrowDown Shift+ArrowDown");
    let hover = board.middle("deals-card-5");
    point(&mut board, "deals-card-5", InteractionEvent::PointerEnter, 0, hover);
    board.settle();
    board.tap("deals-options-5");
    board.settle();
    assert_eq!(board.menu()[1..3], ["up!", "down"]);
    assert_eq!(board.selected(), [1, 2], "a look at a menu selects nothing");
    board.choose("delete");
    assert_eq!(board.stages(), "lead: A B E | won: D");
}

/// Nobody knows which number between 0 and 25 a card would get.
#[test]
fn a_stage_that_stands_for_many_values_takes_no_cards() {
    let mut spec = stages();
    spec.groups = vec![Group { by: GroupBy::Range { start: 0.0, size: 25.0 }, ..Group::new("amount") }];
    let mut board = drawn(1_000.0, deals(), spec, "en-US", CollectionLook::default());
    board.press("ArrowDown Alt+ArrowDown");
    let stages: Vec<_> = board.menu().into_iter().filter(|item| item.starts_with("to-")).collect();
    assert_eq!(stages, ["to-0", "to-1!", "to-2!"]);
}

#[test]
fn a_stage_with_groups_in_it_adds_no_card_to_itself() {
    let mut spec = stages();
    spec.groups.push(Group { hide_empty: true, ..Group::new("tags") });
    let mut board = drawn(1_000.0, deals(), spec, "en-US", CollectionLook::default());
    board.tap("deals-options-0");
    board.settle();
    assert_eq!(board.menu(), ["hide"]);
    board.press("Escape");
    // The menu of a card in one of them knows its stage.
    board.press("ArrowDown ArrowDown Alt+ArrowDown");
    assert_eq!(board.menu(), ["open", "to-0", "to-1", "delete"]);
    board.choose("to-1");
    assert_eq!(board.act(|table| table.value(&"a".into(), "stage")), text("won"));
}

#[test]
fn a_card_shows_and_hides_what_is_below_it() {
    let mut board = below();
    // Those below it start further in.
    let [first, second, next] = ["deals-card-1", "deals-card-2", "deals-card-4"].map(|id| board.rect(id));
    assert!(second.x > first.x + 8.0 && next.x == first.x, "{first:?} {second:?} {next:?}");
    assert_eq!(first.x + first.width, second.x + second.width);
    assert!(board.has("deals-toggle-1") && !board.has("deals-toggle-2"));
    board.tap("deals-toggle-1");
    board.settle();
    assert_eq!((board.stages().as_str(), board.opened().as_str()), ("lead: A B E | won:", ""));
    board.press("ArrowDown Alt+ArrowDown");
    assert_eq!(board.menu()[1], "below");
    board.choose("below");
    assert_eq!(board.stages(), "lead: A C D B E | won:");
}
