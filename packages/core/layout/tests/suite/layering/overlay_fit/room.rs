//! Less room than an overlay wants: a low window, an anchor near an edge.

use nativeview_store::{Length, NodeId, Transaction};
use nativeview_tables::tables::{
    FlexDirection, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, Scroll, ScrollAxes, TextContent,
    Visual,
};

use super::{EDGE, GAP, Menu, PADDING, ROW, flags, px};

/// Below an anchor that ends at 76, 112 of a window 200 high are left. Beside it is no room.
const LOW: (f32, f32) = (300.0, 200.0);
const ANCHOR: [f32; 4] = [20.0, 40.0, 252.0, 36.0];
const ROOM: f32 = 200.0 - EDGE - 76.0 - GAP;

#[test]
fn a_list_in_a_low_window_can_be_scrolled_to_its_end() {
    let mut ui = Menu::open(LOW, ANCHOR, (232.0, 10));
    assert_eq!(ui.painted(ui.menu), [20.0, 80.0, 252.0, ROOM]);
    assert_eq!(ui.in_menu(ui.list), [4.0, 4.0, 244.0, ROOM - 2.0 * PADDING]);
    assert_eq!(ui.reach(), 10.0 * ROW - 104.0);
    ui.scene.set_scroll_offset_clamped(&ui.store, ui.list, 0.0, f32::MAX);
    ui.idle_frame();
    let last = ui.scene.visual_rect_of(&ui.store, ui.rows[9]).expect("the last row");
    assert_eq!(last.y + last.height, 200.0 - EDGE - PADDING, "the last row ends in the menu");
    ui.check();
}

#[test]
fn a_menu_is_whole_again_when_there_is_room_again() {
    let mut ui = Menu::open(LOW, ANCHOR, (232.0, 10));
    ui.scene.set_scroll_offset_clamped(&ui.store, ui.list, 0.0, 196.0);
    ui.idle_frame();
    // A little more room: the end of the list stays at the end of the menu.
    ui.set_window(LOW.0, 250.0);
    assert_eq!(ui.size(), (252.0, 162.0));
    assert_eq!(ui.scene.scroll_offset(ui.list), (0.0, 146.0));
    ui.check();
    ui.set_window(LOW.0, 500.0);
    assert_eq!(ui.size(), (252.0, 308.0));
    assert_eq!((ui.reach(), ui.scene.scroll_offset(ui.list)), (0.0, (0.0, 0.0)));
    ui.check();
    ui.set_window(LOW.0, LOW.1);
    assert_eq!(ui.size(), (252.0, ROOM));
    ui.check();
}

#[test]
fn the_side_that_a_menu_takes_does_not_depend_on_where_it_was() {
    // 308 high: below 388 at most, above from 320 on, and in between where more room is.
    let window = (874.0, 740.0);
    let mut ui = Menu::open(window, [20.0, 40.0, 252.0, 36.0], (232.0, 10));
    let steps = [40.0, 384.0, 388.0, 392.0, 396.0, 700.0, 392.0, 384.0, 300.0, 40.0, 700.0, 310.0, 330.0];
    let mut sides = Vec::new();
    for y in steps {
        ui.anchor_at(20.0, y);
        ui.check();
        sides.push(ui.scene.resolved_overlay(ui.menu).expect("the menu").placement == OverlayPlacement::BottomStart);
    }
    assert_eq!(sides, steps.map(|y| y <= 384.0), "below as long as all of it fits there");

    // Nowhere enough: the side with more room, also right after the other one had less than now.
    let mut ui = Menu::open((300.0, 300.0), [20.0, 40.0, 252.0, 36.0], (232.0, 10));
    for y in [40.0, 220.0, 130.0, 134.0, 126.0, 40.0, 134.0, 220.0, 126.0] {
        ui.anchor_at(20.0, y);
        let is_below = 300.0 - (y + 36.0) >= y;
        let [_, top, _, height] = ui.painted(ui.menu);
        let expected = if is_below { [y + 40.0, 300.0 - EDGE] } else { [EDGE, y - GAP] };
        assert_eq!([top, top + height], expected, "beside an anchor at {y}");
        ui.check();
    }
}

#[test]
fn contents_that_change_while_there_is_little_room_are_laid_out_in_it() {
    let mut ui = Menu::open(LOW, ANCHOR, (232.0, 10));
    let list = ui.list;
    let rows = ui.rows.clone();
    // Fewer rows than fit, as many as fit to the pixel, and more again.
    ui.commit(|tx| tx.set_children(list, &rows[..2]));
    assert_eq!(ui.size(), (252.0, 68.0));
    ui.check();
    ui.commit(|tx| {
        tx.set_children(list, &rows[..3]);
        tx.edit::<Layout>(rows[2]).height(px(ROOM - 2.0 * PADDING - 2.0 * ROW));
    });
    assert_eq!((ui.size(), ui.reach()), ((252.0, ROOM), 0.0));
    ui.check();
    ui.commit(|tx| {
        tx.edit::<Layout>(rows[2]).height(px(ROOM - 2.0 * PADDING - 2.0 * ROW + 1.0));
    });
    assert_eq!((ui.size(), ui.reach()), ((252.0, ROOM), 1.0));
    ui.check();
    ui.commit(|tx| {
        tx.edit::<Layout>(rows[2]).height(px(ROOM - 2.0 * PADDING - 2.0 * ROW - 1.0));
    });
    assert_eq!((ui.size(), ui.reach()), ((252.0, ROOM - 1.0), 0.0));
    ui.check();
    // Wider than the anchor, and as wide as it.
    for (label, width) in [(270.0, 278.0), (244.0, 252.0), (100.0, 252.0)] {
        let labels = ui.labels.clone();
        ui.commit(|tx| {
            for &node in &labels {
                tx.edit::<Layout>(node).width(px(label));
            }
        });
        assert_eq!(ui.size().0, width, "with labels of {label}");
        ui.check();
    }
    ui.commit(|tx| tx.set_children(list, &rows));
    assert_eq!(ui.size(), (252.0, ROOM));
    ui.check();
}

#[test]
fn a_min_height_beats_the_room() {
    let mut ui = Menu::open_with(LOW, ANCHOR, (232.0, 10), |tx, ui| {
        tx.edit::<Layout>(ui.menu).min_height(px(150.0));
    });
    // It stays in the window as far as it can.
    assert_eq!(ui.painted(ui.menu), [20.0, 200.0 - EDGE - 150.0, 252.0, 150.0]);
    ui.check();
    let menu = ui.menu;
    ui.commit(|tx| {
        tx.edit::<Layout>(menu).min_height(px(90.0)).max_height(px(100.0));
    });
    assert_eq!(ui.size(), (252.0, 100.0));
    ui.check();
}

#[test]
fn a_share_of_the_height_is_one_of_a_height_that_is_set() {
    let mut half = NodeId::NULL;
    let mut ui = Menu::open_with(LOW, ANCHOR, (232.0, 0), |tx, ui| {
        half = tx.create();
        let (tall, inner) = (tx.create(), tx.create());
        tx.edit::<Layout>(tall).height(px(300.0)).flex_shrink(0.0);
        tx.edit::<Layout>(inner).height(px(10.0));
        tx.edit::<Layout>(half).height(Length::percent(50.0)).flex_shrink(0.0);
        tx.set_children(half, &[inner]);
        tx.set_children(ui.menu, &[tall, half]);
    });
    // The room holds the menu, but its own height is still that of its contents.
    assert_eq!((ui.size().1, ui.in_menu(half)[3]), (ROOM, 10.0));
    ui.check();
    let menu = ui.menu;
    ui.commit(|tx| {
        tx.edit::<Layout>(menu).height(px(150.0));
    });
    assert_eq!((ui.size().1, ui.in_menu(half)[3]), (ROOM, 52.0));
    ui.check();
}

#[test]
fn a_menu_beside_its_anchor_wraps_in_the_width_there_is() {
    const TEXT: &str = "What a member of this group may see and change, and what the others are told about it.";
    let mut text = NodeId::NULL;
    let mut ui = Menu::open_with((400.0, 600.0), [8.0, 100.0, 200.0, 36.0], (20.0, 0), |tx, ui| {
        text = tx.create();
        tx.edit::<TextContent>(text).text(TEXT);
        tx.edit::<Layout>(text).flex_shrink(0.0);
        tx.set_children(ui.menu, &[text]);
        tx.edit::<Overlay>(ui.menu).placement(OverlayPlacement::RightStart).options(flags().difference(OverlayFlags::FLIP));
    });
    let [x, y, width, height] = ui.painted(ui.menu);
    assert_eq!([x, y, width], [212.0, 100.0, 400.0 - 212.0 - EDGE]);
    assert_eq!(ui.in_menu(text)[2], width - 2.0 * PADDING);
    ui.check();
    // With less room it is narrower and higher.
    ui.anchor_at(48.0, 100.0);
    let (narrower, higher) = ui.size();
    assert_eq!(narrower, 400.0 - 252.0 - EDGE);
    assert!(higher > height, "{higher} and {height}");
    ui.check();
}

#[test]
fn a_menu_that_only_shifts_is_no_larger_than_the_window() {
    let ui = Menu::open_with((300.0, 200.0), [20.0, 40.0, 50.0, 36.0], (400.0, 10), |tx, ui| {
        tx.edit::<Overlay>(ui.menu).options(OverlayFlags::OPEN | OverlayFlags::SHIFT);
    });
    assert_eq!(ui.painted(ui.menu), [EDGE, EDGE, 284.0, 184.0]);
    assert_eq!(ui.reach(), 10.0 * ROW - 176.0);
    ui.check();
}

#[test]
fn a_menu_opens_at_the_row_that_it_is_asked_for() {
    let mut ui = Menu::open_with(LOW, ANCHOR, (232.0, 10), |tx, ui| {
        tx.edit::<Scroll>(ui.list).requested_scroll_y(Some(150.0)).requested_scroll_seq(1);
    });
    assert_eq!(ui.scene.scroll_offset(ui.list), (0.0, 150.0), "how far it reaches depends on the room");
    ui.check();
    // Closed and opened again, with another request in the same frame.
    let (menu, list) = (ui.menu, ui.list);
    ui.commit(|tx| {
        tx.edit::<Overlay>(menu).options(flags().difference(OverlayFlags::OPEN));
    });
    assert!(ui.scene.open_overlays().is_empty());
    ui.commit(|tx| {
        tx.edit::<Overlay>(menu).options(flags());
        tx.edit::<Scroll>(list).requested_scroll_y(Some(500.0)).requested_scroll_seq(2);
    });
    assert_eq!(ui.scene.scroll_offset(ui.list), (0.0, 196.0));
    ui.check();
}

/// Takes the anchor from the menu, and makes it a dialog.
fn as_dialog(tx: &mut Transaction<'_>, ui: &Menu) {
    tx.edit::<Overlay>(ui.menu).layer(OverlayLayer::Modal).anchor_id("").options(OverlayFlags::OPEN);
}

#[test]
fn a_dialog_larger_than_the_window_has_its_contents_in_it() {
    let mut ui = Menu::open_with(LOW, ANCHOR, (232.0, 10), as_dialog);
    assert_eq!(ui.painted(ui.menu), [34.0, EDGE, 232.0, 184.0], "in the middle of the window");
    assert_eq!(ui.reach(), 10.0 * ROW - 176.0);
    ui.check();
    ui.set_window(200.0, 200.0);
    assert_eq!(ui.painted(ui.menu), [EDGE, EDGE, 184.0, 184.0]);
    ui.check();
    ui.set_window(600.0, 600.0);
    assert_eq!(ui.painted(ui.menu), [184.0, 146.0, 232.0, 308.0]);
    ui.check();
    // A sheet at the bottom takes the whole width.
    let menu = ui.menu;
    ui.commit(|tx| {
        tx.edit::<Layout>(menu).inset_left(px(0.0)).inset_right(px(0.0)).inset_bottom(px(0.0)).max_height(Length::percent(50.0));
    });
    assert_eq!(ui.painted(ui.menu), [0.0, 300.0, 600.0, 300.0]);
    ui.check();
}

#[test]
fn a_menu_that_scrolls_itself_reaches_its_end() {
    let mut ui = Menu::open_with(LOW, ANCHOR, (232.0, 10), |tx, ui| {
        tx.edit::<Visual>(ui.menu).overflow_y(Overflow::Auto);
        tx.edit::<Scroll>(ui.menu).axes(ScrollAxes::Vertical);
        tx.edit::<Visual>(ui.list).overflow_y(Overflow::Visible);
        tx.edit::<Layout>(ui.list).flex_shrink(0.0).flex_direction(FlexDirection::Column);
        tx.detach::<Scroll>(ui.list);
    });
    ui.scene.set_scroll_offset_clamped(&ui.store, ui.menu, 0.0, f32::MAX);
    ui.idle_frame();
    let last = ui.scene.visual_rect_of(&ui.store, ui.rows[9]).expect("the last row");
    let end = 200.0 - EDGE;
    assert!((end - PADDING..=end).contains(&(last.y + last.height)), "the last row ends at {}", last.y + last.height);
    ui.check();
}

#[test]
fn a_menu_is_painted_as_large_as_it_is_laid_out_on_every_pixel_grid() {
    for scale in [1.0, 1.5, 2.0, 2.625, 3.0] {
        for y in [33.3, 40.17, 61.9] {
            let mut ui = Menu::open((411.43, 213.7), [20.3, y, 251.77, 36.4], (231.6, 10));
            ui.viewport.scale_factor = scale;
            ui.scene.set_viewport(ui.viewport);
            ui.idle_frame();
            super::assert_no_history(&ui.store, &ui.scene, ui.viewport);
            let pixels = ui.size().1 * scale;
            assert!((pixels - pixels.round()).abs() < 1e-2, "{pixels} pixels at {scale}");
        }
    }
}
