//! How wide an overlay is, and its contents with it.

use nativeview_store::{Length, NodeId, Transaction};
use nativeview_tables::tables::{
    AnchorSizeMatch, Direction, FlexDirection, Layout, Overlay, OverlayFlags, TextContent,
};

use super::{EDGE, Menu, PADDING, ROW, flags, px};

const WINDOW: (f32, f32) = (402.0, 874.0);

#[test]
fn a_menu_that_its_anchor_widens_has_rows_as_wide() {
    let ui = Menu::open(WINDOW, [20.0, 100.0, 252.0, 44.0], (232.0, 3));
    assert_eq!(ui.painted(ui.menu), [20.0, 148.0, 252.0, 98.0]);
    assert_eq!(ui.in_menu(ui.rows[0]), [4.0, 4.0, 244.0, ROW]);
    ui.check();
}

#[test]
fn a_menu_follows_an_anchor_that_gets_narrower_and_wider_again() {
    let mut ui = Menu::open(WINDOW, [20.0, 100.0, 252.0, 44.0], (232.0, 3));
    for (anchor, menu) in [(200.0, 232.0), (240.0, 240.0), (232.0, 232.0), (252.0, 252.0), (10.0, 232.0), (300.0, 300.0)] {
        ui.anchor_width(anchor);
        assert_eq!(ui.size(), (menu, 98.0), "beside an anchor of {anchor}");
        ui.check();
    }
}

#[test]
fn a_menu_wider_than_its_anchor_keeps_its_own_width() {
    let mut ui = Menu::open(WINDOW, [20.0, 100.0, 120.0, 44.0], (232.0, 3));
    assert_eq!(ui.size(), (232.0, 98.0));
    ui.check();
    ui.anchor_width(130.0);
    assert_eq!(ui.size(), (232.0, 98.0));
    let moved = ui.scene.changed_rects().expect("an exact list").to_vec();
    assert_eq!(moved, [ui.anchor], "nothing in the menu is laid out again");
}

#[test]
fn the_width_of_the_anchor_beats_the_max_width_of_the_menu() {
    let own = |max: f32| move |tx: &mut Transaction<'_>, ui: &Menu| {
        tx.edit::<Layout>(ui.menu).max_width(px(max));
    };
    // `min-width` beats `max-width`.
    let ui = Menu::open_with(WINDOW, [20.0, 100.0, 252.0, 44.0], (232.0, 3), own(200.0));
    assert_eq!(ui.size().0, 252.0);
    ui.check();
    let mut ui = Menu::open_with(WINDOW, [20.0, 100.0, 100.0, 44.0], (232.0, 3), own(200.0));
    assert_eq!(ui.size().0, 200.0);
    ui.check();
    ui.anchor_width(210.0);
    assert_eq!(ui.size().0, 210.0);
    ui.check();
}

#[test]
fn the_wider_one_of_the_anchor_and_the_min_width_counts() {
    let mut ui = Menu::open_with(WINDOW, [20.0, 100.0, 252.0, 44.0], (100.0, 3), |tx, ui| {
        tx.edit::<Layout>(ui.menu).min_width(px(300.0));
    });
    assert_eq!(ui.size().0, 300.0);
    ui.check();
    ui.anchor_width(320.0);
    assert_eq!(ui.size().0, 320.0);
    ui.check();
    let menu = ui.menu;
    ui.commit(|tx| {
        tx.edit::<Layout>(menu).min_width(Length::percent(90.0));
    });
    assert_eq!(ui.size().0, 362.0, "90% of the window");
    ui.check();
}

#[test]
fn a_menu_is_never_wider_than_the_window() {
    let mut ui = Menu::open_with(WINDOW, [0.0, 100.0, 402.0, 44.0], (232.0, 3), |tx, ui| {
        tx.edit::<Layout>(ui.menu).min_width(px(500.0));
    });
    assert_eq!(ui.painted(ui.menu), [EDGE, 148.0, 402.0 - 2.0 * EDGE, 98.0]);
    ui.check();
    ui.set_window(874.0, 402.0);
    assert_eq!(ui.size().0, 500.0);
    ui.check();
}

/// Adds `text` as the last thing in the menu.
fn add_text(tx: &mut Transaction<'_>, ui: &Menu, text: &str) -> NodeId {
    let node = tx.create();
    tx.edit::<TextContent>(node).text(text);
    tx.edit::<Layout>(node).flex_shrink(0.0);
    tx.set_children(ui.menu, &[ui.list, node]);
    node
}

const TEXT: &str = "What a member of this group may see and change, and what the others are told about it.";

/// How high `text` is in a box `width` wide.
fn text_height(width: f32) -> f32 {
    let mut text = NodeId::NULL;
    let ui = Menu::open_with(WINDOW, [20.0, 100.0, 10.0, 44.0], (20.0, 0), |tx, ui| {
        tx.edit::<Layout>(ui.menu).width(px(width + 2.0 * PADDING));
        text = add_text(tx, ui, TEXT);
    });
    let [_, _, laid_out, height] = ui.in_menu(text);
    assert_eq!(laid_out, width);
    height
}

#[test]
fn text_wraps_in_the_width_that_the_anchor_gives_and_the_height_follows() {
    let mut text = NodeId::NULL;
    let mut ui = Menu::open_with(WINDOW, [20.0, 100.0, 300.0, 44.0], (80.0, 1), |tx, ui| {
        tx.edit::<Layout>(ui.menu).width(px(120.0));
        text = add_text(tx, ui, TEXT);
    });
    let (at_112, at_292) = (text_height(112.0), text_height(292.0));
    assert!(at_292 < at_112, "a wider text has fewer lines: {at_292} and {at_112}");
    let around = 2.0 * PADDING + ROW;
    assert_eq!(ui.size(), (300.0, around + at_292));
    assert_eq!(ui.in_menu(text), [4.0, 34.0, 292.0, at_292]);
    ui.check();
    ui.anchor_width(50.0);
    assert_eq!(ui.size(), (120.0, around + at_112));
    ui.check();
    ui.anchor_width(300.0);
    assert_eq!(ui.size(), (300.0, around + at_292));
    ui.check();
    // Above its anchor it ends where it always does, however high it is.
    ui.anchor_at(20.0, 820.0);
    let [_, y, _, height] = ui.painted(ui.menu);
    assert_eq!((height, y + height), (around + at_292, 816.0));
    ui.check();
}

#[test]
fn a_box_with_a_ratio_grows_in_both_directions() {
    let mut cover = NodeId::NULL;
    let mut ui = Menu::open_with(WINDOW, [20.0, 100.0, 208.0, 44.0], (108.0, 1), |tx, ui| {
        cover = tx.create();
        tx.edit::<Layout>(ui.menu).width(px(108.0));
        tx.edit::<Layout>(cover).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.set_children(ui.menu, &[ui.list, cover]);
    });
    assert_eq!(ui.in_menu(cover), [4.0, 34.0, 200.0, 100.0]);
    assert_eq!(ui.size(), (208.0, 138.0));
    ui.check();
    ui.anchor_width(20.0);
    assert_eq!(ui.size(), (108.0, 88.0));
    ui.check();
    // The menu itself can have one, too.
    let mut ui = Menu::open_with(WINDOW, [20.0, 100.0, 20.0, 44.0], (20.0, 0), |tx, ui| {
        tx.edit::<Layout>(ui.menu).width(px(100.0)).aspect_ratio(Some(2.0));
    });
    assert_eq!(ui.size(), (100.0, 50.0));
    ui.check();
    ui.anchor_width(200.0);
    assert_eq!(ui.size(), (200.0, 100.0));
    ui.check();
}

#[test]
fn a_share_of_the_width_in_a_menu_that_fits_its_contents() {
    let mut cover = NodeId::NULL;
    let mut ui = Menu::open_with(WINDOW, [20.0, 100.0, 20.0, 44.0], (108.0, 1), |tx, ui| {
        cover = tx.create();
        tx.edit::<Layout>(cover).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.set_children(ui.menu, &[ui.list, cover]);
    });
    assert_eq!(ui.size(), (108.0, 88.0));
    assert_eq!(ui.in_menu(cover), [4.0, 34.0, 100.0, 50.0]);
    ui.check();
    ui.anchor_width(208.0);
    assert_eq!(ui.size(), (208.0, 138.0));
    assert_eq!(ui.in_menu(cover), [4.0, 34.0, 200.0, 100.0]);
    ui.check();
    ui.anchor_width(20.0);
    assert_eq!(ui.size(), (108.0, 88.0));
    assert_eq!(ui.in_menu(cover), [4.0, 34.0, 100.0, 50.0]);
    ui.check();
    // Steady-state clean frames with a ratio-bearing auto-width overlay allocate 0 bytes.
    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        for _ in 0..32 {
            assert!(!ui.idle_frame().layout_ran);
        }
    });
    assert_eq!(allocs, 0, "idle frames allocated {allocs} times");
}

#[test]
fn a_height_that_is_set_stays_when_the_width_changes() {
    let mut half = NodeId::NULL;
    let mut ui = Menu::open_with(WINDOW, [20.0, 100.0, 252.0, 44.0], (232.0, 1), |tx, ui| {
        half = tx.create();
        tx.edit::<Layout>(ui.menu).height(px(150.0));
        tx.edit::<Layout>(half).height(Length::percent(50.0)).flex_shrink(0.0);
        tx.set_children(ui.menu, &[ui.list, half]);
    });
    assert_eq!(ui.size(), (252.0, 150.0));
    assert_eq!(ui.in_menu(half)[3], 71.0, "half of what the padding leaves");
    ui.check();
    ui.anchor_width(300.0);
    assert_eq!(ui.size(), (300.0, 150.0));
    ui.check();
}

#[test]
fn rows_that_begin_on_the_right_end_at_the_right_edge_of_the_wider_menu() {
    let mut ui = Menu::open_with(WINDOW, [20.0, 100.0, 252.0, 44.0], (132.0, 3), |tx, _| {
        tx.edit::<Layout>(NodeId::ROOT).direction(Direction::Rtl);
    });
    for width in [252.0, 100.0, 300.0] {
        ui.anchor_width(width);
        let (menu, _) = ui.size();
        assert_eq!(menu, width.max(132.0));
        let [x, _, label, _] = ui.in_menu(ui.labels[1]);
        assert_eq!(x + label, menu - PADDING, "a label begins at the right edge of a menu of {menu}");
        ui.check();
    }
}

#[test]
fn a_menu_matches_its_anchor_as_it_did() {
    let matching = |ui: &mut Menu, matched: AnchorSizeMatch, options: OverlayFlags| {
        let menu = ui.menu;
        ui.commit(|tx| {
            tx.edit::<Overlay>(menu).size_match(matched).options(options);
        });
        ui.size()
    };
    let bare = OverlayFlags::OPEN | OverlayFlags::FLIP;
    let mut ui = Menu::open(WINDOW, [20.0, 100.0, 180.0, 44.0], (232.0, 3));
    for options in [bare, flags()] {
        assert_eq!(matching(&mut ui, AnchorSizeMatch::Width, options), (180.0, 98.0));
        ui.check();
        assert_eq!(matching(&mut ui, AnchorSizeMatch::Height, options), (232.0, 44.0));
        assert_eq!(ui.reach(), 3.0 * ROW - 36.0, "the list scrolls in what is left");
        ui.check();
        assert_eq!(matching(&mut ui, AnchorSizeMatch::Both, options), (180.0, 44.0));
        ui.check();
    }
    let menu = ui.menu;
    ui.commit(|tx| {
        tx.edit::<Overlay>(menu).size_match(AnchorSizeMatch::Width).options(bare);
        tx.edit::<Layout>(menu).max_width(px(150.0));
    });
    assert_eq!(ui.size().0, 150.0);
    ui.check();
    ui.commit(|tx| {
        tx.edit::<Layout>(menu).max_width(Length::AUTO).min_width(px(200.0));
    });
    assert_eq!(ui.size().0, 200.0);
    ui.check();
    assert_eq!(matching(&mut ui, AnchorSizeMatch::None, bare), (232.0, 98.0));
    ui.check();
}

#[test]
fn a_menu_of_which_the_padding_is_wider_than_the_window_is_as_wide_as_its_padding() {
    let ui = Menu::open_with((40.0, 40.0), [0.0, 0.0, 10.0, 10.0], (60.0, 0), |tx, ui| {
        tx.edit::<Layout>(ui.menu)
            .flex_direction(FlexDirection::Column)
            .padding_left(px(30.0))
            .padding_right(px(30.0))
            .padding_top(px(30.0))
            .padding_bottom(px(30.0));
    });
    assert_eq!(ui.size(), (60.0, 60.0));
    ui.check();
}
