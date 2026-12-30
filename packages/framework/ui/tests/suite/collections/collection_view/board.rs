//! The board.

mod dragging;
mod going;
mod menu;
mod narrow;

use nativeview_abi::{NV_POINTER_TYPE_TOUCH, ScrollEventInput};
use nativeview_interop::traits::{Locale, TraitOverrides};
use nativeview_tables::tables::{Scroll, Transform};
use nativeview_ui::theme::Theme;

use super::list::{Phone, attribute, row};
use super::*;

/// Deals that people can put in an order.
pub(super) fn ordered() -> Schema {
    let mut fields = deals().fields().to_vec();
    fields.push(Field::new("place", FieldType::Rank));
    Schema::new("deals", fields).expect("the fields have different ids")
}

/// The deals by their stage, with what they add up to.
fn stages() -> ViewSpec {
    let total = Total { field: Some("amount".to_owned()), aggregate: Aggregate::Sum };
    let mut spec = ViewSpec { totals: vec![total], ..by_stage() };
    spec.layout.kind = "board".to_owned();
    spec
}

/// A board on a screen that is 700 pixels high.
fn drawn(width: f32, schema: Schema, spec: ViewSpec, locale: &str, look: CollectionLook) -> Phone {
    let traits = TraitOverrides::new().with::<Locale>(Locale::new(locale));
    let mut board = Phone::on(Some(screen(width, 700.0)), Theme::LIGHT, schema, spec, traits, look);
    board.settle();
    board
}

/// The scrollbar of a stage has room beside the cards: what scrolls goes from one side of the stage to the other.
#[test]
fn a_scrollbar_does_not_lie_on_the_cards() {
    for (width, room) in [(1_000.0, 8.0), (390.0, 14.0)] {
        let board = drawn(width, deals(), stages(), "en-US", CollectionLook::default());
        let (lane, grid, card) = (board.rect("deals-lane-0"), board.rect("deals-grid-0"), board.rect("deals-card-1"));
        assert_eq!((grid.x, grid.width), (lane.x, lane.width), "{width}");
        assert_eq!((card.x - grid.x, grid.x + grid.width - card.x - card.width), (room, room), "{width}");
        assert_eq!(board.rect("deals-line-0").x, card.x - 4.0, "the heading stands where it did");
    }
}

/// `Lead: A B E | Won: C D`.
fn board() -> Phone {
    drawn(1_000.0, deals(), stages(), "en-US", CollectionLook::default())
}

/// The same, in the order that people set.
fn by_hand() -> Phone {
    drawn(1_000.0, ordered(), stages(), "en-US", CollectionLook::default())
}

impl Phone {
    /// The stages and their cards, whether they are on the screen or not. Those that people have hidden are in brackets.
    fn stages(&mut self) -> String {
        self.act(|table| {
            let mut all = String::new();
            for at in 0..table.lines() {
                let line = table.line(at, |shown, line| match line {
                    Line::Heading { group, .. } => {
                        let name = group.value().as_str().unwrap_or("none").to_owned();
                        let is_open = shown.outline.is_open(&shown.outline.path(shown.view, at));
                        let gap = if at == 0 { "" } else { " | " };
                        format!("{gap}{}", if is_open { format!("{name}:") } else { format!("({name})") })
                    }
                    Line::Record { id, .. } => format!(" {}", table.value(id, "title").as_str().unwrap_or("-")),
                });
                all.push_str(&line.expect("a line"));
            }
            all
        })
    }

    /// Scrolls something to where it was asked to.
    pub(super) fn follow(&mut self, id: &str) {
        let row = self.surface.store().try_row::<Scroll>(self.node(id));
        let to = row.map(|row| (row.requested_scroll_x(), row.requested_scroll_y())).unwrap_or_default();
        scroll(self, id, to.0.unwrap_or(0.0), to.1.unwrap_or(0.0));
    }

    fn press(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.key("deals-lanes", key);
        }
        self.settle();
    }

    /// Where the keys go from, as screen readers hear it.
    fn here(&self) -> String {
        let id = attribute(&self.tag("deals-lanes"), "aria-activedescendant");
        id.strip_prefix("deals-").unwrap_or(&id).to_owned()
    }
}

#[test]
fn groups_stand_next_to_each_other_with_their_records_as_cards() {
    let mut board = board();
    assert_eq!(board.stages(), "lead: A B E | won: C D");
    let labels = board.labels();
    assert_eq!(labels[0], "Lead, 3 records, Amount 80");
    assert_eq!(labels[4], "Won, 2 records, Amount 70");
    assert!(labels[1].starts_with('A') && labels[5].starts_with('C'), "{labels:?}");

    let [lead, won] = ["deals-lane-0", "deals-lane-4"].map(|id| board.rect(id));
    assert_eq!((lead.y, lead.height), (won.y, won.height));
    assert!(won.x >= lead.x + lead.width, "{lead:?} {won:?}");
    // The cards are below each other, and below the heading.
    let places = ["deals-line-0", "deals-card-1", "deals-card-2", "deals-card-3"].map(|id| board.rect(id));
    for pair in places.windows(2) {
        assert!(pair[1].y >= pair[0].y + pair[0].height, "{pair:?}");
    }
    assert!(places[1].x > lead.x && places[1].x + places[1].width < lead.x + lead.width, "a card is in its stage");

    // For screen readers, it is a tree of stages with cards.
    assert_eq!(attribute(&board.tag("deals-lanes"), "role"), "tree");
    let level = |line: &str| attribute(&board.tag(line), "aria-level");
    assert_eq!((level("deals-line-0"), level("deals-line-1")), ("1".to_owned(), "2".to_owned()));
}

#[test]
fn a_board_without_groups_is_a_list() {
    let mut spec = stages();
    spec.groups.clear();
    let mut board = drawn(1_000.0, deals(), spec, "en-US", CollectionLook::default());
    assert!(board.has("deals-list") && !board.has("deals-board"));
    board.act(|table| table.spec().with_mut(|spec| spec.groups = vec![Group::new("stage")]));
    board.settle();
    assert!(board.has("deals-board") && !board.has("deals-list"));
    assert!(board.has("deals-lane-0"));
}

#[test]
fn a_board_without_records_says_so_and_adds_one() {
    let mut board = board();
    board.get([], 2, true);
    board.settle();
    // The options of a choice are there without records.
    assert_eq!(board.stages(), "lead: | won:");
    assert!(board.has("deals-new-0") && board.has("deals-new-1"));
    board.act(|table| {
        table.spec().with_mut(|spec| spec.groups = vec![Group { hide_empty: true, ..Group::new("stage") }]);
    });
    board.settle();
    assert!(board.has("deals-empty"));
    board.tap("deals-add");
    board.settle();
    assert_eq!(board.act(|table| table.lines()), 2, "a heading and a card");
}

#[test]
fn only_the_cards_have_a_surface_unless_an_app_wants_boxes() {
    let ground = |look| {
        let board = drawn(1_000.0, deals(), stages(), "en-US", look);
        let lane = board.surface.store().children(board.node("deals-lane-0"))[0];
        board.surface.store().try_row::<nativeview_tables::tables::Visual>(lane).map(|row| row.background())
    };
    let quiet = ground(CollectionLook::default());
    let boxes = ground(CollectionLook { has_boxes: true, ..CollectionLook::default() });
    assert_ne!(quiet, boxes);
}

#[test]
fn a_new_card_is_named_where_it_is() {
    let mut board = board();
    for (button, line) in [("deals-add-4", 7), ("deals-new-0", 4)] {
        board.tap(button);
        board.settle();
        assert_eq!(board.here(), "", "an editor has the keys");
        let title = board.middle("deals-title");
        let card = board.rect(&format!("deals-card-{line}"));
        assert!(title.1 > card.y && title.1 < card.y + card.height, "{title:?} {card:?}");
        board.type_text("New deal");
        board.key("deals-title-editor-input", "Enter");
        board.settle();
    }
    assert_eq!(board.stages(), "lead: A B E New deal | won: C D New deal");
}

#[test]
fn a_board_with_many_stages_only_has_those_on_the_screen() {
    let mut spec = stages();
    spec.groups = vec![Group::new("title")];
    let mut board = drawn(1_000.0, deals(), spec, "en-US", CollectionLook::default());
    let rows = (0..1_000).map(|at| row(&format!("r{at:04}"), &[("title", text(&format!("Name {at:04}")))]));
    board.get(rows, 2, true);
    board.settle();
    let lanes = |board: &Phone| board.html().matches("data-testid=\"deals-lane-").count();
    assert!((3..12).contains(&lanes(&board)), "{}", lanes(&board));
    board.press("ArrowRight End");
    assert_eq!(board.here(), "line-1999", "the card of the last stage");
    assert!(board.has("deals-lane-1998") && !board.has("deals-lane-0"));
    assert!(lanes(&board) < 12, "{}", lanes(&board));
}

/// A stage that is not on the screen is not there. When people come back to it, they are where they were.
#[test]
fn a_stage_that_was_scrolled_away_is_as_people_left_it() {
    let mut spec = stages();
    spec.groups = vec![Group::new("owner")];
    let mut board = drawn(700.0, deals(), spec, "en-US", CollectionLook::default());
    let rows = (0..600).map(|at| {
        let owner = EntityValue::Ref(format!("p{}", at % 6).as_str().into());
        row(&format!("r{at:04}"), &[("title", text(&format!("R{at}"))), ("owner", owner)])
    });
    board.get(rows, 2, true);
    board.settle();
    scroll(&mut board, "deals-grid-0", 0.0, 3_000.0);
    let seen = |board: &Phone| (1..101_usize).filter(|line| board.has(&format!("deals-line-{line}"))).collect::<Vec<_>>();
    let before = seen(&board);
    assert!(before[0] > 10, "{before:?}");
    scroll(&mut board, "deals-lanes", 1_200.0, 0.0);
    assert!(!board.has("deals-lane-0"));
    scroll(&mut board, "deals-lanes", 0.0, 0.0);
    board.follow("deals-grid-0");
    let after = seen(&board);
    // How many lines there are around those that people see depends on where they came from.
    assert!(before[0].abs_diff(after[0]) <= 6, "{before:?} {after:?}");
}

/// What a host sends when people scroll.
fn scroll(board: &mut Sheet, id: &str, x: f32, y: f32) {
    let node = board.node(id);
    for _ in 0..2 {
        board.send(|batch, timestamp| {
            batch.push_scroll(ScrollEventInput {
                surface: SurfaceId::ROOT, node, timestamp, x, y, content_width: 1.0e6, content_height: 1.0e6,
            });
        });
        board.settle();
    }
}

/// Twelve stages, one for each owner, with two cards in each of them: `p00` has the lines 0 to 2, `p01` those from 3 on.
fn many_stages(width: f32) -> Phone {
    let mut spec = stages();
    spec.groups = vec![Group::new("owner")];
    let mut board = drawn(width, deals(), spec, "en-US", CollectionLook::default());
    let rows = (0..24).map(|at| {
        let owner = EntityValue::Ref(format!("p{:02}", at % 12).as_str().into());
        row(&format!("r{at:02}"), &[("title", text(&format!("R{at}"))), ("owner", owner)])
    });
    board.get(rows, 2, true);
    board.settle();
    board
}

/// Who has a record.
fn owner(board: &mut Phone, record: &str) -> String {
    board.act(|table| table.value(&record.into(), "owner")).as_ref_id().map(|id| id.as_str().to_owned()).unwrap_or_default()
}

/// The deals with others below them: `Lead: A (C D) B E`.
fn below() -> Phone {
    let spec = ViewSpec { nest: Some("parent".to_owned()), ..stages() };
    let mut board = drawn(1_000.0, ordered(), spec, "en-US", CollectionLook::default());
    board.act(|table| {
        for record in ["c", "d"] {
            table.set(&record.into(), "parent", &EntityValue::Ref("a".into()));
        }
    });
    board.settle();
    assert_eq!(board.stages(), "lead: A C D B E | won:");
    board
}

/// What a finger or a mouse does at a place on the screen. `on` is what hears of it.
fn point(board: &mut Sheet, on: &str, event: InteractionEvent, pointer_type: u8, (x, y): (f32, f32)) {
    let node = board.node(on);
    board.now_us += 15_000;
    board.send(|batch, at| {
        let buttons = u16::from(event != InteractionEvent::PointerUp);
        batch.push_pointer(PointerEventInput {
            pointer_id: 9, buttons, pointer_type, ..PointerEventInput::at(SurfaceId::ROOT, node, at, event, x, y)
        });
    });
}

/// How large the card in the hand is, and how far below the pointer it starts.
pub(super) fn in_hand(board: &Sheet, pointer: (f32, f32)) -> (f32, f32) {
    let store = board.surface.store();
    let hand = board.node("deals-hand");
    let place = store.try_row::<Transform>(hand).expect("a place on the screen");
    let card = store.try_row::<Transform>(store.children(hand)[0]).expect("a place in the hand");
    (card.scale_x(), place.translate_y() + card.translate_y() - pointer.1)
}

/// Takes a card in the hand, with the mouse or a finger.
pub(super) fn take(board: &mut Sheet, card: &str, pointer_type: u8) {
    let (x, y) = board.middle(card);
    point(board, card, InteractionEvent::PointerDown, pointer_type, (x, y));
    if pointer_type == NV_POINTER_TYPE_TOUCH {
        // A finger holds it for a moment.
        board.wait(40);
    }
    point(board, card, InteractionEvent::PointerMove, pointer_type, (x + 12.0, y + 2.0));
}

pub(super) fn carry(board: &mut Sheet, card: &str, pointer_type: u8, to: (f32, f32)) {
    point(board, card, InteractionEvent::PointerMove, pointer_type, to);
}

pub(super) fn drop_at(board: &mut Sheet, card: &str, pointer_type: u8, to: (f32, f32)) {
    carry(board, card, pointer_type, to);
    point(board, card, InteractionEvent::PointerUp, pointer_type, to);
    board.settle();
}
