//! The gallery.

mod changing;
mod pictures;

use std::cell::Cell;

use nativeview_interop::traits::{ContainerSize, Locale, SafeAreaInsets, TraitOverrides};
use nativeview_test_support::text::{TextScope, subtree_text};
use nativeview_ui::theme::Theme;

use super::board::ordered;
use super::list::{Phone, row};
use super::*;

/// The deals in a gallery on a screen that is 700 pixels high.
fn drawn(width: f32, schema: Schema, mut spec: ViewSpec, traits: TraitOverrides, look: CollectionLook) -> Phone {
    spec.layout.kind = "gallery".to_owned();
    let mut gallery = Phone::on(Some(screen(width, 700.0)), Theme::LIGHT, schema, spec, traits, look);
    gallery.settle();
    gallery
}

fn english() -> TraitOverrides {
    TraitOverrides::new().with::<Locale>(Locale::new("en-US"))
}

/// `A B C D`, and `E` below them: there is room for four cards.
fn gallery(spec: ViewSpec) -> Phone {
    drawn(1_000.0, deals(), spec, english(), CollectionLook::default())
}

/// `Lead: A B`, `E` below them, and `Won: C D`: there is room for two cards.
fn groups() -> Phone {
    drawn(600.0, deals(), by_stage(), english(), CollectionLook::default())
}

impl Phone {
    /// How many cards stand next to each other in the first row, and how wide the first one is.
    fn columns(&self) -> (usize, f32) {
        let first = self.rect("deals-card-0");
        let is_beside = |at: &usize| {
            let card = format!("deals-card-{at}");
            self.has(&card) && self.rect(&card).y == first.y
        };
        ((0..).take_while(is_beside).count(), first.width)
    }

    /// Presses these keys, and scrolls where the gallery asks to.
    fn press_all(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.keys(key);
            self.settle();
        }
        self.follow("deals-grid");
    }

    fn at(&self) -> String {
        self.cursor().trim_start_matches("deals-line-").to_owned()
    }
}

#[test]
fn as_many_cards_stand_next_to_each_other_as_fit() {
    let mut gallery = gallery(seeing(&["title", "amount"]));
    let places = |gallery: &Phone| (0..5).map(|at| gallery.rect(&format!("deals-card-{at}"))).collect::<Vec<_>>();
    let cards = places(&gallery);
    // 1,000 without 18 at both sides, and three times 12 between four of them.
    assert_eq!(gallery.columns(), (4, 232.0));
    for (at, card) in cards.iter().enumerate() {
        assert_eq!((card.x, card.width), (18.0 + 244.0 * (at % 4) as f32, 232.0), "{at}");
    }
    assert!((cards[4].y - cards[0].y - cards[0].height - 12.0).abs() < 1.0, "{cards:?}");

    for (width, look, columns) in [
        (600.0, RowSize::Medium, 2),
        (390.0, RowSize::Medium, 1),
        (390.0, RowSize::Compact, 2),
        (320.0, RowSize::Compact, 1),
        (1_000.0, RowSize::Roomy, 3),
        (150.0, RowSize::Roomy, 1),
    ] {
        let look = CollectionLook { rows: look, ..CollectionLook::default() };
        let gallery = drawn(width, deals(), seeing(&["title"]), english(), look);
        let (count, card) = gallery.columns();
        assert_eq!(count, columns, "{width}");
        // Each edge is on a pixel.
        assert!((card * columns as f32 + 12.0 * (columns - 1) as f32 - (width - 36.0)).abs() < 1.0, "{width}: {card}");
    }
    // The window gets narrower.
    gallery.resize_screen(500.0, 700.0);
    gallery.settle();
    assert_eq!(gallery.columns().0, 2);
}

/// The cards of a row are as high as the highest one. It can get lower again.
#[test]
fn the_cards_of_a_row_have_one_height() {
    let mut gallery = drawn(600.0, deals(), seeing(&["title", "tags", "closes", "owner"]), english(), CollectionLook::default());
    let height = |gallery: &Phone, at: usize| gallery.rect(&format!("deals-ground-{at}")).height;
    let one = height(&gallery, 2);
    let set = |gallery: &mut Phone, tags: &[&str], owner: EntityValue| {
        gallery.act(|table| {
            table.set(&"a".into(), "tags", &EntityValue::List(tags.iter().copied().map(text).collect()));
            table.set(&"a".into(), "owner", &owner);
            table.set(&"a".into(), "closes", &EntityValue::Null);
        });
        gallery.settle();
    };
    set(&mut gallery, &[], EntityValue::Null);
    // The first one says less than the second, and is as high.
    assert!(gallery.rect("deals-card-0").height < gallery.rect("deals-card-1").height);
    assert_eq!((height(&gallery, 0), height(&gallery, 1)), (one, one));
    gallery.act(|table| {
        for field in ["tags", "owner", "closes"] {
            table.set(&"b".into(), field, &EntityValue::Null);
        }
    });
    gallery.settle();
    let low = height(&gallery, 0);
    assert!(low < one, "{low} {one}");
    assert_eq!((low, height(&gallery, 1), height(&gallery, 2)), (gallery.rect("deals-card-0").height, low, one));
    set(&mut gallery, &["hot", "big"], EntityValue::Ref("ann".into()));
    assert!(height(&gallery, 1) > low);
}

#[test]
fn headings_go_from_one_side_to_the_other() {
    let mut gallery = groups();
    assert_eq!(gallery.labels()[0], "Lead, 3 records");
    let rect = |gallery: &Phone, id: &str| gallery.rect(&format!("deals-{id}"));
    let [lead, a, b, e, won, c] = ["line-0", "card-1", "card-2", "card-3", "line-4", "card-5"].map(|id| rect(&gallery, id));
    assert_eq!((lead.x, lead.width), (18.0, 564.0));
    assert!(a.y >= lead.y + lead.height && b.y == a.y && b.x > a.x + a.width);
    assert!(e.y > a.y && e.x == a.x && won.y > e.y + e.height && c.y > won.y);

    gallery.tap("deals-line-0");
    gallery.settle();
    assert_eq!(gallery.labels().len(), 4, "its cards are gone");
    assert!(rect(&gallery, "line-1").y < e.y);
}

/// Three groups with 20 cards each, two next to each other.
fn long() -> Phone {
    let mut gallery = drawn(600.0, deals(), ViewSpec { groups: vec![Group::new("owner")], ..seeing(&["title"]) }, english(), CollectionLook::default());
    let rows = (0..60).map(|at| {
        let owner = EntityValue::Ref(["ann", "bob", "cat"][at / 20].into());
        row(&format!("r{at:02}"), &[("title", text(&format!("R{at}"))), ("owner", owner)])
    });
    gallery.get(rows, 2, true);
    gallery.settle();
    gallery
}

#[test]
fn the_heading_of_the_group_on_the_screen_stays_at_the_top() {
    let mut gallery = long();
    let title = |gallery: &Phone| {
        let pinned = gallery.node("deals-pinned-0");
        let text = subtree_text(gallery.surface.store(), pinned, TextScope::All);
        ["Ann Bell", "Bob Carr"].into_iter().find(|name| text.contains(name))
    };
    gallery.scroll(200.0);
    gallery.settle();
    assert_eq!(title(&gallery), Some("Ann Bell"));
    // A group has ten rows of two cards.
    let row = gallery.rect("deals-ground-7").height + 12.0;
    gallery.scroll(56.0 + 11.0 * row + 56.0);
    gallery.settle();
    assert_eq!(title(&gallery), Some("Bob Carr"));
    // Its text is where that of the heading is that scrolls.
    let pinned = gallery.rect("deals-pinned-0");
    assert_eq!((pinned.x, pinned.width), (0.0, 600.0), "nothing shines through beside it");
}

#[test]
fn a_long_gallery_only_has_what_is_on_the_screen() {
    let mut gallery = gallery(seeing(&["title"]));
    let rows = (0..20_000).map(|at| row(&format!("r{at:05}"), &[("title", text(&format!("R{at}")))]));
    gallery.get(rows, 2, true);
    gallery.settle();
    let cards = |gallery: &Phone| gallery.html().matches("role=\"treeitem\"").count();
    assert!((4..120).contains(&cards(&gallery)), "{}", cards(&gallery));
    gallery.press_all("ArrowRight End ArrowLeft");
    assert_eq!(gallery.at(), "19999");
    assert!(cards(&gallery) < 120, "{}", cards(&gallery));
}

/// Two columns: `Lead` with 1 and 2, and 3 below them, and `Won` with 5 and 6.
#[test]
fn the_arrows_go_to_the_card_that_is_there() {
    let mut gallery = groups();
    for (keys, expected) in [
        // To the side, from one to the next. In front of the first card is its heading.
        ("ArrowDown", "0"),
        ("ArrowRight", "1"),
        ("ArrowRight", "2"),
        ("ArrowRight", "3"),
        ("ArrowLeft ArrowLeft", "1"),
        ("ArrowLeft", "0"),
        // Down in the second column. The last row has no card there, and the heading has no column.
        ("ArrowDown ArrowRight", "2"),
        ("ArrowDown", "3"),
        ("ArrowDown", "4"),
        ("ArrowDown", "6"),
        ("ArrowUp ArrowUp ArrowUp", "2"),
        // The first column again, because people went there.
        ("ArrowLeft ArrowDown ArrowDown ArrowDown", "5"),
        ("Meta+ArrowUp", "0"),
        ("Meta+ArrowDown", "6"),
        ("Home", "0"),
    ] {
        gallery.press_all(keys);
        assert_eq!(gallery.at(), expected, "{keys}");
    }
    // On a heading, the arrows to the side close and open the group.
    gallery.press_all("ArrowLeft");
    assert_eq!(gallery.labels().len(), 4);
    gallery.press_all("ArrowRight");
    assert_eq!(gallery.labels().len(), 7);
}

#[test]
fn from_right_to_left_the_arrows_are_the_other_way_round() {
    let arabic = TraitOverrides::new().with::<Locale>(Locale::new("ar"));
    let mut gallery = drawn(600.0, ordered(), by_stage(), arabic, CollectionLook::default());
    let [a, b] = ["deals-card-1", "deals-card-2"].map(|id| gallery.rect(id));
    assert!(a.x > b.x && a.y == b.y);
    for (keys, expected) in [
        ("Home ArrowDown", "1"),
        ("ArrowLeft", "2"),
        ("ArrowRight", "1"),
        ("ArrowDown ArrowDown ArrowDown", "5"),
        ("ArrowLeft ArrowUp ArrowUp ArrowUp", "2"),
    ] {
        gallery.press_all(keys);
        assert_eq!(gallery.at(), expected, "{keys}");
    }
}

#[test]
fn shift_selects_the_records_on_the_way() {
    let mut gallery = groups();
    gallery.press_all("Home ArrowRight Shift+ArrowRight");
    assert_eq!(gallery.selected(), [1, 2]);
    gallery.press_all("Shift+ArrowDown");
    assert_eq!(gallery.selected(), [1, 2, 3]);
    // A heading cannot be selected. The records behind it can.
    gallery.press_all("Shift+ArrowDown");
    assert_eq!(gallery.selected(), [1, 2, 3, 5]);
    gallery.press_all("Shift+ArrowUp");
    assert_eq!(gallery.selected(), [1, 2, 3]);
    gallery.press_all("Shift+Meta+ArrowDown");
    assert_eq!(gallery.selected(), [1, 2, 3, 5, 6]);
    gallery.press_all("Shift+Meta+ArrowUp");
    assert_eq!(gallery.selected(), [1]);
}

#[test]
fn a_page_further_people_stay_in_their_column() {
    let mut gallery = long();
    gallery.press_all("Home ArrowRight ArrowRight");
    let column = gallery.rect("deals-card-2").x;
    gallery.press_all("PageDown");
    let below: usize = gallery.at().parse().expect("a line");
    assert!((12..30).contains(&below), "{below}");
    assert_eq!(gallery.rect(&format!("deals-card-{below}")).x, column);
    // A page further up is the heading, and below it the column where they were.
    gallery.press_all("PageUp");
    assert_eq!(gallery.at(), "0");
    gallery.press_all("ArrowDown");
    assert_eq!(gallery.at(), "2");
}

#[test]
fn a_tap_opens_a_card_and_enter_does_too() {
    let mut gallery = gallery(seeing(&["title"]));
    gallery.tap("deals-line-2");
    assert_eq!((gallery.opened().as_str(), gallery.selected()), ("c", vec![2]));
    gallery.press_all("ArrowLeft Enter");
    assert_eq!(gallery.opened(), "b");
}

/// What the system covers at the sides is no place for a card. People see the ground of the gallery there.
#[test]
fn cards_keep_clear_of_what_the_system_covers() {
    let traits = |left: f32| {
        english()
            .with::<SafeAreaInsets>(SafeAreaInsets::new(0.0, left, 21.0, left))
            .with::<ContainerSize>(ContainerSize::new(800.0, 700.0))
    };
    let bare = CollectionLook { is_footer_hidden: true, ..CollectionLook::default() };
    let gallery = drawn(800.0, deals(), seeing(&["title"]), traits(59.0), bare);
    let first = gallery.rect("deals-card-0");
    assert_eq!(first.x, 59.0 + 18.0);
    assert_eq!(gallery.columns(), (2, (800.0 - 118.0 - 36.0 - 12.0) / 2.0));
    assert_eq!(gallery.rect("deals-room").height, 21.0, "the last row comes to stand above the bar at the bottom");
}

/// A gallery that gets another shape is a new one, and shows what people saw.
#[test]
fn people_find_their_place_in_a_gallery_of_another_shape() {
    let made = Rc::new(Cell::new(None));
    let mut spec = seeing(&["title"]);
    spec.layout.kind = "gallery".to_owned();
    let making = Rc::clone(&made);
    let sheet = Sheet::on(Some(screen(600.0, 700.0)), deals(), spec, move |table| {
        let look = LocalSignal::new(CollectionLook::default());
        making.set(Some(look));
        CollectionView::builder().table(table).test_id("deals").look(look).build().into_any_view()
    });
    let look = made.get().expect("the gallery is there");
    let mut gallery = Phone::from(sheet);
    let rows = (0..500).map(|at| row(&format!("r{at:03}"), &[("title", text(&format!("R{at}")))]));
    gallery.get(rows, 2, true);
    gallery.settle();
    gallery.scroll(4_000.0);
    gallery.settle();
    let first = |gallery: &Phone| (0..500_usize).find(|at| gallery.has(&format!("deals-card-{at}"))).expect("a card");
    let before = first(&gallery);
    assert!(before > 20);
    gallery.act(|_| look.set(CollectionLook { rows: RowSize::Compact, ..CollectionLook::default() }));
    gallery.settle();
    gallery.follow("deals-grid");
    assert_eq!(gallery.columns_at(first(&gallery) + 6), 3);
    assert!(first(&gallery).abs_diff(before) <= 12, "{before} {}", first(&gallery));
}

impl Phone {
    /// How many cards are in the row of this one.
    fn columns_at(&self, at: usize) -> usize {
        let y = self.rect(&format!("deals-card-{at}")).y;
        let near = at.saturating_sub(9)..at + 9;
        near.map(|at| format!("deals-card-{at}")).filter(|id| self.has(id) && self.rect(id).y == y).count()
    }
}
