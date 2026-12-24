//! `RowContent::Placeholder` beside `Exact`: a slot that waits shows the placeholder of its own row,
//! only while it waits. Runs on a manual work clock.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::NodeId;
use nativeview_view::{IntoAnyView, Text};
use nativeview_virtual_list::{
    CellCoord, CellPin, Grid2DControllerConfig, ItemKey, PositioningMode, RowContent, Sliver,
    SliverScrollView, VirtualGrid2D, VirtualGrid2DController, VirtualList, VirtualListController,
    VirtualListControllerConfig,
};
use crate::support::{Host, NO_OVERSCAN, spend};

/// Mounts and placeholders of a list in `mode`, by row.
type Log = Rc<RefCell<Vec<String>>>;

fn list_with_placeholders(mode: RowContent, cost_us: u64, has_placeholder: bool) -> (Host, NodeId, NodeId, Log) {
    let log: Log = Rc::default();
    let sink = Rc::clone(&log);
    let host = Host::new(move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 10_000,
            fixed_item_size: Some(40.0),
            positioning: PositioningMode::PositionedCanvas,
            row_content: mode,
            overscan: NO_OVERSCAN,
            ..VirtualListControllerConfig::default()
        });
        let (rows, waiting) = (Rc::clone(&sink), Rc::clone(&sink));
        let list = VirtualList::builder()
            .controller(ctrl)
            .viewport_override(400.0)
            .test_id("list")
            .render_item(move |i: usize| {
                spend(cost_us);
                rows.borrow_mut().push(format!("row {i}"));
                Text(format!("row {i}")).into_any_view()
            });
        if has_placeholder {
            list.render_placeholder(move |i: usize| {
                waiting.borrow_mut().push(format!("wait {i}"));
                Text(format!("wait {i}")).into_any_view()
            })
            .build()
            .into_any_view()
        } else {
            list.build().into_any_view()
        }
    });
    let (scroller, canvas) = (host.find("list"), host.find("list-canvas"));
    log.borrow_mut().clear();
    (host, scroller, canvas, log)
}

#[test]
fn exact_rows_are_mounted_in_the_frame_that_scrolls_to_them() {
    let (mut host, scroller, canvas, log) = list_with_placeholders(RowContent::Exact, 3_000, true);
    for y in [4_000.0, 90_000.0, 200.0] {
        host.scroll(scroller, 0.0, y);
        for (top, text) in host.slots(canvas) {
            assert_eq!(text, format!("row {}", top as usize / 40));
        }
        assert_eq!(host.settle(), 0);
    }
    assert!(log.borrow().iter().all(|l| l.starts_with("row")));
}

#[test]
fn a_placeholder_shows_its_own_row_only_while_the_row_has_to_wait() {
    let (mut host, scroller, canvas, log) = list_with_placeholders(RowContent::Placeholder, 1_500, true);
    host.scroll(scroller, 0.0, 4_000.0);
    let slots = host.slots(canvas);
    for (top, text) in &slots {
        let i = *top as usize / 40;
        assert!(*text == format!("row {i}") || *text == format!("wait {i}"), "{text} at {i}");
    }
    assert_eq!(slots.iter().filter(|s| s.1.starts_with("wait")).count(), 7);
    host.settle();
    for (top, text) in host.slots(canvas) {
        assert_eq!(text, format!("row {}", top as usize / 40));
    }
    let waits = log.borrow().iter().filter(|l| l.starts_with("wait")).count();
    assert_eq!(waits, 7, "a row that keeps waiting keeps its placeholder: {:?}", log.borrow());

    // A scroll that fits its frame shows none.
    let (mut host, scroller, _, log) = list_with_placeholders(RowContent::Placeholder, 100, true);
    for step in 0..30 {
        host.scroll(scroller, 0.0, step as f32 * 90.0);
    }
    assert!(log.borrow().iter().all(|l| l.starts_with("row")));
}

#[test]
fn a_reversal_leaves_no_placeholder_behind_and_stays_in_the_budget() {
    let (mut host, scroller, canvas, log) = list_with_placeholders(RowContent::Placeholder, 1_500, true);
    for y in [400.0, 0.0, 200.0, 0.0, 40.0, 0.0] {
        log.borrow_mut().clear();
        host.scroll(scroller, 0.0, y);
        for (top, text) in host.slots(canvas) {
            assert!(text.ends_with(&format!(" {}", top as usize / 40)), "{text} at {top}");
        }
        let mounted = log.borrow().iter().filter(|l| l.starts_with("row")).count();
        assert!(mounted <= 3, "4 ms fit three rows of 1.5 ms, also on the way back: {mounted}");
    }
    host.settle();
    assert!(host.slots(canvas).iter().all(|s| s.1.starts_with("row")));
}

#[test]
fn a_waiting_slot_that_moves_on_in_the_same_frame_shows_the_placeholder_of_its_new_row() {
    let (mut host, scroller, canvas, _) = list_with_placeholders(RowContent::Placeholder, 1_500, true);
    host.scroll(scroller, 0.0, 4_000.0);
    // Less than a frame later: no waiting job runs again.
    host.scroll_after(2_000, scroller, 0.0, 20_000.0);
    let slots = host.slots(canvas);
    assert_eq!(slots.len(), 10);
    for (top, text) in slots {
        assert!(text.ends_with(&format!(" {}", top as usize / 40)), "{text} at {top}");
    }
}

#[test]
fn grid_cells_and_sliver_items_wait_with_their_own_placeholders() {
    let mut host = Host::new(|| {
        let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
            row_count: 5_000,
            col_count: 4,
            default_row_height: 40.0,
            default_col_width: 100.0,
            overscan_rows: 0,
            row_content: RowContent::Placeholder,
            ..Grid2DControllerConfig::default()
        });
        VirtualGrid2D::builder()
            .controller(ctrl)
            .viewport_width_override(400.0)
            .viewport_height_override(400.0)
            .test_id("grid")
            .render_cell(|(c, _): (CellCoord, CellPin)| {
                spend(500);
                Text(format!("cell {}", c.row)).into_any_view()
            })
            .render_placeholder(|(c, _): (CellCoord, CellPin)| Text(format!("wait {}", c.row)).into_any_view())
            .build()
    });
    let (scroller, canvas) = (host.find("grid"), host.find("grid-canvas"));
    for y in [40_000.0, 80_000.0, 40_000.0] {
        host.scroll(scroller, 0.0, y);
        let slots = host.slots(canvas);
        assert!(slots.iter().any(|s| s.1.starts_with("wait")), "{slots:?}");
        for (top, text) in slots {
            assert!(text.ends_with(&format!(" {}", top as usize / 40)), "{text} at {top}");
        }
    }
    host.settle();
    assert!(host.slots(canvas).iter().all(|s| s.1.starts_with("cell")));

    // One sliver has a placeholder, the other shows its rows in the frame that has to wait.
    let mut host = Host::new(|| {
        let row = |name: &'static str| {
            move |i: usize| {
                spend(1_500);
                Text(format!("{name}{i}")).into_any_view()
            }
        };
        SliverScrollView::builder()
            .slivers(vec![
                Sliver::list(ItemKey(1), 300)
                    .fixed_item_size(40.0)
                    .render_placeholder(|i: usize| Text(format!("wait{i}")).into_any_view())
                    .render_item(row("a")),
                Sliver::list(ItemKey(2), 300).fixed_item_size(40.0).render_item(row("b")),
            ])
            .overscan_px(0.0)
            .row_content(RowContent::Placeholder)
            .viewport_override(400.0)
            .test_id("sl")
            .build()
    });
    let (scroller, canvas) = (host.find("sl"), host.find("sl-canvas"));
    host.scroll(scroller, 0.0, 4_000.0);
    let slots = host.slots(canvas);
    assert_eq!(slots.iter().filter(|s| s.1.starts_with("wait")).count(), 7, "{slots:?}");
    // From waiting slots to rows without a placeholder: no slot may stay empty.
    host.scroll(scroller, 0.0, 16_000.0);
    assert!(host.slots(canvas).iter().all(|s| !s.1.is_empty()), "{:?}", host.slots(canvas));
    host.settle();
    for (top, text) in host.slots(canvas) {
        assert_eq!(text, format!("b{}", (top as usize - 12_000) / 40));
    }
}

#[test]
fn placeholder_rows_without_a_placeholder_show_the_old_row() {
    let (mut host, scroller, canvas, _) = list_with_placeholders(RowContent::Placeholder, 1_500, false);
    host.scroll(scroller, 0.0, 4_000.0);
    let slots = host.slots(canvas);
    assert!(slots.iter().all(|s| s.1.starts_with("row")));
    assert_eq!(slots.iter().filter(|s| s.1 != format!("row {}", s.0 as usize / 40)).count(), 7);
}
