//! A board where there is room for one stage at a time.

use nativeview_tables::tables::{Scrollbars, Visual};

use super::*;

const TOUCH: u8 = NV_POINTER_TYPE_TOUCH;

fn phone() -> Phone {
    drawn(390.0, deals(), stages(), "en-US", CollectionLook::default())
}

impl Phone {
    /// The stage that people see, by its name.
    fn current(&self) -> Vec<String> {
        let html = self.html();
        let names = html.match_indices("data-testid=\"deals-name-").filter_map(|(at, _)| {
            let start = html[..at].rfind('<')?;
            let tag = &html[start..at + html[at..].find('>')?];
            (attribute(tag, "aria-selected") == "true").then(|| attribute(tag, "aria-label"))
        });
        names.map(|name| name.split(',').next().unwrap_or_default().to_owned()).collect()
    }

    /// Scrolls the row of stages to where it was asked to.
    fn go(&mut self) {
        self.follow("deals-lanes");
    }

    /// The name that the keys go from, as screen readers hear it.
    fn name(&self) -> String {
        let id = attribute(&self.tag("deals-names"), "aria-activedescendant");
        id.strip_prefix("deals-name-").unwrap_or(&id).to_owned()
    }

    fn type_in_names(&mut self, key: &str) {
        self.key("deals-names", key);
        self.settle();
        self.go();
    }

    /// How much of the line below a name there is.
    fn underline(&self, name: &str) -> f32 {
        let node = *self.surface.store().children(self.node(name)).last().expect("a line");
        self.surface.store().try_row::<Visual>(node).map_or(1.0, |row| row.opacity())
    }
}

#[test]
fn one_stage_is_there_at_a_time_and_the_names_stand_above_it() {
    let phone = phone();
    let [lead, won] = ["deals-lane-0", "deals-lane-4"].map(|id| phone.rect(id));
    assert_eq!((lead.width, won.width, won.x), (390.0, 390.0, 390.0));
    let [first, second] = ["deals-name-0", "deals-name-4"].map(|id| phone.rect(id));
    assert!(second.x >= first.x + first.width && second.x + second.width < 390.0, "{first:?} {second:?}");
    assert!(first.y + first.height <= lead.y);
    assert_eq!(phone.current(), ["Lead"]);
    assert_eq!(attribute(&phone.tag("deals-names"), "role"), "tablist");
    // What they add up to stands above the cards.
    assert!(phone.html().contains("80"));
}

#[test]
fn the_line_below_the_names_follows_the_finger() {
    let mut phone = phone();
    assert_eq!((phone.underline("deals-name-0"), phone.underline("deals-name-4")), (1.0, 0.0));
    scroll(&mut phone, "deals-lanes", 195.0, 0.0);
    assert_eq!((phone.underline("deals-name-0"), phone.underline("deals-name-4")), (0.5, 0.5));
    scroll(&mut phone, "deals-lanes", 390.0, 0.0);
    assert_eq!((phone.underline("deals-name-0"), phone.underline("deals-name-4")), (0.0, 1.0));
    assert_eq!(phone.current(), ["Won"]);
}

#[test]
fn a_tap_on_a_name_shows_its_stage() {
    let mut phone = phone();
    phone.tap("deals-name-4");
    phone.settle();
    phone.go();
    assert_eq!(phone.current(), ["Won"]);
}

#[test]
fn a_card_goes_to_the_stage_whose_name_it_is_dropped_on() {
    let mut phone = phone();
    take(&mut phone, "deals-card-1", TOUCH);
    assert!(phone.has("deals-hand"));
    let won = phone.middle("deals-name-4");
    drop_at(&mut phone, "deals-card-1", TOUCH, won);
    assert_eq!(phone.stages(), "lead: B E | won: A C D");
}

/// A card is as wide as the phone, so it would cover all the names.
#[test]
fn a_card_makes_room_for_the_names() {
    let mut phone = phone();
    let from = phone.middle("deals-card-1");
    take(&mut phone, "deals-card-1", TOUCH);
    let (size, below) = in_hand(&phone, (from.0 + 12.0, from.1 + 2.0));
    assert!(size == 1.0 && below < 0.0, "people hold it where they took it: {below}");
    for name in ["deals-name-4", "deals-name-0"] {
        let to = phone.middle(name);
        carry(&mut phone, "deals-card-1", TOUCH, to);
        let (size, below) = in_hand(&phone, to);
        assert!(size < 0.6 && below > 20.0, "{name}: {size} {below}");
    }
    carry(&mut phone, "deals-card-1", TOUCH, from);
    assert_eq!(in_hand(&phone, from).0, 1.0);
}

/// People hold a card over a name for a moment, and can put it between the cards of that stage then.
#[test]
fn a_card_that_is_held_over_a_name_opens_the_stage() {
    let mut phone = drawn(390.0, ordered(), stages(), "en-US", CollectionLook::default());
    take(&mut phone, "deals-card-1", TOUCH);
    let won = phone.middle("deals-name-4");
    carry(&mut phone, "deals-card-1", TOUCH, won);
    phone.wait(90);
    phone.go();
    assert_eq!(phone.current(), ["Won"]);
    assert!(phone.has("deals-hand"), "the card is still in the hand");
    let rect = phone.rect("deals-card-6");
    drop_at(&mut phone, "deals-card-1", TOUCH, (rect.x + rect.width / 2.0, rect.y + rect.height * 0.2));
    assert_eq!(phone.stages(), "lead: B E | won: C A D");
}

#[test]
fn hidden_stages_are_among_the_names() {
    let mut phone = phone();
    phone.tap("deals-options-0");
    phone.settle();
    phone.choose("hide");
    phone.go();
    assert_eq!((phone.stages().as_str(), phone.current()), ("(lead) | won: C D", vec!["Won".to_owned()]));
    assert!(!phone.has("deals-tray"));
    let [lead, won] = ["deals-name-0", "deals-name-1"].map(|id| phone.rect(id));
    assert!(won.x < lead.x, "the hidden one comes last");
    phone.tap("deals-name-0");
    phone.settle();
    phone.go();
    assert_eq!((phone.stages().as_str(), phone.current()), ("lead: A B E | won: C D", vec!["Lead".to_owned()]));
}

/// The window gets narrower, as when a tablet shows two apps.
#[test]
fn another_width_does_not_change_the_stage() {
    let mut spec = stages();
    spec.groups = vec![Group::new("owner")];
    let mut board = drawn(700.0, deals(), spec, "en-US", CollectionLook::default());
    let rows = (0..24).map(|at| {
        let owner = EntityValue::Ref(format!("p{}", at % 8).as_str().into());
        row(&format!("r{at:02}"), &[("title", text(&format!("R{at}"))), ("owner", owner)])
    });
    board.get(rows, 2, true);
    board.settle();
    scroll(&mut board, "deals-lanes", 10.0 + 3.0 * 288.0, 0.0);
    board.resize_screen(390.0, 700.0);
    board.settle();
    board.go();
    assert_eq!(board.current(), ["p3"]);

    // At the first stage, nobody has scrolled after that either.
    let mut board = drawn(700.0, deals(), stages(), "en-US", CollectionLook::default());
    for width in [390.0, 700.0] {
        board.resize_screen(width, 700.0);
        board.settle();
        board.go();
    }
    let asked = board.surface.store().try_row::<Scroll>(board.node("deals-lanes")).and_then(|row| row.requested_scroll_x());
    assert_eq!(asked.unwrap_or_default(), 0.0);
}

/// They are what tabs are: one stop of the Tab key, and the arrows go from one to the next.
#[test]
fn the_keys_go_from_name_to_name() {
    for (locale, next, last) in [("en-US", "ArrowRight", "ArrowLeft"), ("ar", "ArrowLeft", "ArrowRight")] {
        let mut phone = drawn(390.0, deals(), stages(), locale, CollectionLook::default());
        assert_eq!(attribute(&phone.tag("deals-names"), "tabindex"), "0", "{locale}");
        assert_eq!(phone.name(), "0");
        phone.type_in_names(next);
        assert_eq!((phone.name(), phone.current()), ("4".to_owned(), vec!["Won".to_owned()]), "{locale}");
        phone.type_in_names(next);
        assert_eq!((phone.name(), phone.current()), ("0".to_owned(), vec!["Lead".to_owned()]), "{locale}");
        phone.type_in_names(last);
        phone.type_in_names("Home");
        assert_eq!(phone.name(), "0");
        phone.type_in_names("End");
        assert_eq!((phone.name(), phone.current()), ("4".to_owned(), vec!["Won".to_owned()]), "{locale}");
        // Whoever swipes goes on from there.
        scroll(&mut phone, "deals-lanes", 0.0, 0.0);
        assert_eq!(phone.name(), "0", "{locale}");
        // These mean something else, or nothing.
        for key in ["ArrowDown", "Shift+ArrowRight", "Meta+ArrowLeft", "x"] {
            phone.key("deals-names", key);
            phone.settle();
            assert_eq!(phone.name(), "0", "{locale} {key}");
        }
    }
}

/// People go past a hidden stage without opening it.
#[test]
fn a_hidden_stage_opens_with_the_keyboard() {
    let mut phone = phone();
    phone.tap("deals-options-0");
    phone.settle();
    phone.choose("hide");
    phone.go();
    assert_eq!((phone.stages().as_str(), phone.name().as_str()), ("(lead) | won: C D", "1"));
    assert!(attribute(&phone.tag("deals-name-0"), "aria-label").ends_with("Hidden"));
    phone.type_in_names("ArrowRight");
    assert_eq!((phone.stages().as_str(), phone.name().as_str()), ("(lead) | won: C D", "0"));
    assert_eq!(phone.current(), ["Won"]);
    phone.type_in_names("Enter");
    assert_eq!((phone.stages().as_str(), phone.current()), ("lead: A B E | won: C D", vec!["Lead".to_owned()]));
    assert_eq!(phone.name(), "0");
    assert!(!attribute(&phone.tag("deals-name-0"), "aria-label").ends_with("Hidden"));
}

/// A stage opens under a card that is held over its name. If its name went to the middle then, the next one would be under
/// the finger, and so on.
#[test]
fn the_names_stay_where_they_are_under_a_card() {
    let mut phone = many_stages(390.0);
    let asked = |phone: &Phone| {
        let row = phone.surface.store().try_row::<Scroll>(phone.node("deals-names"));
        row.map(|row| row.requested_scroll_x()).unwrap_or_default()
    };
    let before = asked(&phone);
    take(&mut phone, "deals-card-1", TOUCH);
    let name = phone.middle("deals-name-6");
    carry(&mut phone, "deals-card-1", TOUCH, name);
    phone.wait(90);
    phone.go();
    assert_eq!(phone.current(), ["p02"]);
    assert_eq!(asked(&phone), before);
    drop_at(&mut phone, "deals-card-1", TOUCH, name);
    assert_eq!(owner(&mut phone, "r00"), "p02");
    phone.wait(60);
    assert_ne!(asked(&phone), before, "then they follow");
}

/// The names say where people are, and a bar over them would hide what they say.
#[test]
fn a_narrow_board_shows_no_bars_to_scroll() {
    let mut phone = phone();
    let bars = |phone: &Phone, id: &str| phone.surface.store().row::<Scroll>(phone.node(id)).scrollbars();
    assert_eq!(["deals-names", "deals-lanes"].map(|id| bars(&phone, id)), [Scrollbars::Never; 2]);
    phone.resize_screen(1_000.0, 700.0);
    phone.wait(4);
    assert_eq!(bars(&phone, "deals-lanes"), Scrollbars::Auto);
}
