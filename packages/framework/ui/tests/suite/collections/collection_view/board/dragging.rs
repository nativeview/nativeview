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
    assert_ne!(ground(&board, "deals-lane-4"), quiet);
    drop_at(&mut board, "deals-card-1", MOUSE, away);
    assert_eq!(board.stages(), "lead: B E | won: A C D");
    assert_eq!(ground(&board, "deals-lane-3"), quiet);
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
    assert_eq!((board.stages().as_str(), board.opened().as_str()), ("lead: A B E | won: C D", ""));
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
/// The room between two cards is no place of its own: in the middle of it, one half is that behind the upper card, and the
/// other one that in front of the lower card, which is the same.
#[test]
fn a_card_can_be_dropped_in_the_room_between_two_others() {
    for nudge in [-1.0, 1.0] {
        let mut board = by_hand();
        take(&mut board, "deals-card-1", MOUSE);
        let (upper, lower) = (board.rect("deals-card-5"), board.rect("deals-card-6"));
        let between = (upper.x + 40.0, (upper.y + upper.height + lower.y) / 2.0 + nudge);
        carry(&mut board, "deals-card-1", MOUSE, between);
        assert!((board.middle("deals-mark").1 - between.1 + nudge).abs() < 1.5);
        drop_at(&mut board, "deals-card-1", MOUSE, between);
        assert_eq!(board.stages(), "lead: B E | won: C A D");
    }
}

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

/// The row of stages only has those that are on the screen, and the one that the card comes from.
#[test]
fn a_card_goes_to_a_stage_far_away() {
    // How far the last stage is.
    for (width, end) in [(1_000.0, 2_476.0), (390.0, 11.0 * 390.0)] {
        for pointer in [MOUSE, TOUCH] {
            let mut board = many_stages(width);
            take(&mut board, "deals-card-1", pointer);
            scroll(&mut board, "deals-lanes", end, 0.0);
            assert!(!board.has("deals-lane-3"), "{width}: the next one is gone");
            assert!(board.has("deals-card-1") && board.has("deals-hand"), "{width}: people still hold the card");
            // Where people see it.
            let (x, y) = board.middle("deals-line-34");
            let last = (x - end, y);
            assert!(last.0 > 0.0 && last.0 < width, "{width}: {last:?}");
            drop_at(&mut board, "deals-card-1", pointer, last);
            assert_eq!(owner(&mut board, "r00"), "p11", "{width}");
            board.wait(60);
            assert!(!board.has("deals-lane-0") && !board.has("deals-hand"), "{width}: nobody needs its stage any more");
        }
    }
}

/// The card does not jump to where it was: it flies to its new place.
#[test]
fn a_card_flies_to_its_new_place() {
    let mut board = board();
    take(&mut board, "deals-card-2", MOUSE);
    let won = board.middle("deals-lane-4");
    drop_at(&mut board, "deals-card-2", MOUSE, won);
    let place = board.rect("deals-card-4");
    let mut last = f32::MAX;
    for _ in 0..90 {
        if !board.has("deals-hand") {
            break;
        }
        let row = board.surface.store().try_row::<Transform>(board.node("deals-hand")).expect("a place on the screen");
        last = row.translate_x();
        board.wait(1);
    }
    assert!((last - place.x).abs() < 40.0, "{last} {place:?}");
}

#[test]
fn a_card_goes_behind_all_that_is_below_another_one() {
    // `E` behind `A` is in front of `B`, and not between `C` and `D`.
    let mut board = below();
    take(&mut board, "deals-card-5", MOUSE);
    let lower = half(&board, "deals-card-1", false);
    drop_at(&mut board, "deals-card-5", MOUSE, lower);
    assert_eq!(board.stages(), "lead: A C D E B | won:");
    assert_eq!(board.act(|table| table.value(&"e".into(), "parent")), EntityValue::Null);
}

#[test]
fn a_card_goes_between_those_below_another_one() {
    let mut board = below();
    take(&mut board, "deals-card-5", MOUSE);
    let upper = half(&board, "deals-card-3", true);
    drop_at(&mut board, "deals-card-5", MOUSE, upper);
    assert_eq!(board.stages(), "lead: A C E D B | won:");
    assert_eq!(board.act(|table| table.value(&"e".into(), "parent")), EntityValue::Ref("a".into()));
}

#[test]
fn a_card_is_not_dropped_below_itself() {
    let mut board = below();
    take(&mut board, "deals-card-1", MOUSE);
    let lower = half(&board, "deals-card-2", false);
    drop_at(&mut board, "deals-card-1", MOUSE, lower);
    assert_eq!(board.stages(), "lead: A C D B E | won:");
    assert!(board.act(|table| table.problem()).is_none(), "nothing went wrong");
}

/// A record with two tags has two cards in the stage, one in each of the groups there.
#[test]
fn people_hold_one_card_of_a_record_that_has_several() {
    let mut spec = stages();
    spec.groups.push(Group { hide_empty: true, ..Group::new("tags") });
    let mut board = drawn(1_000.0, deals(), spec, "en-US", CollectionLook::default());
    board.act(|table| table.set(&"a".into(), "tags", &EntityValue::List(vec![text("hot"), text("big")])));
    board.settle();
    // Lines: lead 0, hot 1, A 2, B 3, E 4, big 5, A 6, won 7.
    assert_eq!(attribute(&board.tag("deals-line-6"), "aria-label"), attribute(&board.tag("deals-line-2"), "aria-label"));
    take(&mut board, "deals-card-6", MOUSE);
    let opacity = |board: &Phone, card: &str| {
        let row = board.surface.store().try_row::<nativeview_tables::tables::Visual>(board.node(card));
        row.map_or(1.0, |row| row.opacity())
    };
    assert!(opacity(&board, "deals-card-6") < 1.0);
    assert_eq!(opacity(&board, "deals-card-2"), 1.0, "nobody took this one");
    let won = board.middle("deals-lane-7");
    drop_at(&mut board, "deals-card-6", MOUSE, won);
    assert_eq!(board.act(|table| table.value(&"a".into(), "stage")), text("won"));
}
