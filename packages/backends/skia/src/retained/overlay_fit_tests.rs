//! A menu that gets another size without a commit of the app, because a page scrolls or its anchor is animated, is painted
//! with its contents laid out for it.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    DebugId, FlexDirection, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, Position, Scroll,
    TextContent, Transform, Visual,
};

use super::layout_delta_tests::assert_matches_full_resync;
use crate::{PixelBuffer, SkiaBackend};

const PAGE: (u8, u8, u8) = (255, 255, 255);
const MENU: (u8, u8, u8) = (30, 41, 59);
const ROW: (u8, u8, u8) = (99, 102, 241);
const WINDOW: Viewport = Viewport { width: 300.0, height: 300.0, scale_factor: 1.0 };

struct Ui {
    store: NodeStore,
    changes: ChangeSet,
    skia: SkiaBackend,
    page: NodeId,
    anchor: NodeId,
    list: NodeId,
}

/// A page that scrolls, with an anchor of 252 by 36 at (20, 200) in it, and a menu that has 4 of padding around a list with a
/// row of 120.
fn open() -> Ui {
    let px = Length::points;
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let [page, content, title, anchor, menu, list, row] = core::array::from_fn(|_| tx.create());
    tx.edit::<TextContent>(title).text("Deal");
    tx.edit::<Layout>(page).flex_direction(FlexDirection::Column).width(px(300.0)).height(px(300.0));
    tx.edit::<Visual>(page).overflow_y(Overflow::Scroll);
    tx.edit::<Scroll>(page);
    tx.edit::<Layout>(content).position(Position::Relative).height(px(1000.0)).flex_shrink(0.0);
    tx.edit::<Layout>(anchor)
        .position(Position::Absolute)
        .inset_left(px(20.0))
        .inset_top(px(200.0))
        .width(px(252.0))
        .height(px(36.0));
    tx.edit::<DebugId>(anchor).id("stage");
    tx.edit::<Layout>(menu)
        .flex_direction(FlexDirection::Column)
        .padding_top(px(4.0))
        .padding_right(px(4.0))
        .padding_bottom(px(4.0))
        .padding_left(px(4.0));
    tx.edit::<Visual>(menu).background(Rgba::rgb(MENU.0, MENU.1, MENU.2));
    tx.edit::<Overlay>(menu)
        .layer(OverlayLayer::Menu)
        .anchor_id("stage")
        .placement(OverlayPlacement::BottomStart)
        .offset_px(4.0)
        .viewport_padding_px(8.0)
        .options(OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT | OverlayFlags::AUTO_SIZE);
    tx.edit::<Layout>(list).flex_direction(FlexDirection::Column).min_height(px(0.0));
    tx.edit::<Visual>(list).overflow_y(Overflow::Hidden);
    tx.edit::<Scroll>(list);
    tx.edit::<Layout>(row).min_width(px(192.0)).height(px(120.0)).flex_shrink(0.0);
    tx.edit::<Visual>(row).background(Rgba::rgb(ROW.0, ROW.1, ROW.2));
    tx.set_children(list, &[row]);
    tx.set_children(menu, &[list]);
    tx.set_children(content, &[title, anchor]);
    tx.set_children(page, &[content]);
    tx.set_children(NodeId::ROOT, &[page, menu]);
    tx.commit_into(&mut changes);
    let mut skia = SkiaBackend::new();
    skia.set_viewport(SurfaceId::ROOT, WINDOW);
    skia.commit(&store, &changes).expect("the first commit");
    Ui { store, changes, skia, page, anchor, list }
}

impl Ui {
    /// The menu is painted at `[x, y, width, height]`, with the row in all of it but the padding.
    #[track_caller]
    fn check(&mut self, [x, y, width, height]: [f32; 4], what: &str) {
        let mut pixels = PixelBuffer::new(300, 300);
        self.skia.rasterize(&mut pixels, ColorRgba::WHITE);
        let at = |x: f32, y: f32| pixels.get_rgb(x as u32, y as u32).expect("a pixel in the window");
        let (right, bottom) = (x + width, y + height);
        let (middle_x, middle_y) = (x + width / 2.0, y + height / 2.0);
        for (what_there, inside, edge, outside) in [
            ("left", (x + 5.0, middle_y), (x + 2.0, middle_y), (x - 2.0, middle_y)),
            ("right", (right - 5.0, middle_y), (right - 2.0, middle_y), (right + 1.0, middle_y)),
            ("top", (middle_x, y + 5.0), (middle_x, y + 2.0), (middle_x, y - 2.0)),
            ("bottom", (middle_x, bottom - 5.0), (middle_x, bottom - 2.0), (middle_x, bottom + 1.0)),
        ] {
            let seen = [inside, edge, outside].map(|(x, y)| at(x, y));
            assert_eq!(seen, [ROW, MENU, PAGE], "{what}: the {what_there} edge");
        }
        assert_matches_full_resync(&mut self.skia, &self.store, what);
    }
}

#[test]
fn a_menu_and_its_contents_get_less_and_more_room_while_a_page_scrolls() {
    let mut ui = open();
    ui.check([20.0, 68.0, 252.0, 128.0], "above its anchor");
    for (offset, y, height) in [(60.0, 8.0, 128.0), (70.0, 170.0, 122.0), (75.0, 165.0, 127.0), (90.0, 150.0, 128.0), (70.0, 170.0, 122.0)] {
        ui.skia.set_scroll_offset(&ui.store, ui.page, 0.0, offset);
        ui.check([20.0, y, 252.0, height], &format!("scrolled to {offset}"));
        let reach = ui.skia.scene().cached_scroll_bounds(ui.list).expect("the list scrolls");
        assert_eq!((reach.1, reach.3), (height - 8.0, 120.0), "scrolled to {offset}");
        // The next commit finds everything in place.
        ui.skia.commit(&ui.store, &ChangeSet::default()).expect("a commit without a change");
        ui.check([20.0, y, 252.0, height], &format!("after a commit, scrolled to {offset}"));
    }
}

#[test]
fn only_what_has_another_size_is_drawn_again() {
    let mut ui = open();
    for (offset, drawn) in [(60.0, 0), (70.0, 2), (75.0, 2), (90.0, 2), (95.0, 0), (75.0, 2)] {
        let before = ui.skia.scene().stats().chunks_emitted;
        ui.skia.set_scroll_offset(&ui.store, ui.page, 0.0, offset);
        assert_eq!(ui.skia.scene().stats().chunks_emitted - before, drawn, "scrolled to {offset}");
    }
}

#[test]
fn a_menu_and_its_contents_follow_an_anchor_that_a_transform_widens() {
    let mut ui = open();
    let anchor = ui.anchor;
    for (scale, x, width) in [(0.5, 83.0, 200.0), (1.0, 20.0, 252.0), (1.0 / 1.2, 41.0, 210.0), (1.0, 20.0, 252.0)] {
        let mut tx = ui.store.tx();
        tx.edit::<Transform>(anchor).scale_x(scale);
        tx.commit_into(&mut ui.changes);
        ui.skia.commit(&ui.store, &ui.changes).expect("a commit");
        ui.check([x, 68.0, width, 128.0], &format!("scaled by {scale}"));
    }
}
