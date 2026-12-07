//! Comprehensive geometry, 2D keyboard navigation, sticky pushing section header, 0-alloc
//! steady-state, and live `NodeStore` rendering tests for `VirtualGrid` and sticky `VirtualList`.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_reactive::{Callback, LocalSignal, ReadSignal, Signal};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{Accessibility, AriaRole, DebugId, Transform};
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, AnyView, Text, View};

use crate::common::UiHarness;

fn count_test_id_prefix(store: &NodeStore, prefix: &str) -> usize {
    store
        .live_nodes()
        .filter(|&id| {
            store
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id().starts_with(prefix))
        })
        .count()
}

#[test]
fn virtual_grid_slicing_100k_items_ragged_row_and_zero_alloc() {
    // Positive control for CountingAlloc.
    let (_, probe) = nativeview_test_support::count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 alloc");

    assert_eq!(columns_for_width(800.0, 180.0, 12.0), 4);
    assert_eq!(columns_for_width(300.0, 400.0, 8.0), 1);
    assert_eq!(columns_for_width(f32::NAN, 100.0, 8.0), 1);
    assert_eq!(columns_for_width(500.0, 0.0, 8.0), 1);

    // 100,001 items across 4 columns => 25,001 rows (last row has 1 item).
    let mut state = VirtualGridState::uniform(100_001, 4, 100, 500.0, 2);
    assert_eq!(state.row_heights.len(), 25_001);
    assert_eq!(state.row_heights.total_height(), 2_500_100);

    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        state.set_scroll_offset(1_250_000.0);
        let s = state.slice();
        assert_eq!(s.columns, 4);
        assert_eq!(s.rows.start, 12_498);
        assert_eq!(s.rows.end, 12_507);
        assert_eq!(s.item_start, 12_498 * 4);
        assert_eq!(s.item_end, 12_507 * 4);
        assert_eq!(
            s.rows.top_spacer_px + s.rows.rendered_height_px + s.rows.bottom_spacer_px,
            s.rows.total_height_px
        );

        // Scroll to the ragged final row.
        state.scroll_to_item(100_000, ScrollAlign::End);
        let end_slice = state.slice();
        assert_eq!(end_slice.rows.end, 25_001);
        assert_eq!(end_slice.item_end, 100_001);
        assert_eq!(end_slice.row_item_range(25_000), 100_000..100_001);
        assert_eq!(end_slice.row_item_range(24_999), 99_996..100_000);
    });
    assert_eq!(allocs, 0, "VirtualGridState steady-state slice/scroll must be 0-alloc");
}

#[test]
fn virtual_grid_2d_keyboard_navigation_respects_columns_and_ragged_tail() {
    // 10 items across 4 columns:
    // Row 0: 0 1 2 3
    // Row 1: 4 5 6 7
    // Row 2: 8 9
    let mut state = VirtualGridState::uniform(10, 4, 100, 200.0, 1);
    assert_eq!(state.handle_key("ArrowRight"), Some(0));
    assert_eq!(state.handle_key("ArrowRight"), Some(1));
    assert_eq!(state.handle_key("ArrowRight"), Some(2));
    assert_eq!(state.handle_key("ArrowDown"), Some(6));
    // Stepping down from col 2 on row 1 clamps to the last item (9) on ragged row 2.
    assert_eq!(state.handle_key("ArrowDown"), Some(9));
    assert_eq!(state.scroll_offset, 100.0);
    assert_eq!(state.handle_key("ArrowLeft"), Some(8));
    assert_eq!(state.handle_key("ArrowUp"), Some(4));
    assert_eq!(state.handle_key("Home"), Some(0));
    assert_eq!(state.scroll_offset, 0.0);
    assert_eq!(state.handle_key("End"), Some(9));
    assert_eq!(state.scroll_offset, 100.0);
}

#[test]
fn sticky_section_headers_pin_push_out_smoothly_and_are_zero_alloc() {
    // Variable row heights: headers at rows 0 (40px), 5 (40px), 10 (50px); body rows 60px.
    let mut row_h = vec![60u32; 20];
    row_h[0] = 40;
    row_h[5] = 40;
    row_h[10] = 50;
    let heights = RowHeights::variable(row_h);
    let headers = [0usize, 5, 10];
    // Offsets:
    // row 0: 0..40 (header 0, h=40)
    // rows 1..5: 40..280 (4 * 60 = 240)
    // row 5: 280..320 (header 1, h=40)
    // rows 6..10: 320..560 (4 * 60 = 240)
    // row 10: 560..610 (header 2, h=50)

    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        assert_eq!(
            compute_sticky_header(&heights, &headers, 100.0, 300.0),
            Some(StickyHeaderState {
                section_index: 0,
                row_index: 0,
                header_height_px: 40,
                translate_y_px: 0.0,
            })
        );
        // Approaching header 1 (top=280): at scroll=260, gap=20 < 40 => translate_y = -20.
        assert_eq!(
            compute_sticky_header(&heights, &headers, 260.0, 300.0),
            Some(StickyHeaderState {
                section_index: 0,
                row_index: 0,
                header_height_px: 40,
                translate_y_px: -20.0,
            })
        );
        // Exactly at header 1 (scroll=280): switches to section 1 at translate_y = 0.
        assert_eq!(
            compute_sticky_header(&heights, &headers, 280.0, 300.0),
            Some(StickyHeaderState {
                section_index: 1,
                row_index: 5,
                header_height_px: 40,
                translate_y_px: 0.0,
            })
        );
        // Approaching header 2 (top=560): at scroll=550, gap=10 < 40 => translate_y = -30.
        assert_eq!(
            compute_sticky_header(&heights, &headers, 550.0, 300.0),
            Some(StickyHeaderState {
                section_index: 1,
                row_index: 5,
                header_height_px: 40,
                translate_y_px: -30.0,
            })
        );
        // Past header 2 (scroll=600): section 2 stays pinned (last section, no next header).
        assert_eq!(
            compute_sticky_header(&heights, &headers, 600.0, 300.0),
            Some(StickyHeaderState {
                section_index: 2,
                row_index: 10,
                header_height_px: 50,
                translate_y_px: 0.0,
            })
        );
    });
    assert_eq!(allocs, 0, "compute_sticky_header must allocate 0 bytes");

    // First header after row 0: scroll above first header returns None.
    assert_eq!(compute_sticky_header(&heights, &[5, 10], 100.0, 300.0), None);
    assert!(compute_sticky_header(&heights, &[5, 10], 280.0, 300.0).is_some());
}

#[component]
fn VirtualGridApp() -> impl View {
    let cols = LocalSignal::new(3usize);
    let selected = Signal::new(-1i32);

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col {
                Button(test_id: "btn-4-cols", on_press: move |()| cols.set(4)) { "4 cols" }
                Text(test_id: "selected-out", move || format!("{}", selected.get()))
                VirtualGrid(
                    test_id: "photo-grid",
                    item_count: 1_000usize,
                    columns: cols,
                    row_height: 100u32,
                    viewport_height: 300.0f32,
                    overscan: 1usize,
                    on_select: move |idx| selected.set(idx as i32),
                    render_cell: Callback::new(move |(idx, _sel): (usize, ReadSignal<bool>)| {
                        AnyView::new(Text(format!("Tile {idx}")))
                    }),
                )
            }
        }
    }
}

#[test]
fn virtual_grid_component_renders_o_viewport_and_adapts_columns_live() {
    let mut h = UiHarness::new(|| VirtualGridApp::builder().build());

    let grid_id = h.find("photo-grid");
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(grid_id).map(|a| a.role()),
        Some(Some(AriaRole::Grid))
    );
    // Viewport 300px / 100px = 3 visible rows + 1 bottom overscan = 4 rows * 3 cols = 12 cells (<< 1000).
    assert_eq!(count_test_id_prefix(h.surface.store(), "photo-grid-cell-"), 12);
    assert!(h.maybe_find("photo-grid-cell-0").is_some());
    assert!(h.maybe_find("photo-grid-cell-11").is_some());
    assert!(h.maybe_find("photo-grid-cell-12").is_none());

    // Live responsive column change 3 -> 4 updates mounted cells cleanly without stale indices.
    h.press("btn-4-cols");
    assert_eq!(count_test_id_prefix(h.surface.store(), "photo-grid-cell-"), 16);
    assert!(h.maybe_find("photo-grid-cell-15").is_some());

    // 2D keyboard navigation moves selection down by 4 columns (0 -> 4).
    h.keydown("photo-grid", "ArrowDown", false);
    assert_eq!(h.text_of("selected-out"), "0");
    h.keydown("photo-grid", "ArrowDown", false);
    assert_eq!(h.text_of("selected-out"), "4");
}

#[component]
fn StickyVirtualListApp() -> impl View {
    let mut row_h = vec![60u32; 30];
    row_h[0] = 40;
    row_h[5] = 40;
    let heights = RowHeights::variable(row_h);
    let headers: Arc<[usize]> = Arc::from([0usize, 5]);

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            VirtualList(
                test_id: "sec-list",
                heights: heights,
                viewport_height: 300.0f32,
                sticky_headers: Some(headers),
                render_row: Callback::new(move |(idx, _sel): (usize, ReadSignal<bool>)| {
                    AnyView::new(Text(format!("Row {idx}")))
                }),
                render_sticky_header: Callback::new(move |(sec, row): (usize, usize)| {
                    AnyView::new(Text(format!("Section {sec} ({row})")).test_id("sticky-label"))
                }),
            )
        }
    }
}

#[test]
fn virtual_list_sticky_header_overlay_updates_transform_on_scroll() {
    let mut h = UiHarness::new(|| StickyVirtualListApp::builder().build());

    let sticky_id = h.find("sec-list-sticky-header");
    assert_eq!(
        h.surface.store().try_row::<Transform>(sticky_id).map(|t| t.translate_y()).unwrap_or(0.0),
        0.0
    );
    assert_eq!(h.text_of("sticky-label"), "Section 0 (0)");

    // Scroll into push-out collision zone (header 1 top = 280; scroll = 260 => translate_y = -20).
    h.scroll("sec-list", 260.0);
    let ty = h.surface.store().try_row::<Transform>(sticky_id).map(|t| t.translate_y()).unwrap_or(0.0);
    assert!((ty - (-20.0)).abs() < 0.01, "expected sticky push translate_y=-20.0, got {ty}");
    assert_eq!(h.text_of("sticky-label"), "Section 0 (0)");

    // Scroll past header 1 (scroll = 300) => section 1 takes over at translate_y = 0.
    h.scroll("sec-list", 300.0);
    let ty_after = h.surface.store().try_row::<Transform>(sticky_id).map(|t| t.translate_y()).unwrap_or(0.0);
    assert!((ty_after - 0.0).abs() < 0.01, "expected section 1 translate_y=0.0, got {ty_after}");
    assert_eq!(h.text_of("sticky-label"), "Section 1 (5)");
}
