//! What people do with the cards of a gallery: they move them, add some, and delete them.

use nativeview_abi::{NV_POINTER_TYPE_MOUSE as MOUSE, NV_POINTER_TYPE_TOUCH as TOUCH};

use super::super::board::{carry, drop_at, take};
use super::*;

/// The deals in the order that people set.
fn by_hand(spec: ViewSpec, locale: &str) -> Phone {
    let traits = TraitOverrides::new().with::<Locale>(Locale::new(locale));
    drawn(1_000.0, ordered(), spec, traits, CollectionLook::default())
}

/// The left or the right part of a card.
fn part(gallery: &Phone, line: usize, share: f32) -> (f32, f32) {
    let rect = gallery.rect(&format!("deals-card-{line}"));
    (rect.x + rect.width * share, rect.y + rect.height / 2.0)
}

/// Where the mark is that shows where a card would go: the middle of it.
fn mark(gallery: &Phone) -> Option<f32> {
    gallery.has("deals-mark").then(|| gallery.middle("deals-mark").0)
}

#[test]
fn a_card_goes_between_the_two_that_people_drop_it_between() {
    for pointer in [MOUSE, TOUCH] {
        let mut gallery = by_hand(seeing(&["title"]), "en-US");
        assert_eq!(gallery.lines(), "A B C D E");
        take(&mut gallery, "deals-card-4", pointer);
        assert!(gallery.has("deals-hand"), "{pointer}");
        let (left, right) = (part(&gallery, 1, 0.8), part(&gallery, 2, 0.2));
        // The mark is in the middle of the room between them, from both sides.
        let between = (gallery.rect("deals-card-1").x + 232.0 + gallery.rect("deals-card-2").x) / 2.0;
        for place in [left, right, (between - 1.0, left.1), (between + 1.0, left.1)] {
            carry(&mut gallery, "deals-card-4", pointer, place);
            assert!((mark(&gallery).expect("a mark") - between).abs() < 1.0, "{place:?}");
        }
        drop_at(&mut gallery, "deals-card-4", pointer, left);
        assert_eq!(gallery.lines(), "A B E C D", "{pointer}");
        assert_eq!((mark(&gallery), gallery.opened().as_str()), (None, ""));
        gallery.press_all("Meta+z");
        assert_eq!(gallery.lines(), "A B C D E");
    }
}

/// "Later" is no day. Those that are there have a place that people can choose, and others cannot come in.
#[test]
fn a_card_does_not_go_where_no_value_leads() {
    use nativeview_collection_view::prelude::GroupBy;
    let groups = vec![Group { hide_empty: true, ..Group::by("closes", GroupBy::Ahead) }];
    let mut gallery = by_hand(ViewSpec { groups, ..seeing(&["title"]) }, "en-US");
    gallery.set("a", "closes", EntityValue::Int(0));
    gallery.settle();
    // The headings are lines 0 and 2. Today has A, and later come B, C, D and E.
    let later = part(&gallery, 4, 0.8);
    take(&mut gallery, "deals-card-1", MOUSE);
    carry(&mut gallery, "deals-card-1", MOUSE, later);
    assert_eq!(mark(&gallery), None);
    drop_at(&mut gallery, "deals-card-1", MOUSE, later);
    assert_eq!((gallery.value("a", "closes"), gallery.act(|table| table.problem())), (EntityValue::Int(0), None));
    let last = gallery.rect("deals-card-6");
    take(&mut gallery, "deals-card-6", MOUSE);
    let first = part(&gallery, 3, 0.2);
    carry(&mut gallery, "deals-card-6", MOUSE, first);
    assert!(mark(&gallery).is_some(), "{last:?}");
    drop_at(&mut gallery, "deals-card-6", MOUSE, first);
    let order = gallery.lines();
    assert!(order.ends_with("E B C D"), "{order}");
}

/// The last row has one card. All that is beside it and below is the end.
#[test]
fn a_card_that_is_dropped_behind_the_last_one_is_the_last() {
    let mut gallery = by_hand(seeing(&["title"]), "en-US");
    let last = gallery.rect("deals-card-4");
    for place in [(700.0, last.y + 20.0), (980.0, 600.0)] {
        take(&mut gallery, "deals-card-0", MOUSE);
        drop_at(&mut gallery, "deals-card-0", MOUSE, place);
        assert_eq!(gallery.lines(), "B C D E A", "{place:?}");
        gallery.press_all("Meta+z");
    }
}

#[test]
fn from_right_to_left_the_mark_is_at_the_other_side() {
    let mut gallery = by_hand(seeing(&["title"]), "ar");
    take(&mut gallery, "deals-card-4", MOUSE);
    // The start of the second card is its right side.
    let start = part(&gallery, 1, 0.8);
    carry(&mut gallery, "deals-card-4", MOUSE, start);
    let card = gallery.rect("deals-card-1");
    assert!(mark(&gallery).expect("a mark") > card.x + card.width);
    drop_at(&mut gallery, "deals-card-4", MOUSE, start);
    assert_eq!(gallery.lines(), "A E B C D");
}

#[test]
fn a_card_goes_to_the_group_of_the_card_that_it_is_dropped_on() {
    let stage = |gallery: &mut Phone, record: &str| {
        gallery.act(|table| table.value(&record.into(), "stage")).as_str().unwrap_or_default().to_owned()
    };
    // Where the order follows from the values, there is no mark, and the group shows that it takes the card.
    let mut gallery = groups();
    let ground = |gallery: &Phone, id: &str| {
        let row = gallery.surface.store().try_row::<nativeview_tables::tables::Visual>(gallery.node(id));
        row.map(|row| row.background())
    };
    let quiet = ground(&gallery, "deals-line-4");
    take(&mut gallery, "deals-card-1", MOUSE);
    let won = part(&gallery, 5, 0.5);
    carry(&mut gallery, "deals-card-1", MOUSE, won);
    assert_eq!(mark(&gallery), None);
    assert_ne!(ground(&gallery, "deals-line-4"), quiet);
    drop_at(&mut gallery, "deals-card-1", MOUSE, won);
    assert_eq!(stage(&mut gallery, "a"), "won");
    assert_eq!(ground(&gallery, "deals-line-3"), quiet);

    // In an order of their own, people choose the place, too.
    let mut gallery = by_hand(by_stage(), "en-US");
    assert_eq!(gallery.lines(), "Lead A B E Won C D");
    take(&mut gallery, "deals-card-1", MOUSE);
    let place = part(&gallery, 6, 0.2);
    drop_at(&mut gallery, "deals-card-1", MOUSE, place);
    assert_eq!((gallery.lines().as_str(), stage(&mut gallery, "a").as_str()), ("Lead B E Won C A D", "won"));
}

#[test]
fn a_group_takes_cards_at_its_heading_also_when_it_is_closed() {
    for is_open in [true, false] {
        let mut gallery = by_hand(by_stage(), "en-US");
        if !is_open {
            gallery.tap("deals-line-4");
            gallery.settle();
        }
        take(&mut gallery, "deals-card-2", MOUSE);
        let won = gallery.middle("deals-line-4");
        drop_at(&mut gallery, "deals-card-2", MOUSE, won);
        if !is_open {
            gallery.tap("deals-line-3");
            gallery.settle();
        }
        assert_eq!(gallery.lines(), "Lead A E Won C D B", "{is_open}");
    }
}

/// Without an order of their own and without groups, there is no other place for a card.
#[test]
fn a_card_that_can_go_nowhere_stays() {
    let mut gallery = gallery(seeing(&["title"]));
    take(&mut gallery, "deals-card-0", MOUSE);
    assert!(!gallery.has("deals-hand"));
    let mut gallery = groups();
    let rules = gallery.rules;
    gallery.act(|_| rules.with_mut(|rules| rules.edit = EditOn::NEVER));
    take(&mut gallery, "deals-card-1", MOUSE);
    assert!(!gallery.has("deals-hand"));
}

#[test]
fn a_card_that_is_held_at_the_end_of_the_screen_scrolls_the_gallery() {
    let mut gallery = by_hand(seeing(&["title"]), "en-US");
    let rows = (0..200).map(|at| row(&format!("r{at:03}"), &[("title", text(&format!("R{at}")))]));
    gallery.get(rows, 2, true);
    gallery.settle();
    take(&mut gallery, "deals-card-1", MOUSE);
    let grid = gallery.rect("deals-grid");
    carry(&mut gallery, "deals-card-1", MOUSE, (400.0, grid.y + grid.height - 4.0));
    gallery.wait(60);
    assert!(gallery.asked_to_scroll().unwrap_or_default() > 50.0, "{:?}", gallery.asked_to_scroll());
    assert!(gallery.has("deals-hand"), "also when its place is scrolled away");
}

#[test]
fn the_menu_of_a_card_has_what_people_can_do_with_it() {
    let mut gallery = by_hand(seeing(&["title"]), "en-US");
    gallery.press_all("Home Alt+ArrowDown");
    assert_eq!(gallery.menu(), ["open", "up!", "down", "delete"]);
    assert!(gallery.html().contains(">Move left<") && gallery.html().contains(">Move right<"));
    gallery.choose("down");
    assert_eq!(gallery.lines(), "B A C D E");
    gallery.press_all("Alt+ArrowDown");
    gallery.choose("delete");
    assert_eq!(gallery.lines(), "B C D E");
    // The same with the button on the card.
    gallery.press_all("Home");
    gallery.tap("deals-options-0");
    gallery.settle();
    gallery.choose("open");
    assert_eq!(gallery.opened(), "b");

    // From right to left, the next one is at the left.
    let mut gallery = by_hand(seeing(&["title"]), "ar");
    gallery.press_all("Home Alt+ArrowDown");
    let html = gallery.html();
    let place = |name: &str| html.find(&format!(">{name}<")).expect(name);
    assert!(place("Move right") < place("Move left"));
}

#[test]
fn alt_shift_and_the_arrows_move_a_card() {
    let mut gallery = by_hand(seeing(&["title"]), "en-US");
    for (keys, expected) in [
        ("Home Alt+Shift+ArrowRight", "B A C D E"),
        ("Alt+Shift+ArrowDown", "B C A D E"),
        ("Alt+Shift+ArrowLeft Alt+Shift+ArrowUp", "A B C D E"),
        ("Alt+Shift+ArrowLeft", "A B C D E"),
    ] {
        gallery.press_all(keys);
        assert_eq!(gallery.lines(), expected, "{keys}");
    }
}

#[test]
fn a_new_card_is_named_in_its_place() {
    let mut gallery = gallery(seeing(&["title", "amount"]));
    let line = gallery.rect("deals-add");
    assert_eq!((line.x, line.width), (18.0, 964.0));
    gallery.tap("deals-add");
    gallery.settle();
    let (title, card) = (gallery.middle("deals-title"), gallery.rect("deals-card-5"));
    assert!(title.0 > card.x && title.0 < card.x + card.width && title.1 > card.y && title.1 < card.y + card.height);
    gallery.type_text("New deal");
    gallery.key("deals-title-editor-input", "Enter");
    gallery.settle();
    assert_eq!(gallery.lines(), "A B C D E New deal");
    // In a group, the button in the heading does that.
    let mut gallery = groups();
    gallery.tap("deals-add-0");
    gallery.settle();
    assert_eq!(gallery.lines().split(' ').count(), 8);
}
