//! What is anchored in a page follows it while the page scrolls, between two commits of the app.

use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{
    AnchorPlacement, DebugId, FlexDirection, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement,
    Position, Responsive, Scroll, TextContent, Visual,
};

const COLUMN: f32 = 8.0;
const ROW: f32 = 16.0;
const NAMES: [&str; 8] = ["One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight"];

fn text(tx: &mut Transaction<'_>, text: &str, columns: f32) -> NodeId {
    let node = tx.create();
    tx.edit::<TextContent>(node).text(text);
    tx.edit::<Layout>(node).width(Length::points(columns * COLUMN)).height(Length::points(ROW)).flex_shrink(0.0);
    node
}

/// A page of 40 by 12 cells with "Anchor" across its row 6, and what `anchored` puts beside it. Returns the page.
fn open(anchored: impl FnOnce(&mut Transaction<'_>) -> NodeId) -> (NodeStore, TuiBackend, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let page = tx.create();
    tx.edit::<Layout>(page)
        .flex_direction(FlexDirection::Column)
        .width(Length::points(40.0 * COLUMN))
        .height(Length::points(12.0 * ROW));
    tx.edit::<Visual>(page).overflow_y(Overflow::Hidden);
    tx.edit::<Scroll>(page);
    let (before, anchor, after) = (text(&mut tx, "", 1.0), text(&mut tx, "Anchor", 40.0), text(&mut tx, "", 1.0));
    tx.edit::<Layout>(before).height(Length::points(6.0 * ROW));
    tx.edit::<Layout>(after).height(Length::points(40.0 * ROW));
    tx.edit::<DebugId>(anchor).id("anchor");
    tx.edit::<Responsive>(anchor).anchor_name("anchor");
    tx.set_children(page, &[before, anchor, after]);
    let anchored = anchored(&mut tx);
    tx.set_children(NodeId::ROOT, &[page, anchored]);
    tx.commit_into(&mut changes);
    let mut tui = TuiBackend::new(40, 12);
    tui.commit(&store, &changes).expect("the first commit");
    (store, tui, page)
}

/// The words in each row of the terminal.
fn rows(tui: &TuiBackend) -> Vec<String> {
    let mut rows: Vec<String> = tui
        .snapshot_text()
        .lines()
        .map(|line| line.replace(|c: char| !c.is_ascii_alphabetic(), " ").split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    rows.resize(12, String::new());
    rows
}

#[test]
fn a_menu_shows_as_many_of_its_rows_as_there_is_room_for() {
    let (store, mut tui, page) = open(|tx| {
        let (menu, list) = (tx.create(), tx.create());
        let names = NAMES.map(|name| text(tx, name, 10.0));
        tx.edit::<Layout>(menu).flex_direction(FlexDirection::Column);
        tx.edit::<Overlay>(menu)
            .layer(OverlayLayer::Menu)
            .anchor_id("anchor")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(0.0)
            .viewport_padding_px(0.0)
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT | OverlayFlags::AUTO_SIZE);
        tx.edit::<Layout>(list).flex_direction(FlexDirection::Column).min_height(Length::points(0.0));
        tx.edit::<Visual>(list).overflow_y(Overflow::Hidden);
        tx.edit::<Scroll>(list);
        tx.set_children(list, &names);
        tx.set_children(menu, &[list]);
        menu
    });
    let blank = String::new;
    let names = |count: usize| NAMES[..count].iter().map(ToString::to_string);
    // Above the anchor are 6 rows, and 5 below it.
    let expected: Vec<_> = names(6).chain(["Anchor".to_owned()]).chain((0..5).map(|_| blank())).collect();
    assert_eq!(rows(&tui), expected);
    for (scrolled, shown) in [(1, 6), (2, 7), (3, 8), (4, 8)] {
        assert!(tui.scroll_by(&store, page, 0.0, ROW));
        let mut expected: Vec<_> = (0..6 - scrolled).map(|_| blank()).chain(["Anchor".to_owned()]).chain(names(shown)).collect();
        expected.resize(12, blank());
        assert_eq!(rows(&tui), expected, "scrolled by {scrolled} rows");
    }
}

#[test]
fn a_box_in_the_tree_moves_with_its_anchor() {
    let (store, mut tui, page) = open(|tx| {
        let badge = text(tx, "Badge", 10.0);
        tx.edit::<Layout>(badge).position(Position::Fixed);
        tx.edit::<Responsive>(badge).anchor_target("anchor").anchor_placement(AnchorPlacement::Bottom);
        badge
    });
    for scrolled in 0..4 {
        let found = rows(&tui);
        assert_eq!((found[6 - scrolled].as_str(), found[7 - scrolled].as_str()), ("Anchor", "Badge"), "in {found:?}");
        assert_eq!(found.iter().filter(|row| !row.is_empty()).count(), 2, "in {found:?}");
        assert!(tui.scroll_by(&store, page, 0.0, ROW));
    }
}
