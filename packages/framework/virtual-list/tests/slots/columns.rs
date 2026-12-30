//! A list with several columns and headers across all of them.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_tables::tables::Transform;
use nativeview_view::{IntoAnyView, Text};
use nativeview_virtual_list::{
    GridColumns, GridLayoutConfig, ItemType, Px16, RecycledSlot, RowContent, ScrollAlign, StickyHeaderPlacement,
    StickyMode, StickySpec, VirtualList, VirtualListController, VirtualListControllerConfig,
};

use super::support::{Host, NO_OVERSCAN};

/// How many items there are, and which of them are headers with 20 items below each.
const ITEMS: usize = 63;
const HEADERS: [usize; 3] = [0, 21, 42];

/// Headers have 30 px, and the items below them 40, 50 and 60 in turn. Between two rows are 10 px.
fn list(columns: usize) -> (Host, VirtualListController) {
    let made = Rc::new(Cell::new(None));
    let out = Rc::clone(&made);
    let host = Host::new(move || {
        let ctrl = VirtualListController::for_grid(
            VirtualListControllerConfig {
                item_count: ITEMS,
                item_size_estimate: 50.0,
                overscan: NO_OVERSCAN,
                sticky_mode: StickyMode::Push,
                row_content: RowContent::Exact,
                ..VirtualListControllerConfig::default()
            },
            GridLayoutConfig {
                columns: GridColumns::Fixed(columns),
                main_gap_px16: Px16::from_px_u32(10),
                ..GridLayoutConfig::default()
            },
        );
        out.set(Some(ctrl));
        let headers: Arc<[StickySpec]> = HEADERS.map(|index| StickySpec { index, level: 0 }).into();
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(400.0)
            .test_id("list")
            .get_item_type(|at: usize| ItemType(u16::from(HEADERS.contains(&at))))
            .get_item_size(|at: usize| if HEADERS.contains(&at) { 30.0 } else { 40.0 + 10.0 * (at % 3) as f32 })
            .get_col_span(|(at, columns): (usize, usize)| if HEADERS.contains(&at) { columns } else { 1 })
            .sticky_headers(headers)
            .render_sticky_header(|pinned: StickyHeaderPlacement| {
                Text(format!("pinned {}", pinned.index)).into_any_view()
            })
            .render_recycled_item(|slot: RecycledSlot| {
                Text(move || format!("{} in {}", slot.index.get(), slot.main_size.get())).into_any_view()
            })
            .build()
    });
    (host, made.get().expect("made while the list was mounted"))
}

/// The number of the pinned header, and how far it is pushed out.
fn pinned(host: &Host) -> Vec<(String, f32)> {
    let store = host.surface.store();
    let overlay = host.find("list-sticky-overlay");
    let found = store.children(overlay).iter().map(|&node| {
        let pushed = store.try_row::<Transform>(node).map_or(0.0, |row| row.translate_y());
        (super::support::text_of(store, node), pushed)
    });
    found.collect()
}

/// Three columns give the 20 items of a group seven rows of 60 px, the last one with two items.
#[test]
fn headers_across_all_columns_are_pinned_and_pushed_out_where_they_are() {
    let (mut host, _) = list(3);
    let scroller = host.find("list");
    // A group is 30 + 7 * 60 px high, with eight gaps of 10 px.
    for (offset, header, pushed) in [
        (0.0, 0, 0.0),
        (490.0, 0, 0.0),
        (500.0, 0, 0.0),
        (510.0, 0, -10.0),
        (529.0, 0, -29.0),
        (530.0, 21, 0.0),
        (800.0, 21, 0.0),
        (1_050.0, 21, -20.0),
        (1_060.0, 42, 0.0),
    ] {
        host.scroll(scroller, 0.0, offset);
        assert_eq!(pinned(&host), [(format!("pinned {header}"), pushed)], "{offset}");
    }
}

#[test]
fn items_know_how_high_their_row_is() {
    // Two columns: 1 and 2 are 50 and 60 px high, 3 and 4 are 40 and 50, and 5 and 6 are 60 and 40.
    const CASES: [(usize, [u32; 7]); 3] = [
        (1, [30, 50, 60, 40, 50, 60, 40]),
        (2, [30, 60, 60, 50, 50, 60, 60]),
        (3, [30, 60, 60, 60, 60, 60, 60]),
    ];
    for (columns, expected) in CASES {
        let (host, _) = list(columns);
        let mut shown = host.slots(host.find("list-canvas"));
        shown.sort_by(|one, other| one.0.total_cmp(&other.0).then_with(|| one.1.cmp(&other.1)));
        let shown: Vec<_> = shown.into_iter().take(7).map(|(_, text)| text).collect();
        let expected: Vec<_> = expected.iter().enumerate().map(|(at, size)| format!("{at} in {size}")).collect();
        assert_eq!(shown, expected, "{columns}");
    }
}

/// What people go to is not below a header that covers it, in any column.
#[test]
fn a_pinned_header_does_not_cover_what_people_go_to() {
    let (mut host, ctrl) = list(3);
    let offset = |host: &Host| host.surface.runtime().run(|| ctrl.scroll_offset().get());
    host.surface.runtime().run(|| ctrl.scroll_to_end());
    host.commit();
    // 28, 29 and 30 are in the third row of the second group, which starts at 530.
    for index in [30, 29, 28] {
        host.surface.runtime().run(|| ctrl.scroll_to_index(index, ScrollAlign::Nearest));
        host.commit();
        assert_eq!(offset(&host), 530.0 + 40.0 + 2.0 * 70.0 - 30.0, "{index}");
    }
}
