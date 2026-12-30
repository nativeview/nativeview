//! Cards that people drag.

use nativeview_abi::NV_POINTER_TYPE_MOUSE;
use nativeview_engine::ext::frame::TickDemand;

use super::*;

const MOUSE: u8 = NV_POINTER_TYPE_MOUSE;
const TOUCH: u8 = NV_POINTER_TYPE_TOUCH;

/// The upper or the lower half of a card.
fn half(board: &Phone, card: &str, is_upper: bool) -> (f32, f32) {
    let rect = board.rect(card);
    (rect.x + rect.width / 2.0, rect.y + rect.height * if is_upper { 0.2 } else { 0.8 })
}

#[test]
fn a_card_goes_to_the_stage_that_people_drop_it_on() {
    for pointer in [MOUSE, TOUCH] {
        let mut board = board();
        take(&mut board, "deals-card-2", pointer);
        assert!(board.has("deals-hand"), "{pointer}");
        let won = board.middle("deals-lane-4");
        carry(&mut board, "deals-card-2", pointer, won);
        drop_at(&mut board, "deals-card-2", pointer, won);
        assert_eq!(board.stages(), "lead: A E | won: B C D", "{pointer}");
        board.wait(60);
        assert!(!board.has("deals-hand"));
        assert_eq!(board.opened(), "", "that was no tap");
        assert_eq!(board.selected(), [4], "the card is selected where it is now");
        board.press("Meta+z");
        assert_eq!(board.stages(), "lead: A B E | won: C D");
    }
}

#[test]
fn a_stage_lights_up_under_a_card() {
    let mut board = board();
    let ground = |board: &Phone, lane: &str| {
        let node = board.surface.store().children(board.node(lane))[0];
        board.surface.store().try_row::<nativeview_tables::tables::Visual>(node).map(|row| row.background())
    };
    let quiet = ground(&board, "deals-lane-4");
    take(&mut board, "deals-card-1", MOUSE);
    let won = board.middle("deals-lane-4");
    carry(&mut board, "deals-card-1", MOUSE, won);
    assert_ne!(ground(&board, "deals-lane-4"), quiet);
    assert_eq!(ground(&board, "deals-lane-0"), quiet);
    // Below the stages, the nearest one keeps its light, and gets the card.
    let away = board.middle("deals-footer");
    carry(&mut board, "deals-card-1", MOUSE, away);
    let is_lit = ground(&board, "deals-lane-4") != quiet;
    drop_at(&mut board, "deals-card-1", MOUSE, away);
    assert_eq!(board.stages(), if is_lit { "lead: B E | won: A C D" } else { "lead: A B E | won: C D" });
    let won = if is_lit { "deals-lane-3" } else { "deals-lane-4" };
    assert_eq!(ground(&board, won), quiet);
}

#[test]
fn a_card_that_is_dropped_where_it_was_stays_there() {
    let mut board = board();
    take(&mut board, "deals-card-1", MOUSE);
    let lead = board.middle("deals-card-3");
    drop_at(&mut board, "deals-card-1", MOUSE, lead);
    assert_eq!(board.stages(), "lead: A B E | won: C D");
    assert_eq!(board.surface.runtime().run(|| board.table.collection().undo()), Ok(false), "there is nothing to take back");
}

#[test]
fn escape_puts_a_card_back() {
    let mut board = board();
    take(&mut board, "deals-card-1", MOUSE);
    let won = board.middle("deals-lane-4");
    carry(&mut board, "deals-card-1", MOUSE, won);
    board.press("Escape");
    assert!(!board.has("deals-hand"));
    drop_at(&mut board, "deals-card-1", MOUSE, won);
    assert_eq!(board.stages(), "lead: A B E | won: C D");
    // While people hold a card, the keys mean nothing else.
    take(&mut board, "deals-card-1", MOUSE);
    board.press("Delete Enter");
    assert_eq!((board.stages().as_str(), board.opened().as_str()), ("lead: A B E | won: C D", ""));
}

#[test]
fn all_selected_cards_go_together() {
    let mut board = board();
    board.press("ArrowDown Shift+ArrowDown");
    take(&mut board, "deals-card-2", MOUSE);
    assert!(board.has("deals-hand-count"));
    let won = board.middle("deals-lane-4");
    drop_at(&mut board, "deals-card-2", MOUSE, won);
    assert_eq!(board.stages(), "lead: E | won: A B C D");
    // One that is not selected goes alone, also while the others are still on their way.
    take(&mut board, "deals-card-1", MOUSE);
    assert!(!board.has("deals-hand-count"));
    let won = board.middle("deals-lane-2");
    drop_at(&mut board, "deals-card-1", MOUSE, won);
    assert_eq!(board.stages(), "lead: | won: A B C D E");
}

#[test]
fn a_card_goes_between_others_where_people_set_the_order() {
    let mut board = by_hand();
    // `E` in front of `B`.
    take(&mut board, "deals-card-3", MOUSE);
    let upper = half(&board, "deals-card-2", true);
    drop_at(&mut board, "deals-card-3", MOUSE, upper);
    assert_eq!(board.stages(), "lead: A E B | won: C D");
    // `A` behind `C`.
    take(&mut board, "deals-card-1", MOUSE);
    let lower = half(&board, "deals-card-5", false);
    drop_at(&mut board, "deals-card-1", MOUSE, lower);
    assert_eq!(board.stages(), "lead: E B | won: C A D");
    // Below all cards, it is the last.
    take(&mut board, "deals-card-1", MOUSE);
    let end = board.middle("deals-new-3");
    drop_at(&mut board, "deals-card-1", MOUSE, end);
    assert_eq!(board.stages(), "lead: B | won: C A D E");
}

/// Two cards are dropped on one of them: they stay where that one is.
#[test]
fn cards_that_are_dropped_on_themselves_come_together() {
    let mut board = by_hand();
    board.press("ArrowDown Alt+Shift+ArrowDown Shift+ArrowDown");
    assert_eq!(board.stages(), "lead: B A E | won: C D");
    take(&mut board, "deals-card-3", MOUSE);
    let upper = half(&board, "deals-card-2", true);
    drop_at(&mut board, "deals-card-3", MOUSE, upper);
    assert_eq!(board.stages(), "lead: B A E | won: C D");
    take(&mut board, "deals-card-3", MOUSE);
    let first = half(&board, "deals-card-1", true);
    drop_at(&mut board, "deals-card-3", MOUSE, first);
    assert_eq!(board.stages(), "lead: A E B | won: C D");
}

#[test]
fn a_card_can_be_dropped_on_a_hidden_stage() {
    let mut board = board();
    board.press("ArrowDown ArrowUp ArrowRight Enter");
    assert_eq!(board.stages(), "lead: A B E | (won)");
    take(&mut board, "deals-card-1", MOUSE);
    let won = board.middle("deals-line-4");
    carry(&mut board, "deals-card-1", MOUSE, won);
    assert!(in_hand(&board, won).0 < 0.6, "people see its name");
    drop_at(&mut board, "deals-card-1", MOUSE, won);
    assert_eq!(board.stages(), "lead: B E | (won)", "it stays hidden");
    assert_eq!(board.act(|table| table.value(&"a".into(), "stage")), text("won"));
}

#[test]
fn what_people_cannot_change_stays_in_its_stage() {
    let mut board = board();
    let rules = board.rules;
    board.act(|_| rules.with_mut(|rules| {
        rules.fields.insert("stage".to_owned(), EditOn::NEVER);
    }));
    board.settle();
    take(&mut board, "deals-card-1", MOUSE);
    assert!(!board.has("deals-hand"));
    let won = board.middle("deals-lane-4");
    drop_at(&mut board, "deals-card-1", MOUSE, won);
    assert_eq!(board.stages(), "lead: A B E | won: C D");
}

/// A stage only has the cards that are on the screen. The one in the hand hears where the pointer is, so it stays.
#[test]
fn a_card_in_the_hand_stays_when_its_stage_scrolls() {
    let mut board = board();
    let rows = (0..400).map(|at| {
        let stage = if at % 2 == 0 { "lead" } else { "won" };
        row(&format!("r{at:04}"), &[("title", text(&format!("R{at}"))), ("stage", text(stage))])
    });
    board.get(rows, 2, true);
    board.settle();
    take(&mut board, "deals-card-2", MOUSE);
    scroll(&mut board, "deals-grid-0", 0.0, 9_000.0);
    assert!(!board.has("deals-line-1"), "the others are gone");
    assert!(board.has("deals-card-2") && board.has("deals-hand"));
    let won = board.middle("deals-lane-201");
    drop_at(&mut board, "deals-card-2", MOUSE, won);
    assert_eq!(board.act(|table| table.value(&"r0002".into(), "stage")), text("won"));
    assert!(!board.has("deals-card-2") || board.rect("deals-card-2").height > 0.0);
}

/// People hold a card at the end of a stage, and it goes on.
#[test]
fn a_stage_scrolls_under_a_card_at_its_end() {
    let mut board = board();
    let rows = (0..100).map(|at| row(&format!("r{at:04}"), &[("title", text("R")), ("stage", text("lead"))]));
    board.get(rows, 2, true);
    board.settle();
    take(&mut board, "deals-card-1", MOUSE);
    let lane = board.rect("deals-lane-0");
    carry(&mut board, "deals-card-1", MOUSE, (lane.x + lane.width / 2.0, lane.y + lane.height - 6.0));
    let asked = |board: &Phone| {
        let grid = board.node("deals-grid-0");
        board.surface.store().try_row::<nativeview_tables::tables::Scroll>(grid).and_then(|row| row.requested_scroll_y())
    };
    for _ in 0..30 {
        assert_eq!(board.surface.tick_demand(board.now_us / 1_000), TickDemand::NextFrame);
        board.now_us += 16_000;
        let now = board.now_us / 1_000;
        board.surface.tick(now);
        board.frame();
    }
    assert!(asked(&board).is_some_and(|y| y > 20.0), "{:?}", asked(&board));
}
