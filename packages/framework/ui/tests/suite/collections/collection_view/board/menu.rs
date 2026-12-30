//! The menus of cards and stages.

use super::*;

impl Phone {
    /// The names in the menu, with a mark at those that cannot be chosen now.
    fn menu(&self) -> Vec<String> {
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

    pub(super) fn choose(&mut self, item: &str) {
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
